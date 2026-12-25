//! [`MatrixThreads`], an account's rooms as [`VendorThreads`].
use crate::link::*;
use crate::markup::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// The rooms one account talks in.
#[derive(Clone)]
pub(crate) struct MatrixThreads {
	pub link: MatrixLink,
}

/// One event to be made.
#[derive(Debug, PartialEq)]
enum MatrixSend {
	Text(MatrixWritten),
	File {
		name: String,
		media: MediaBytes,
		caption: Option<MatrixWritten>,
	},
}

/// An event a write made.
#[derive(Deserialize)]
struct MatrixMade {
	event_id: SmolStr,
}

impl MatrixSend {
	/// An event is "65536 bytes" at most, from
	/// <https://spec.matrix.org/latest/client-server-api/#size-limits>, and an
	/// edit holds its words as text and as HTML, twice.
	const TEXT: TextLimit = TextLimit {
		bytes: 12_000,
		..TextLimit::UNLIMITED
	};
	/// The largest content, leaving room for what a server adds to it.
	const CONTENT: usize = 60_000;

	/// `posts` as the events they are, the words the caption of the first file.
	fn all(posts: Vec<IntoPost>, me: &str) -> Result<Vec<Self>> {
		let mut words = Vec::new();
		let mut events = Vec::new();
		for post in posts {
			match post {
				IntoPost::Text(text) => words.push(text),
				IntoPost::Url { url, .. } => words.push(url),
				IntoPost::Bytes {
					media_type,
					bytes,
					file_stem,
				} => events.push(Self::File {
					name: VendorFile::name(&media_type, file_stem.as_deref()),
					media: MediaBytes::new(media_type, bytes),
					caption: None,
				}),
				_ => bevybail!("Matrix is sent a text, a url or a file"),
			}
		}
		let words = words.join("\n\n");
		if words.trim().is_empty() {
			return match events.is_empty() {
				true => bevybail!("there is nothing to send"),
				false => events.xok(),
			};
		}
		let words = Self::write(&words, me)?;
		match events.first_mut() {
			Some(Self::File { caption, .. }) => *caption = Some(words),
			_ => events.push(Self::Text(words)),
		}
		events.xok()
	}

	/// `markdown` as a room takes it, refused where it is past the limit.
	fn write(markdown: &str, me: &str) -> Result<MatrixWritten> {
		match Self::TEXT.exceeded_by(markdown) {
			Some(found) => Err(VendorThreadError::TooLong {
				limit: Self::TEXT,
				found,
			}
			.into()),
			None => MatrixMarkup::write(markdown, me).xok(),
		}
	}

	/// `content` refused where no event may hold it, ie words that are each a
	/// character HTML escapes.
	fn check(content: &Json, markdown: &str) -> Result {
		match content.to_string().len() > Self::CONTENT {
			true => Err(VendorThreadError::TooLong {
				limit: Self::TEXT,
				found: TextLength::of(markdown),
			}
			.into()),
			false => OK,
		}
	}

	/// What a file is shown as.
	fn file_kind(media_type: &MediaType) -> &'static str {
		let media_type = media_type.as_str();
		[
			("image/", "m.image"),
			("audio/", "m.audio"),
			("video/", "m.video"),
		]
		.into_iter()
		.find_map(|(prefix, kind)| {
			media_type.starts_with(prefix).then_some(kind)
		})
		.unwrap_or("m.file")
	}
}

impl MatrixThreads {
	/// How many events a page asks for, a server answering fewer as it likes.
	const PAGE: &'static str = "100";
	/// Until when a write is sent again under its transaction id. No page says
	/// how long a server knows one, so this is assumed, and short.
	const KEYED: Duration = Duration::from_secs(10 * 60);
	/// How long an account shows as typing.
	const TYPING: Duration = Duration::from_secs(10);

	fn client(&self) -> &MatrixClient { self.link.client() }

	fn keyed() -> Resend {
		Resend::Keyed {
			until: Timestamp::now() + Self::KEYED,
		}
	}

	// ---- reading ----

