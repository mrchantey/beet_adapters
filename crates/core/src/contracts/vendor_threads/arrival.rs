//! What is said to an account, as it lands and as a request.
use crate::prelude::*;
use beet::prelude::*;

/// Something said to the account, as a feed, a hook or a socket lands it.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct PostArrival {
	pub product: SmolStr,
	/// The account's name, else the browser's profile.
	pub account: SmolStr,
	pub thread: VendorThread,
	pub event: PostEvent,
	/// Whether the post itself addresses the account.
	pub addressed: bool,
}

#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub enum PostEvent {
	Posted(VendorPost),
	/// As it now stands.
	Edited(VendorPost),
	Deleted {
		author: Option<ActorId>,
		post: VendorPostId,
	},
}

impl PostArrival {
	/// The largest file read into a thread, 20 MB.
	pub const LARGEST_FILE: usize = 20 * 1024 * 1024;

	pub fn address(&self) -> VendorThreadAddress {
		VendorThreadAddress {
			product: self.product.clone(),
			account: self.account.clone(),
			thread: self.thread.id.clone(),
		}
	}

	/// The landed change holding this, under the id its feed gives a post, an
	/// edit's holding its time too.
	///
	/// Its item is the thread, so what is said in one is sent in order.
	pub fn into_change(self, id: SmolStr) -> Change {
		let item = SmolStr::from(self.thread.id.clone());
		Change {
			id,
			resource: "posts".into(),
			event: match &self.event {
				PostEvent::Deleted { .. } => ChangeEvent::Removed { item },
				_ => ChangeEvent::Changed { item },
			},
			body: Value::from_serde(&self)
				.expect("an arrival is plain data")
				.xsome(),
		}
	}

	/// The arrival `change` holds.
	///
	/// # Errors
	/// Errors where it holds none.
	pub fn from_change(change: &Change) -> Result<Self> {
		change
			.body
			.clone()
			.ok_or_else(|| {
				bevyhow!("the change `{}` holds nothing said", change.id)
			})?
			.into_serde()
	}

	/// Whether it concerns the account: it is addressed to it, or a thread
	/// here already holds the subthread it is said in, or the post it changes.
	pub async fn concerns_account(&self, tag: &AsyncEntity) -> Result<bool> {
		let is_told = match &self.event {
			PostEvent::Posted(_) => {
				matches!(self.thread.kind, VendorThreadKind::Subthread { .. })
			}
			PostEvent::Edited(_) | PostEvent::Deleted { .. } => true,
		};
		if self.addressed || !is_told {
			return self.addressed.xok();
		}
		VendorThreadLink::tables(tag)
			.await?
			.table::<VendorThreadLink>()
			.exists(self.address().to_string())
			.await
	}

	/// The files of what was said, read before any of it is posted, so an
	/// agent never answers a picture it has not been shown.
	///
	/// One past [`LARGEST_FILE`](Self::LARGEST_FILE), or that cannot be read,
	/// is a line of text naming it.
	pub async fn read_files(&self, threads: &VendorThreads) -> Vec<IntoPost> {
		let PostEvent::Posted(post) = &self.event else {
			return Vec::new();
		};
		let mut files = Vec::new();
		for file in &post.files {
			files.push(Self::read_file(threads, file).await);
		}
		files
	}

	async fn read_file(threads: &VendorThreads, file: &VendorFile) -> IntoPost {
		let largest = Self::LARGEST_FILE;
		if file.size.is_some_and(|size| size > largest as u64) {
			return file.line("too large to read").into();
		}
		match threads.read_file(file.clone()).await {
			Ok(bytes) if bytes.len() > largest => {
				file.line("too large to read").into()
			}
			Ok(bytes) => file.entry(bytes),
			Err(err) => {
				warn!("a file of {threads:?} could not be read: {err}");
				file.line("could not be read").into()
			}
		}
	}

	/// `POST changes/posts/<product>/<account name>/<thread id>` for something
	/// said, with the params `content`, `author` (a name, else an id),
	/// `author_id` and `post`, and its [`EntryPosts`], `files` being its own as
	/// they were read. `None` for any other event.
	pub fn into_request(self, files: Vec<IntoPost>) -> Option<Request> {
		let PostEvent::Posted(post) = &self.event else {
			return None;
		};
		let author = match post.author.name() {
			"" => post.author.id().as_str(),
			name => name,
		};
		let mut request = self
			.request(HttpMethod::Post)
			.with_param("content", &post.text)
			.with_param("author", author)
			.with_param("author_id", post.author.id().as_str())
			.with_param("post", post.id.as_str());
		request
			.extensions
			.insert(post.entry(&self.address(), files));
		self.stamp(request).xsome()
	}

