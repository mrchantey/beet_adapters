//! [`MetaInbox`], the conversations of a Page or an Instagram account.
use super::platform::*;
use super::types::*;
use crate::graph::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

/// One business's clients, and who it is, shared by the handle, the feed and
/// the hook of its tag.
///
/// A thread goes by the person in it, whose id is what a send takes and what a
/// conversation is found by.
#[derive(Clone)]
pub(crate) struct MetaInbox {
	platform: &'static InboxPlatform,
	graph: ApiClient,
	/// The same, held to the pace conversations are read at.
	conversations: ApiClient,
	/// The account's name.
	account: SmolStr,
	/// Which of the accounts shared with the token it is, `None` for a token
	/// that is the inbox's own.
	tenant: Option<TenantRef>,
	/// Whose own the token is.
	owner: Arc<Mutex<Option<InboxPerson>>>,
}

impl MetaInbox {
	/// "Your app can make 2 calls per second per Facebook Page"
	/// ([Rate limits](https://developers.facebook.com/documentation/business-messaging/messenger-platform/overview/rate-limiting#conversations-api)),
	/// and as many for an Instagram account
	/// ([Overview](https://developers.facebook.com/documentation/instagram-platform/overview#rate-limiting)).
	pub const PACE: Pace = Pace {
		at_once: 0,
		per_minute: 120,
		..Pace::UNLIMITED
	};
	/// Conversations on a page of them.
	const PAGE: &'static str = "50";

	/// The inbox of `tenant`, or of the token `graph` is authorized by where
	/// that is its own.
	pub fn new(
		platform: &'static InboxPlatform,
		mount: &ProductMount,
		graph: ApiClient,
		tenant: Option<TenantRef>,
	) -> Result<Self> {
		Self {
			platform,
			conversations: mount.paced(graph.clone(), Self::PACE)?,
			graph,
			account: mount.account()?.name().into(),
			tenant,
			owner: default(),
		}
		.xok()
	}

	pub fn platform(&self) -> &'static InboxPlatform { self.platform }
	pub fn graph(&self) -> &ApiClient { &self.graph }
	pub fn describe(&self) -> String {
		format!("{} `{}`", self.platform.product, self.account)
	}

	/// The Page or the account itself, asked for once a run.
	pub async fn owner(&self) -> Result<InboxPerson> {
		if let Some(tenant) = &self.tenant {
			let Tenant { id, name } = tenant.get().await?;
			return InboxPerson {
				id,
				name: Some(name),
			}
			.xok();
		}
		let held = || self.owner.lock().unwrap_or_else(PoisonError::into_inner);
		if let Some(owner) = held().clone() {
			return owner.xok();
		}
		let request = Request::get("me").with_param("fields", "id,name");
		let owner = self
			.graph
			.send("get me", request, Resend::Safe)
			.await?
			.json::<InboxPerson>()?;
		*held() = Some(owner.clone());
		owner.xok()
	}

	/// An edge of the Page or the account. `me` is a Page by its own token, and
	/// a system user by the one an Instagram account is shared with
	/// ([Get started](https://developers.facebook.com/documentation/instagram-platform/instagram-api-with-unified-login/get-started)).
	pub async fn edge(&self, name: &str) -> Result<Url> {
		let owner = match &self.tenant {
			Some(tenant) => tenant.get().await?.id,
			None => "me".into(),
		};
		Url::default().push(owner).push(name).xok()
	}

	// ---- conversations ----