	/// A page of a room, the newest first, by
	/// <https://spec.matrix.org/latest/client-server-api/#get_matrixclientv3roomsroomidmessages>.
	async fn room_page(
		&self,
		room: &str,
		page: Option<PageCursor>,
	) -> Result<Paged<VendorPost>> {
		let filter = json!({
			"types": [MatrixEvent::MESSAGE, MatrixEvent::ENCRYPTED],
			"lazy_load_members": true,
		});
		let url = self.client().client_url("v3", &["rooms", room, "messages"]);
		let mut request = Request::get(url)
			.with_param("dir", "b")
			.with_param("limit", Self::PAGE)
			.with_param("filter", &filter.to_string());
		if let Some(page) = &page {
			request = request.with_param("from", page.as_str());
		}
		let found = self.link.read::<MatrixPage>("history", request).await?;
		for member in MatrixEvent::all(&found.state) {
			self.link.learn_name(room, &member);
		}
		// what a thread says is read there, and an edit is in what it edits
		let items = self
			.posts(room, &found.chunk, |event| event.root().is_none())
			.await?;
		Paged {
			items,
			next: Self::next(found.end, page.as_ref()),
		}
		.xok()
	}

	/// A page of a thread, the newest first and what it hangs from the last, by
	/// <https://spec.matrix.org/latest/client-server-api/#get_matrixclientv1roomsroomidrelationseventidreltype>.
	async fn thread_page(
		&self,
		room: &str,
		root: &str,
		page: Option<PageCursor>,
	) -> Result<Paged<VendorPost>> {
		let mut request =
			Request::get(self.relations_url(room, root, "m.thread"))
				.with_param("dir", "b")
				.with_param("limit", Self::PAGE);
		if let Some(page) = &page {
			request = request.with_param("from", page.as_str());
		}
		let found = self.link.read::<MatrixPage>("history", request).await?;
		let mut items = self.posts(room, &found.chunk, |_| true).await?;
		let next = Self::next(found.end, page.as_ref());
		if next.is_none() {
			let root = self.link.event(room, root).await?;
			if let Some(mut root) = self.link.post(room, &root).await? {
				// it is this one
				root.thread = None;
				items.insert(0, root);
			}
		}
		Paged { items, next }.xok()
	}

	/// Where the next page begins, one that goes nowhere being the last.
	fn next(
		end: Option<SmolStr>,
		page: Option<&PageCursor>,
	) -> Option<PageCursor> {
		end.filter(|end| page.is_none_or(|page| page.as_str() != end))
			.map(PageCursor::new)
	}

	/// What is said by those of `events` that `is_here`, in the order it was.
	async fn posts(
		&self,
		room: &str,
		events: &[Json],
		is_here: impl Fn(&MatrixEvent) -> bool,
	) -> Result<Vec<VendorPost>> {
		let mut posts = Vec::new();
		for event in events.iter().rev() {
			let event = MatrixEvent::deserialize(event)?;
			if event.replaces().is_none()
				&& is_here(&event)
				&& let Some(post) = self.link.post(room, &event).await?
			{
				posts.push(post);
			}
		}
		posts.xok()
	}

	fn relations_url(&self, room: &str, event: &str, relation: &str) -> Url {
		self.client().client_url("v1", &[
			"rooms",
			room,
			"relations",
			event,
			relation,
		])
	}

	// ---- writing ----

	/// Refuses a room whose messages are encrypted, where one in the clear is
	/// read by its servers as no other is.
	///
	/// Asked before each write, since a room may turn it on at any time.
	async fn refuse_encrypted(&self, room: &str) -> Result {
		match self.link.state(room, "m.room.encryption", "").await? {
			Some(_) => bevybail!(
				"this room is encrypted, which is not read or written here: \
				 use one without"
			),
			None => OK,
		}
	}

	/// What a message to `place` is related to, by
	/// <https://spec.matrix.org/latest/client-server-api/#threading>.
	async fn relation(
		&self,
		place: &MatrixPlace,
		reply_to: Option<SmolStr>,
	) -> Result<Option<Json>> {
		let Some(root) = &place.root else {
			return reply_to
				.map(|event| json!({ "m.in_reply_to": { "event_id": event } }))
				.xok();
		};
		let is_fallback = reply_to.is_none();
		let answers = match reply_to {
			Some(event) => event,
			// a client that knows no threads shows it beneath the last one
			None => {
				let url = self.relations_url(&place.room, root, "m.thread");
				let request = Request::get(url)
					.with_param("dir", "b")
					.with_param("limit", "1");
				let last =
					self.link.read::<MatrixPage>("last of thread", request);
				let last = last.await?.chunk;
				last.first()
					.and_then(|event| event["event_id"].as_str())
					.unwrap_or(root)
					.into()
			}
		};
		json!({
			"rel_type": "m.thread",
			"event_id": root,
			"is_falling_back": is_fallback,
			"m.in_reply_to": { "event_id": answers },
		})
		.xsome()
		.xok()
	}