	/// The same path for an edit, a `PATCH`, or a deletion, a `DELETE`, which
	/// only a [`VendorThreadRoute`] takes. `None` for something said.
	pub fn into_revision(self) -> Option<Request> {
		let request = match &self.event {
			PostEvent::Posted(_) => return None,
			PostEvent::Edited(post) => self
				.request(HttpMethod::Patch)
				.with_param("post", post.id.as_str()),
			PostEvent::Deleted { post, .. } => self
				.request(HttpMethod::Delete)
				.with_param("post", post.as_str()),
		};
		self.stamp(request).xsome()
	}

	/// What `request` carries, an extension, so no visitor's can.
	pub fn of(request: &Request) -> Option<&Self> {
		request.extensions.get::<Self>()
	}

	fn request(&self, method: HttpMethod) -> Request {
		Request::new(method, self.address().route())
	}

	fn stamp(self, mut request: Request) -> Request {
		request.extensions.insert(self);
		request
	}
}

impl VendorThreadAddress {
	/// Where what is said there is sent, ie `/changes/posts/slack/work/C123`.
	pub fn route(&self) -> String { format!("/changes/posts/{self}") }
}

impl VendorFile {
	/// The name to send a file under, ie `cat.png`, whatever would end it early
	/// in a form left out.
	pub fn name(media_type: &MediaType, stem: Option<&str>) -> String {
		let stem = stem
			.unwrap_or("file")
			.replace(|char: char| char.is_control() || char == '"', "_");
		match media_type.extension() {
			Some(extension) => format!("{stem}.{extension}"),
			None => stem,
		}
	}

	/// This file as a `media` post holds it.
	pub fn entry(&self, bytes: MediaBytes) -> IntoPost {
		let (read_as, bytes) = bytes.take();
		// a download often names no type but the one that says nothing
		let media_type = match read_as {
			MediaType::Bytes => self.media_type.clone().unwrap_or(read_as),
			_ => read_as,
		};
		IntoPost::Bytes {
			media_type,
			bytes: bytes.to_vec(),
			file_stem: self.name.as_deref().map(|name| {
				name.rsplit_once('.')
					.map(|(stem, _)| stem)
					.filter(|stem| !stem.is_empty())
					.unwrap_or(name)
					.to_string()
			}),
		}
	}

	/// The words standing in for it, ie `[file: cat.png, could not be read]`.
	pub fn line(&self, why: &str) -> String {
		format!(
			"[file: {}, {why}]",
			self.name.as_deref().unwrap_or("unnamed")
		)
	}
}

/// How a product answers what is posted to it, required by `watch=["posts"]`.
#[derive(Debug, Clone, PartialEq, Component, Reflect)]
#[reflect(Component, Default)]
pub struct PostArrivals {
	pub answer: AnswerFor,
	/// Who may be answered, by id, anyone for none. Anybody else is dropped
	/// unstored.
	pub allow: Vec<ActorId>,
	/// How many posts of one person are taken in an hour, 30 by default, the
	/// rest dropped unstored, since each may cost a model call.
	pub hourly: u32,
}

impl Default for PostArrivals {
	fn default() -> Self {
		Self {
			answer: default(),
			allow: Vec::new(),
			hourly: 30,
		}
	}
}

impl PostArrivals {
	/// Whether what `author` says is taken at all.
	pub fn allows(&self, author: &ActorId) -> bool {
		self.allow.is_empty() || self.allow.contains(author)
	}
}

/// Whose posts are sent to the vendor, all of them as the one account.
#[derive(
	Debug,
	Default,
	Clone,
	Copy,
	PartialEq,
	Eq,
	Hash,
	Reflect,
	Serialize,
	Deserialize,
)]
#[reflect(Default)]
pub enum AnswerFor {
	/// Nobody's: the thread is read there and answered by a person.
	Nobody,
	/// The thread's agents, and a route's own response.
	#[default]
	Agents,
	/// People in the thread's other windows too, ie an owner typing in a page.
	Everyone,
}

