//! [`MessengerLink`], what the parts of a [`Messenger`] tag share.
use super::types::*;
use crate::graph::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

/// One Page's clients, and who it is, shared by the handle, the feed and the
/// hook of its tag.
///
/// A thread goes by the person in it, whose id is what a send takes and what a
/// conversation is found by.
#[derive(Clone)]
pub(super) struct MessengerLink {
	graph: ApiClient,
	/// The same, held to the pace a Page's conversations are read at.
	conversations: ApiClient,
	/// The account's name.
	account: SmolStr,
	page: Arc<Mutex<Option<MessengerPerson>>>,
}

impl MessengerLink {
	/// "Your app can make 2 calls per second per Facebook Page"
	/// ([Rate limits](https://developers.facebook.com/documentation/business-messaging/messenger-platform/overview/rate-limiting#conversations-api)).
	pub const PACE: Pace = Pace {
		at_once: 0,
		per_minute: 120,
	};
	/// Conversations on a page of them.
	const PAGE: &'static str = "50";

	pub fn new(
		graph: ApiClient,
		conversations: ApiClient,
		account: impl Into<SmolStr>,
	) -> Self {
		Self {
			graph,
			conversations,
			account: account.into(),
			page: default(),
		}
	}

	pub fn graph(&self) -> &ApiClient { &self.graph }
	pub fn describe(&self) -> String { format!("messenger `{}`", self.account) }

	/// The Page itself, asked for once a run.
	pub async fn page(&self) -> Result<MessengerPerson> {
		let held = || self.page.lock().unwrap_or_else(PoisonError::into_inner);
		if let Some(page) = held().clone() {
			return page.xok();
		}
		let request = Request::get("me").with_param("fields", "id,name");
		let page = self
			.graph
			.send("get me", request, Resend::Safe)
			.await?
			.json::<MessengerPerson>()?;
		*held() = Some(page.clone());
		page.xok()
	}

	// ---- conversations ----

	/// Those of the Page, the last written in first.
	pub async fn conversations(
		&self,
		page: Option<PageCursor>,
	) -> Result<Paged<Conversation>> {
		let mut request = Self::listing()
			.with_param("fields", Conversation::FIELDS)
			.with_param("limit", Self::PAGE);
		if let Some(page) = page {
			request = request.with_param("after", page.as_str());
		}
		self.conversations
			.send("list conversations", request, Resend::Safe)
			.await?
			.json::<GraphPage<Conversation>>()?
			.paged(Ok)
	}

	/// The one with `person`, `fields` of it.
	///
	/// # Errors
	/// Errors as not found where they never wrote to the Page.
	pub async fn conversation_with(
		&self,
		person: &str,
		fields: &str,
	) -> Result<Conversation> {
		const ACTION: &str = "find conversation";
		let request = Self::listing()
			.with_param("user_id", person)
			.with_param("fields", fields);
		self.conversations
			.send(ACTION, request, Resend::Safe)
			.await?
			.json::<GraphPage<Conversation>>()?
			.paged(Ok)?
			.items
			.into_iter()
			.next()
			.ok_or_else(|| {
				ApiError {
					product: Messenger::ID.into(),
					action: ACTION.into(),
					failure: ApiFailure::new(
						ApiFailureKind::NotFound,
						"the Page has no conversation with that person",
					),
				}
				.into()
			})
	}

	fn listing() -> Request {
		Request::get("me/conversations").with_param("platform", "messenger")
	}

	/// A conversation with what was last said in it.
	pub async fn conversation(&self, id: &str) -> Result<Conversation> {
		let request = Request::get(Url::coerce("").push(id))
			.with_param("fields", &Conversation::fields_with_messages());
		self.conversations
			.send("get conversation", request, Resend::Safe)
			.await?
			.json()
	}

	/// When the message after `cursor` in a conversation was said, `None` for
	/// the last of it.
	pub async fn said_before(
		&self,
		conversation: &str,
		cursor: &PageCursor,
	) -> Result<Option<Timestamp>> {
		#[derive(Deserialize)]
		struct Said {
			#[serde(deserialize_with = "GraphTime::deserialize")]
			created_time: Timestamp,
		}
		let path = Url::coerce("").push(conversation).push("messages");
		let request = Request::get(path)
			.with_param("fields", "created_time")
			.with_param("limit", "1")
			.with_param("after", cursor.as_str());
		self.conversations
			.send("list messages", request, Resend::Safe)
			.await?
			.json::<GraphPage<Said>>()?
			.paged(Ok)?
			.items
			.first()
			.map(|said| said.created_time)
			.xok()
	}

	/// The files of one message, asked for again as each address lapses
	/// ([Message attachments](https://developers.facebook.com/docs/graph-api/reference/message#edges)).
	pub async fn attachments(
		&self,
		message: &str,
	) -> Result<Vec<MessengerAttachment>> {
		let path = Url::coerce("").push(message).push("attachments");
		self.conversations
			.send("list attachments", Request::get(path), Resend::Safe)
			.await?
			.json::<GraphPage<MessengerAttachment>>()?
			.paged(Ok)?
			.items
			.xok()
	}

	// ---- as the contract has them ----