	/// The largest file the server takes, `None` where it does not say.
	async fn largest_file(&self) -> Result<Option<usize>> {
		#[derive(Deserialize)]
		struct MediaConfig {
			#[serde(default, rename = "m.upload.size")]
			largest: Option<usize>,
		}
		let url = self.client().client_url("v1", &["media", "config"]);
		self.client()
			.call::<MediaConfig>(
				"largest file",
				Request::get(url),
				Resend::Safe,
			)
			.await?
			.largest
			.xok()
	}

	/// Keep a file on the server, for its address. One nobody is sent is seen by
	/// nobody.
	async fn upload(&self, name: &str, media: &MediaBytes) -> Result<SmolStr> {
		#[derive(Deserialize)]
		struct Uploaded {
			content_uri: SmolStr,
		}
		let request = Request::post(self.client().media_url(&["upload"]))
			.with_param("filename", name)
			.with_header_raw("content-type", media.media_type().as_str())
			.with_body(media.bytes().clone());
		self.client()
			.call::<Uploaded>("upload", request, Resend::Safe)
			.await?
			.content_uri
			.xok()
	}

	/// What `message` is, a file of it kept first.
	async fn content(&self, message: MatrixSend) -> Result<Json> {
		match message {
			MatrixSend::Text(words) => {
				let mut content = json!({ "msgtype": "m.text" });
				words.put(&mut content, &words.mentions);
				MatrixSend::check(&content, &words.markdown)?;
				content
			}
			MatrixSend::File {
				name,
				media,
				caption,
			} => {
				let mut content = json!({
					"msgtype": MatrixSend::file_kind(media.media_type()),
					"body": name,
					"filename": name,
					"info": {
						"mimetype": media.media_type().as_str(),
						"size": media.bytes().len(),
					},
					"m.mentions": {},
				});
				if let Some(words) = caption {
					words.put(&mut content, &words.mentions);
					MatrixSend::check(&content, &words.markdown)?;
				}
				content["url"] =
					self.upload(&name, &media).await?.as_str().into();
				content
			}
		}
		.xok()
	}

	/// Make one event, once under `key`, by
	/// <https://spec.matrix.org/latest/client-server-api/#put_matrixclientv3roomsroomidsendeventtypetxnid>.
	async fn put(
		&self,
		action: &str,
		room: &str,
		content: &Json,
		key: &CallToken,
	) -> Result<SmolStr> {
		let key = key.vendor_key().to_string();
		let kind = MatrixEvent::MESSAGE;
		let url = self
			.client()
			.client_url("v3", &["rooms", room, "send", kind, &key]);
		let request = Request::put(url).with_json_body(content)?;
		self.client()
			.call::<MatrixMade>(action, request, Self::keyed())
			.await?
			.event_id
			.xok()
	}

	/// Empty one event for good, however often it is asked.
	async fn redact(&self, room: &str, event: &str) -> Result {
		let key = CallToken::new(format!("redact {room} {event}"));
		let key = key.vendor_key().to_string();
		let url = self
			.client()
			.client_url("v3", &["rooms", room, "redact", event, &key]);
		let request = Request::put(url).with_json_body(&json!({}))?;
		self.client().settle("delete", request).await
	}

	/// The edits of an event, which emptying it leaves as they are.
	async fn edits(&self, room: &str, event: &str) -> Result<Vec<MatrixEvent>> {
		let mut edits = Vec::new();
		let mut from: Option<PageCursor> = None;
		loop {
			let url = self.relations_url(room, event, "m.replace");
			let mut request = Request::get(url)
				.with_param("dir", "b")
				.with_param("limit", Self::PAGE);
			if let Some(from) = &from {
				request = request.with_param("from", from.as_str());
			}
			let page = self.link.read::<MatrixPage>("edits", request).await?;
			edits.extend(MatrixEvent::all(&page.chunk));
			from = Self::next(page.end, from.as_ref());
			if from.is_none() {
				return edits.xok();
			}
		}
	}

	/// A room that goes on as another as the contract says it, any other error
	/// as it is.
	async fn explain(&self, room: &str, err: BevyError) -> BevyError {
		if !MatrixClient::is_kind(&err, ApiFailureKind::Forbidden) {
			return err;
		}
		let tombstone = self.link.state(room, "m.room.tombstone", "").await;
		let moved = tombstone.ok().flatten().and_then(|content| {
			MatrixIds::thread(content["replacement_room"].as_str()?, None).ok()
		});
		match moved {
			Some(to) => VendorThreadError::Moved { to }.into(),
			None => err,
		}
	}