	/// All of them, the last written in first.
	pub async fn conversations(
		&self,
		page: Option<PageCursor>,
	) -> Result<Paged<Conversation>> {
		let mut request = self
			.listing()
			.await?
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
	/// Errors as not found where they never wrote.
	pub async fn conversation_with(
		&self,
		person: &str,
		fields: &str,
	) -> Result<Conversation> {
		const ACTION: &str = "find conversation";
		let request = self
			.listing()
			.await?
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
					product: self.platform.product.into(),
					action: ACTION.into(),
					failure: ApiFailure::new(
						ApiFailureKind::NotFound,
						"there is no conversation with that person",
					),
				}
				.into()
			})
	}

	async fn listing(&self) -> Result<Request> {
		Request::get(self.edge("conversations").await?)
			.with_param("platform", self.platform.product)
			.xok()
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

	/// The files of one message, asked for again as each address lapses, by the
	/// [message's own field](https://developers.facebook.com/docs/graph-api/reference/message),
	/// its
	/// [`attachments` edge](https://developers.facebook.com/docs/graph-api/reference/message/attachments)
	/// being a Page's alone.
	pub async fn attachments(
		&self,
		message: &str,
	) -> Result<Vec<InboxAttachment>> {
		#[derive(Deserialize)]
		struct Held {
			attachments: Option<GraphPage<InboxAttachment>>,
		}
		let request = Request::get(Url::coerce("").push(message))
			.with_param("fields", "attachments");
		let held = self
			.conversations
			.send("list attachments", request, Resend::Safe)
			.await?
			.json::<Held>()?;
		match held.attachments {
			Some(attachments) => attachments.paged(Ok)?.items,
			None => Vec::new(),
		}
		.xok()
	}

	// ---- as the contract has them ----

	/// Everybody in it, the owner among them.
	pub fn people(conversation: &mut Conversation) -> Result<Vec<InboxPerson>> {
		match conversation.participants.take() {
			Some(people) => people.paged(Ok)?.items,
			None => Vec::new(),
		}
		.xok()
	}

	/// The thread with whoever is not the owner, `None` where Meta names nobody.
	pub async fn thread(
		&self,
		conversation: &mut Conversation,
	) -> Result<Option<VendorThread>> {
		let owner = self.owner().await?;
		Self::people(conversation)?
			.into_iter()
			.find(|person| person.id != owner.id)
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
			_ => bevybail!("`{thread}` is no thread of Meta's"),
		}
	}

	pub async fn actor(&self, person: &InboxPerson) -> Result<ThreadActor> {
		let is_owner = self.owner().await?.id == person.id;
		ThreadActor::new_with_id(
			VendorActor::id(self.platform.product, &person.id)?,
			person.name.as_ref().unwrap_or(&person.id).as_str(),
			match is_owner {
				true => ThreadActorKind::Agent,
				false => ThreadActorKind::User,
			},
		)
		.xok()
	}

	/// What was said, and in the order it was. The conversation answers the
	/// newest first.
	pub async fn posts(
		&self,
		messages: Vec<InboxMessage>,
	) -> Result<Vec<VendorPost>> {
		let mut posts = Vec::with_capacity(messages.len());
		for message in messages.into_iter().rev() {
			posts.extend(self.post(message).await?);
		}
		posts.xok()
	}

	/// `None` for what says nothing, ie a sticker.
	async fn post(&self, message: InboxMessage) -> Result<Option<VendorPost>> {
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
			reference: InboxFileRef::write(&message.id, &file.id),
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
				.and_then(|quoted| quoted.mid)
				.map(|post| VendorPostId::parse(&post))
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

	/// `post` as the change it lands as, `None` for the owner's own. Everything
	/// said to it is to the account.
	pub async fn change(
		&self,
		thread: &VendorThread,
		post: VendorPost,
	) -> Result<Option<Change>> {
		if post.author.kind() == ThreadActorKind::Agent {
			return None.xok();
		}
		let id = post.id.as_str().into();
		PostArrival {
			product: self.platform.product.into(),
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
pub(crate) struct InboxFileRef;

impl InboxFileRef {
	pub fn write(message: &str, file: &str) -> SmolStr {
		format!("{message}:{file}").into()
	}

	/// The message and the file, an older message's id holding a `:` too.
	pub fn read(reference: &str) -> Result<(&str, &str)> {
		reference
			.rsplit_once(':')
			.ok_or_else(|| bevyhow!("`{reference}` is no file of a message's"))
	}
}