	/// Everybody in it, the Page among them.
	pub fn people(
		conversation: &mut Conversation,
	) -> Result<Vec<MessengerPerson>> {
		match conversation.participants.take() {
			Some(people) => people.paged(Ok)?.items,
			None => Vec::new(),
		}
		.xok()
	}

	/// The thread with whoever is not the Page, `None` where Meta names nobody.
	pub async fn thread(
		&self,
		conversation: &mut Conversation,
	) -> Result<Option<VendorThread>> {
		let page = self.page().await?;
		Self::people(conversation)?
			.into_iter()
			.find(|person| person.id != page.id)
			.map(|person| {
				VendorThread {
					id: Self::thread_id(&person.id)?,
					name: person.name,
					kind: VendorThreadKind::Direct,
				}
				.xok()
			})
			.transpose()
	}

	fn thread_id(person: &str) -> Result<VendorThreadId> {
		VendorThreadId::from_parts(&[person])
	}

	/// The person a thread is with.
	pub fn person_of(thread: &VendorThreadId) -> Result<SmolStr> {
		match thread.parts().as_slice() {
			[person] => person.clone().xok(),
			_ => bevybail!("`{thread}` is no thread of Messenger's"),
		}
	}

	pub async fn actor(&self, person: &MessengerPerson) -> Result<Actor> {
		let is_page = self.page().await?.id == person.id;
		Actor::new_with_id(
			VendorActor::id(Messenger::ID, &person.id)?,
			person.name.as_ref().unwrap_or(&person.id).as_str(),
			match is_page {
				true => ActorKind::Agent,
				false => ActorKind::User,
			},
		)
		.xok()
	}

	/// What was said, and in the order it was. The conversation answers the
	/// newest first.
	pub async fn posts(
		&self,
		messages: Vec<MessengerMessage>,
	) -> Result<Vec<VendorPost>> {
		let mut posts = Vec::with_capacity(messages.len());
		for message in messages.into_iter().rev() {
			posts.extend(self.post(message).await?);
		}
		posts.xok()
	}

	/// `None` for what says nothing, ie a sticker.
	async fn post(
		&self,
		message: MessengerMessage,
	) -> Result<Option<VendorPost>> {
		let Some(author) = &message.from else {
			return None.xok();
		};
		let files = match message.attachments {
			Some(attachments) => attachments.paged(Ok)?.items,
			None => Vec::new(),
		}
		.into_iter()
		.filter(|file| file.url().is_some() && !file.is_sticker())
		.map(|file| VendorFile {
			reference: MessengerFileRef::write(&message.id, &file.id),
			name: file.name,
			media_type: file.mime_type.as_deref().map(MediaType::from),
			size: file.size,
		})
		.collect::<Vec<_>>();
		let mut text = PostMarkup::plain(message.message.trim()).to_markdown();
		let shares = match message.shares {
			Some(shares) => shares.paged(Ok)?.items,
			None => Vec::new(),
		};
		for share in &shares {
			// a link typed out is a share of itself
			if let Some(url) = share.url()
				&& !message.message.contains(&url.to_string())
			{
				if !text.is_empty() {
					text.push_str("\n\n");
				}
				text.push_str(&Self::link(share.name.as_deref(), url));
			}
		}
		if text.is_empty() && files.is_empty() {
			return None.xok();
		}
		VendorPost {
			id: VendorPostId::parse(&message.id)?,
			author: self.actor(author).await?,
			text,
			files,
			sent: message.created_time,
			reply_to: message
				.reply_to
				.map(|quoted| VendorPostId::parse(&quoted.mid))
				.transpose()?,
			thread: None,
		}
		.xsome()
		.xok()
	}

	fn link(name: Option<&str>, url: &Url) -> String {
		let mut markup =
			PostMarkup::plain(name.unwrap_or(url.to_string().as_str()));
		markup.spans.push(PostMarkupSpan {
			range: 0..markup.text.len(),
			mark: PostMark::Link(url.clone()),
		});
		markup.to_markdown()
	}

	/// `post` as the change it lands as, `None` for the Page's own. Everything
	/// said to a Page is to the account.
	pub async fn change(
		&self,
		thread: &VendorThread,
		post: VendorPost,
	) -> Result<Option<Change>> {
		if post.author.kind() == ActorKind::Agent {
			return None.xok();
		}
		let id = post.id.as_str().into();
		PostArrival {
			product: Messenger::ID.into(),
			account: self.account.clone(),
			thread: thread.clone(),
			event: PostEvent::Posted(post),
			addressed: true,
		}
		.into_change(id)
		.xsome()
		.xok()
	}
}

/// A file by its message and its own id, never by its address, which lapses
/// and which whoever is asked for one could be given another in place of.
pub(super) struct MessengerFileRef;

impl MessengerFileRef {
	pub fn write(message: &str, file: &str) -> SmolStr {
		format!("{message}:{file}").into()
	}

	/// The message and the file, an older message's id holding a `:` too.
	pub fn read(reference: &str) -> Result<(&str, &str)> {
		reference
			.rsplit_once(':')
			.ok_or_else(|| bevyhow!("`{reference}` is no file of Messenger's"))
	}
}