	// ---- direct rooms ----

	/// The room the account and `user` are in alone, one that is not encrypted
	/// before one that is.
	async fn direct_with(&self, user: &str) -> Result<Option<SmolStr>> {
		let direct = self.link.direct().await?;
		let held = direct[user]
			.as_array()
			.into_iter()
			.flatten()
			.filter_map(Json::as_str)
			.map(SmolStr::new)
			.collect::<Vec<_>>();
		if held.is_empty() {
			return None.xok();
		}
		let joined = self.link.joined().await?;
		let mut encrypted = None;
		for room in held.into_iter().filter(|room| joined.contains(room)) {
			let member = self.link.state(&room, MatrixEvent::MEMBER, user);
			let is_there = member.await?.is_some_and(|member| {
				matches!(member["membership"].as_str(), Some("join" | "invite"))
			});
			if !is_there {
				continue;
			}
			match self.link.state(&room, "m.room.encryption", "").await? {
				None => return Some(room).xok(),
				Some(_) => encrypted = encrypted.or(Some(room)),
			}
		}
		encrypted.xok()
	}

	/// A room for the account and `user`, by
	/// <https://spec.matrix.org/latest/client-server-api/#post_matrixclientv3createroom>.
	async fn create_direct(&self, user: &str) -> Result<SmolStr> {
		#[derive(Deserialize)]
		struct Created {
			room_id: SmolStr,
		}
		let url = self.client().client_url("v3", &["createRoom"]);
		let request = Request::post(url).with_json_body(&json!({
			"preset": "private_chat",
			"invite": [user],
			"is_direct": true,
		}))?;
		let resend = Resend::Once {
			look: "look among the account's rooms",
		};
		let room = self
			.client()
			.call::<Created>("open", request, resend)
			.await?
			.room_id;
		// it is open whatever becomes of this
		if let Err(err) = self.link.set_direct(user, &room).await {
			warn!(
				"a room was opened that Matrix is not told is a direct one, so \
				 another is opened the next time: {err}"
			);
		}
		room.xok()
	}
}

impl ProductProvider for MatrixThreads {
	fn id(&self) -> &'static str { Matrix::ID }
	fn describe(&self) -> String { self.link.describe() }
}

impl VendorThreadProvider for MatrixThreads {
	fn lacks(&self, _: VendorThreadAbility) -> Option<&'static str> { None }

	fn text_limit(&self) -> TextLimit { MatrixSend::TEXT }

	fn me(&self) -> Reply<Actor> {
		let link = self.link.clone();
		Box::pin(async move {
			let me = link.me().await?;
			let name = link.client().display_name(&me).await?;
			Actor::new_with_id(
				MatrixIds::actor(&me)?,
				name.as_deref().unwrap_or(MatrixIds::local_name(&me)),
				ActorKind::Agent,
			)
			.xok()
		})
	}

	fn send(
		&self,
		thread: VendorThreadId,
		posts: Vec<IntoPost>,
		reply_to: Option<VendorPostId>,
		token: CallToken,
	) -> Reply<Vec<VendorPostId>> {
		let this = self.clone();
		Box::pin(async move {
			// 1. what can be refused before anything is made
			let place = MatrixIds::place(&thread)?;
			let reply_to =
				reply_to.as_ref().map(MatrixIds::event).transpose()?;
			let messages = MatrixSend::all(posts, &this.link.me().await?)?;
			let largest = messages.iter().filter_map(|message| match message {
				MatrixSend::File { media, .. } => Some(media.bytes().len()),
				MatrixSend::Text(_) => None,
			});
			if let Some(found) = largest.max()
				&& let Some(limit) = this.largest_file().await?
				&& found > limit
			{
				return Err(
					VendorThreadError::FileTooLarge { limit, found }.into()
				);
			}
			this.refuse_encrypted(&place.room).await?;

			// 2. each of them, the first the answer
			let mut relation = this.relation(&place, reply_to).await?;
			let mut sent = Vec::new();
			for (index, message) in messages.into_iter().enumerate() {
				let key = match index {
					0 => token.clone(),
					index => token.part(index),
				};
				let made = async {
					let mut content = this.content(message).await?;
					if let Some(relation) = &relation {
						content["m.relates_to"] = relation.clone();
					}
					this.put("send", &place.room, &content, &key).await
				}
				.await;
				match made {
					Ok(event) => sent.push(MatrixIds::post(&event)?),
					Err(err) if sent.is_empty() => {
						return Err(this.explain(&place.room, err).await);
					}
					Err(err) => {
						warn!("a part of a send to Matrix failed: {err}");
						return Err(
							VendorThreadError::PartlySent { sent }.into()
						);
					}
				}
				// the rest stay in the thread, and answer nothing themselves
				relation = relation.filter(|_| place.root.is_some()).map(
					|mut relation| {
						relation["is_falling_back"] = true.into();
						relation
					},
				);
			}
			sent.xok()
		})
	}