impl AnswerFor {
	/// Whether what an actor of `kind` says is sent.
	pub fn sends(&self, kind: ThreadActorKind) -> bool {
		match self {
			Self::Nobody => false,
			Self::Agents => kind == ThreadActorKind::Agent,
			Self::Everyone => {
				matches!(kind, ThreadActorKind::Agent | ThreadActorKind::User)
			}
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn arrival(event: PostEvent) -> PostArrival {
		PostArrival {
			product: "slack".into(),
			account: "work".into(),
			thread: VendorThread {
				id: VendorThreadId::parse("C123").unwrap(),
				name: Some("general".into()),
				kind: VendorThreadKind::Channel,
			},
			event,
			addressed: true,
		}
	}

	fn post() -> VendorPost {
		VendorPost {
			id: VendorPostId::parse("1700.1").unwrap(),
			author: ThreadActor::new_with_id(
				VendorActor::id("slack", "U1").unwrap(),
				"Ann",
				ThreadActorKind::User,
			),
			text: "when do you open?".into(),
			files: Vec::new(),
			sent: Timestamp::from_secs(1_700_000_000),
			reply_to: None,
			thread: None,
		}
	}

	#[beet::test]
	fn a_change_holds_the_arrival() {
		let arrival = arrival(PostEvent::Posted(post()));
		let change = arrival.clone().into_change("C123:1700.1".into());
		change.resource.as_str().xpect_eq("posts");
		change.event.item().unwrap().as_str().xpect_eq("C123");
		PostArrival::from_change(&change).unwrap().xpect_eq(arrival);
	}

	#[beet::test]
	fn something_said_is_a_request() {
		let arrival = arrival(PostEvent::Posted(post()));
		let request = arrival
			.clone()
			.into_request(vec!["[file: cat.png]".into()])
			.unwrap();
		request.method().xpect_eq(HttpMethod::Post);
		request
			.path_string()
			.xpect_contains("changes/posts/slack/work/C123");
		request
			.get_param("content")
			.xpect_eq(Some("when do you open?"));
		request.get_param("author").xpect_eq(Some("Ann"));
		request.get_param("author_id").xpect_eq(Some("slack:U1"));
		request.get_param("post").xpect_eq(Some("1700.1"));
		request
			.extensions
			.get::<EntryPosts>()
			.unwrap()
			.posts
			.len()
			.xpect_eq(2);
		PostArrival::of(&request).unwrap().clone().xpect_eq(arrival);
	}

	/// An edit starts nothing that would answer it.
	#[beet::test]
	fn an_edit_is_no_post() {
		arrival(PostEvent::Edited(post()))
			.into_request(Vec::new())
			.is_none()
			.xpect_true();
		arrival(PostEvent::Edited(post()))
			.into_revision()
			.unwrap()
			.method()
			.xpect_eq(HttpMethod::Patch);
		let deleted = PostEvent::Deleted {
			author: None,
			post: VendorPostId::parse("1700.1").unwrap(),
		};
		arrival(deleted.clone())
			.into_revision()
			.unwrap()
			.method()
			.xpect_eq(HttpMethod::Delete);
		let change = arrival(deleted).into_change("C123:1700.1@gone".into());
		change.event.name().xpect_eq("removed");
	}

	#[beet::test]
	fn a_file_keeps_its_name() {
		let file = VendorFile {
			reference: "F1".into(),
			name: Some("cat.png".into()),
			media_type: Some(MediaType::Png),
			size: None,
		};
		let IntoPost::Bytes {
			media_type,
			file_stem,
			..
		} = file.entry(MediaBytes::new(MediaType::Bytes, vec![1, 2]))
		else {
			panic!("a file is bytes");
		};
		media_type.xpect_eq(MediaType::Png);
		file_stem.xpect_eq(Some("cat".to_string()));
		file.line("could not be read")
			.xpect_eq("[file: cat.png, could not be read]");
	}

	#[beet::test]
	fn answers_for_whom_it_says() {
		AnswerFor::Nobody
			.sends(ThreadActorKind::Agent)
			.xpect_false();
		AnswerFor::Agents.sends(ThreadActorKind::Agent).xpect_true();
		AnswerFor::Agents.sends(ThreadActorKind::User).xpect_false();
		AnswerFor::Everyone
			.sends(ThreadActorKind::User)
			.xpect_true();
		AnswerFor::Everyone
			.sends(ThreadActorKind::System)
			.xpect_false();
	}
}