	/// A file by its `mxc://` address, by
	/// <https://spec.matrix.org/latest/client-server-api/#get_matrixclientv1mediadownloadservernamemediaid>.
	fn read_file(&self, file: VendorFile) -> Reply<MediaBytes> {
		let this = self.clone();
		Box::pin(async move {
			let is_plain = |text: &str, others: &str| {
				!text.is_empty()
					&& text.chars().all(|char| {
						char.is_ascii_alphanumeric() || others.contains(char)
					})
			};
			// whoever sent it wrote this
			let (server, media) = file
				.reference
				.strip_prefix("mxc://")
				.and_then(|address| address.split_once('/'))
				.filter(|(server, media)| {
					is_plain(server, ".-:[]")
						&& server.contains(|char: char| char != '.')
						&& is_plain(media, "_-")
				})
				.ok_or_else(|| {
					bevyhow!("`{}` is no file of Matrix", file.reference)
				})?;
			let segments = ["media", "download", server, media];
			let url = this.client().client_url("v1", &segments);
			let response = this
				.client()
				.send("read file", Request::get(url), Resend::Safe)
				.await?;
			let media_type = response
				.parts
				.headers
				.first_raw("content-type")
				.map(MediaType::from_content_type)
				.unwrap_or(MediaType::Bytes);
			MediaBytes::new(media_type, response.body).xok()
		})
	}

	fn list(&self, _: Option<PageCursor>) -> Reply<Paged<VendorThread>> {
		let link = self.link.clone();
		Box::pin(async move {
			let rooms = link.rooms(None).await?;
			let ids = rooms
				.iter()
				.map(|room| room.thread.id.clone())
				.collect::<HashSet<_>>();
			rooms
				.into_iter()
				.filter(|room| room.is_talk)
				// the one it goes on as is here in its place
				.filter(|room| {
					!room
						.replacement
						.as_ref()
						.and_then(|to| MatrixIds::thread(to, None).ok())
						.is_some_and(|to| ids.contains(&to))
				})
				.map(|room| room.thread)
				.collect::<Vec<_>>()
				.xmap(Paged::whole)
				.xok()
		})
	}

	fn history(
		&self,
		thread: VendorThreadId,
		page: Option<PageCursor>,
	) -> Reply<Paged<VendorPost>> {
		let this = self.clone();
		Box::pin(async move {
			let place = MatrixIds::place(&thread)?;
			match &place.root {
				Some(root) => this.thread_page(&place.room, root, page).await,
				None => this.room_page(&place.room, page).await,
			}
		})
	}

	/// By <https://spec.matrix.org/latest/client-server-api/#get_matrixclientv3roomsroomidjoined_members>,
	/// a thread's people being the room's.
	fn actors(
		&self,
		thread: VendorThreadId,
		_: Option<PageCursor>,
	) -> Reply<Paged<Actor>> {
		#[derive(Deserialize)]
		struct Members {
			joined: BTreeMap<SmolStr, Member>,
		}
		#[derive(Deserialize)]
		struct Member {
			#[serde(default)]
			display_name: Option<SmolStr>,
		}
		let this = self.clone();
		Box::pin(async move {
			let MatrixPlace { room, .. } = MatrixIds::place(&thread)?;
			let url = this.client().client_url("v3", &[
				"rooms",
				&room,
				"joined_members",
			]);
			let me = this.link.me().await?;
			this.link
				.read::<Members>("actors", Request::get(url))
				.await?
				.joined
				.into_iter()
				.map(|(user, member)| {
					Actor::new_with_id(
						MatrixIds::actor(&user)?,
						member
							.display_name
							.as_deref()
							.filter(|name| !name.trim().is_empty())
							.unwrap_or(MatrixIds::local_name(&user)),
						match user == me {
							true => ActorKind::Agent,
							false => ActorKind::User,
						},
					)
					.xok()
				})
				.collect::<Result<Vec<_>>>()?
				.xmap(Paged::whole)
				.xok()
		})
	}

	fn open(&self, actor: ActorId) -> Reply<VendorThread> {
		let this = self.clone();
		Box::pin(async move {
			let user = MatrixIds::user(&actor)?;
			if user == this.link.me().await? {
				bevybail!("`{user}` is the account itself");
			}
			let room = match this.direct_with(&user).await? {
				Some(room) => room,
				None => this.create_direct(&user).await?,
			};
			VendorThread {
				kind: VendorThreadKind::Direct,
				..this.link.room(&room).await?.thread
			}
			.xok()
		})
	}

	/// By <https://spec.matrix.org/latest/client-server-api/#event-replacements>,
	/// a file keeping its bytes and taking another caption.
	fn edit(
		&self,
		thread: VendorThreadId,
		post: VendorPostId,
		text: String,
	) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			// 1. what it says now, which only its author may change
			let MatrixPlace { room, .. } = MatrixIds::place(&thread)?;
			let id = MatrixIds::event(&post)?;
			let me = this.link.me().await?;
			let words = MatrixSend::write(&text, &me)?;
			let event = this.link.event(&room, &id).await?;
			if event.sender != me {
				bevybail!(
					"`{post}` was said by another, who alone may edit it"
				);
			}
			if event.kind != MatrixEvent::MESSAGE || !event.is_said() {
				bevybail!("`{post}` holds no words to change");
			}
			this.refuse_encrypted(&room).await?;
			// 2. the same with other words
			let mut next = event.latest().clone();
			let held = next["m.mentions"]["user_ids"].clone();
			if let Some(next) = next.as_object_mut() {
				next.remove("m.relates_to");
			}
			words.put(&mut next, &words.mentions);
			// 3. over it, as a client that knows no edits shows it, ringing
			// only whom it did not before
			let rings = words
				.mentions
				.iter()
				.filter(|user| {
					!held.as_array().is_some_and(|held| {
						held.iter().any(|held| held == user.as_str())
					})
				})
				.cloned()
				.collect::<Vec<_>>();
			let mut content = next.clone();
			words.put(&mut content, &rings);
			for key in ["body", "formatted_body"] {
				if let Some(held) = content[key].as_str() {
					content[key] = format!("* {held}").into();
				}
			}
			content["m.new_content"] = next;
			content["m.relates_to"] =
				json!({ "rel_type": "m.replace", "event_id": id });
			MatrixSend::check(&content, &text)?;
			this.put("edit", &room, &content, &CallToken::mint())
				.await?;
			OK
		})
	}

	/// Its edits go first, since each says what it said and none goes with it.
	fn delete(&self, thread: VendorThreadId, post: VendorPostId) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let MatrixPlace { room, .. } = MatrixIds::place(&thread)?;
			let id = MatrixIds::event(&post)?;
			let event = this.link.event(&room, &id).await?;
			for edit in this.edits(&room, &id).await? {
				if edit.sender == event.sender && !edit.event_id.is_empty() {
					this.redact(&room, &edit.event_id).await?;
				}
			}
			this.redact(&room, &id).await
		})
	}

	/// By <https://spec.matrix.org/latest/client-server-api/#receipts>, what
	/// is in no thread being of the one called `main`.
	fn mark_read(&self, thread: VendorThreadId, post: VendorPostId) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let MatrixPlace { room, root } = MatrixIds::place(&thread)?;
			let event = MatrixIds::event(&post)?;
			let segments = ["rooms", &room, "receipt", "m.read", &event];
			let url = this.client().client_url("v3", &segments);
			let request = Request::post(url).with_json_body(&json!({
				"thread_id": root
					.filter(|root| root != &event)
					.unwrap_or("main".into()),
			}))?;
			this.client().settle("mark read", request).await
		})
	}

	/// By <https://spec.matrix.org/latest/client-server-api/#typing-notifications>,
	/// which a room has and a thread of it has not.
	fn show_typing(&self, thread: VendorThreadId) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let MatrixPlace { room, .. } = MatrixIds::place(&thread)?;
			let me = this.link.me().await?;
			let url = this
				.client()
				.client_url("v3", &["rooms", &room, "typing", &me]);
			let request = Request::put(url).with_json_body(&json!({
				"typing": true,
				"timeout": Self::TYPING.as_millis() as u64,
			}))?;
			this.client().settle("show typing", request).await
		})
	}
}
