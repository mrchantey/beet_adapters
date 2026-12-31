//! [`ChatApi`], what the parts of a [`GoogleChat`] tag ask, and what a run has
//! learned.
use super::markup::*;
use super::product::*;
use super::types::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

#[derive(Clone)]
pub(super) struct ChatApi {
	/// `chat.googleapis.com`.
	api: ApiClient,
	/// `www.googleapis.com`, which says who the account is.
	person: ApiClient,
	account: SmolStr,
	known: Arc<Mutex<Known>>,
}

#[derive(Default)]
struct Known {
	me: Option<ChatMe>,
	/// The message each thread is beneath, by the thread's name.
	roots: HashMap<String, Option<ChatRoot>>,
	/// The other person of each direct space.
	others: HashMap<SmolStr, SmolStr>,
}

/// The person signed in.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct ChatMe {
	/// The one `users/{user}` has too.
	pub id: SmolStr,
	pub email: Option<SmolStr>,
}

/// The message a thread is beneath, and whose it is.
#[derive(Debug, Clone)]
struct ChatRoot {
	id: SmolStr,
	sender: Option<SmolStr>,
}

impl ChatApi {
	pub fn new(
		api: ApiClient,
		person: ApiClient,
		account: impl Into<SmolStr>,
	) -> Self {
		Self {
			api,
			person,
			account: account.into(),
			known: default(),
		}
	}

	pub fn account(&self) -> &SmolStr { &self.account }

	fn known(&self) -> MutexGuard<'_, Known> {
		self.known.lock().unwrap_or_else(PoisonError::into_inner)
	}

	/// The path of a space, or of a part of it.
	pub fn path<'a>(
		space: &str,
		segments: impl IntoIterator<Item = &'a str>,
	) -> Url {
		segments
			.into_iter()
			.fold(Url::coerce("v1/spaces").push(space), Url::push)
	}

	pub async fn read<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<T> {
		self.api.send(action, request, Resend::Safe).await?.json()
	}

	/// Send what lands the same however often it is sent.
	pub async fn write(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<ApiResponse> {
		self.api
			.send(action, request, GoogleReader::repeatable())
			.await
	}

	pub async fn bytes(&self, request: Request) -> Result<Vec<u8>> {
		let reply = self.api.send("read file", request, Resend::Safe).await?;
		reply.body.to_vec().xok()
	}

	/// Whether `err` is of something the account may not see, or that is gone,
	/// rather than of the account or the moment.
	pub fn is_closed(err: &BevyError) -> bool {
		err.downcast_ref::<ApiError>().is_some_and(|err| {
			matches!(
				err.failure.kind,
				ApiFailureKind::Forbidden | ApiFailureKind::NotFound
			)
		})
	}

	// ---- who and where ----

	/// The account, asked for once a run.
	pub async fn me(&self) -> Result<ChatMe> {
		if let Some(me) = self.known().me.clone() {
			return me.xok();
		}
		let request = Request::get("oauth2/v2/userinfo");
		let me = self
			.person
			.send("get user info", request, Resend::Safe)
			.await?
			.json::<ChatMe>()?;
		self.known().me = Some(me.clone());
		me.xok()
	}

	/// `user`, the account itself being an agent to whoever reads it.
	pub async fn actor(&self, user: &ChatUser) -> Result<ThreadActor> {
		let me = self.me().await?;
		let name = user.display_name.as_deref().unwrap_or(user.id());
		ThreadActor::new_with_id(
			ChatIds::actor(user.id())?,
			name,
			match user.is_bot() || user.id() == me.id {
				true => ThreadActorKind::Agent,
				false => ThreadActorKind::User,
			},
		)
		.xok()
	}

	/// The spaces the account is in, `most` of them at once.
	pub async fn spaces(
		&self,
		page: Option<PageCursor>,
		most: usize,
	) -> Result<Paged<ChatSpace>> {
		let mut request =
			Request::get("v1/spaces").with_param("pageSize", &most.to_string());
		if let Some(page) = &page {
			request = request.with_param("pageToken", page.as_str());
		}
		let answer = self.read::<ChatSpaces>("list spaces", request).await?;
		Paged {
			items: answer.spaces,
			next: Self::next(answer.next_page_token),
		}
		.xok()
	}

	pub async fn members(
		&self,
		space: &str,
		page: Option<PageCursor>,
	) -> Result<Paged<ChatUser>> {
		let mut request = Request::get(Self::path(space, ["members"]))
			.with_param("pageSize", "100");
		if let Some(page) = &page {
			request = request.with_param("pageToken", page.as_str());
		}
		let answer = self.read::<ChatMembers>("list members", request).await?;
		Paged {
			items: answer
				.memberships
				.into_iter()
				.filter_map(|membership| membership.member)
				.collect(),
			next: Self::next(answer.next_page_token),
		}
		.xok()
	}

	/// The name of the other person in a direct space, asked for once a run
	/// where nothing they said told of it.
	pub async fn other(&self, space: &str) -> Result<Option<SmolStr>> {
		if let Some(name) = self.known().others.get(space) {
			return name.clone().xsome().xok();
		}
		let me = self.me().await?;
		let name = self
			.members(space, None)
			.await?
			.items
			.into_iter()
			.find(|user| user.id() != me.id)
			.and_then(|user| user.display_name);
		if let Some(name) = &name {
			self.known().others.insert(space.into(), name.clone());
		}
		name.xok()
	}

	/// `space`, or the `thread` beneath a message of it, a direct one going by
	/// the other person's name where that is known.
	pub async fn thread(
		&self,
		space: &ChatSpace,
		thread: Option<&str>,
	) -> Result<VendorThread> {
		let Some(thread) = thread else {
			return VendorThread {
				id: ChatIds::thread(space.id(), None)?,
				name: space
					.display_name
					.clone()
					.filter(|name| !name.is_empty())
					.or_else(|| self.known().others.get(space.id()).cloned()),
				kind: space.kind(),
			}
			.xok();
		};
		let root = self.root(space.id(), thread).await?;
		VendorThread {
			id: ChatIds::thread(space.id(), Some(thread))?,
			name: None,
			kind: VendorThreadKind::Subthread {
				parent: ChatIds::thread(space.id(), None)?,
				beneath: root
					.map(|root| VendorPostId::parse(&root.id))
					.transpose()?,
			},
		}
		.xok()
	}

	/// The first message of a thread, asked for once a run.
	async fn root(
		&self,
		space: &str,
		thread: &str,
	) -> Result<Option<ChatRoot>> {
		let name = Self::thread_name(space, thread);
		if let Some(root) = self.known().roots.get(&name) {
			return root.clone().xok();
		}
		let request = Self::list(space)
			.with_param("filter", &format!("thread.name = {name}"))
			.with_param("orderBy", "createTime ASC")
			.with_param("pageSize", "1");
		let root = self
			.read::<ChatMessages>("list messages", request)
			.await?
			.messages
			.into_iter()
			.next()
			// one deleted leaves its replies
			.filter(|message| !message.thread_reply)
			.map(|message| ChatRoot {
				id: message.id().into(),
				sender: message.sender.as_ref().map(|user| user.id().into()),
			});
		self.known().roots.insert(name, root.clone());
		root.xok()
	}

	pub fn thread_name(space: &str, thread: &str) -> String {
		format!("spaces/{space}/threads/{thread}")
	}

	// ---- what is said ----

	fn list(space: &str) -> Request {
		Request::get(Self::path(space, ["messages"]))
			.with_param("markupSyntax", ChatMarkup::SYNTAX)
	}

	/// What was said in `space`, or in one thread of it, the newest page first
	/// and each page in the order it was said.
	pub async fn messages(
		&self,
		space: &str,
		thread: Option<&str>,
		page: Option<PageCursor>,
	) -> Result<Paged<ChatMessage>> {
		let mut request = Self::list(space)
			.with_param("orderBy", "createTime DESC")
			.with_param("pageSize", "100");
		if let Some(thread) = thread {
			let name = Self::thread_name(space, thread);
			request =
				request.with_param("filter", &format!("thread.name = {name}"));
		}
		if let Some(page) = &page {
			request = request.with_param("pageToken", page.as_str());
		}
		let mut answer =
			self.read::<ChatMessages>("list messages", request).await?;
		answer.messages.reverse();
		Paged {
			items: answer.messages,
			next: Self::next(answer.next_page_token),
		}
		.xok()
	}

	pub async fn message(&self, space: &str, id: &str) -> Result<ChatMessage> {
		let request = Request::get(Self::path(space, ["messages", id]))
			.with_param("markupSyntax", ChatMarkup::SYNTAX);
		self.read("get message", request).await
	}

	/// What is left of a deleted message, its event saying no more than its
	/// name and when it was made.
	pub async fn deleted(
		&self,
		space: &str,
		gone: &ChatMessage,
	) -> Result<Option<ChatMessage>> {
		let Some(created) = Timestamp::parse_iso8601(&gone.create_time) else {
			return None.xok();
		};
		let beside = |millis: i64| {
			Timestamp::from_millis(created.millis() + millis).format_iso8601()
		};
		// each bound is exclusive, and a time is kept to the microsecond
		let request = Self::list(space)
			.with_param("showDeleted", "true")
			.with_param("pageSize", "100")
			.with_param(
				"filter",
				&format!(
					"createTime > \"{}\" AND createTime < \"{}\"",
					beside(-1),
					beside(2)
				),
			);
		self.read::<ChatMessages>("list messages", request)
			.await?
			.messages
			.into_iter()
			.find(|message| message.name == gone.name)
			.xok()
	}

	/// What happened to the messages of `space` from `since` on, the oldest
	/// first.
	pub async fn events(
		&self,
		space: &str,
		since: Timestamp,
	) -> Result<Vec<ChatEvent>> {
		// the time asked from is left out of what is told
		let since = Timestamp::from_millis(since.millis() - 1).format_iso8601();
		let kinds = ChatEventKind::ALL
			.map(|kind| format!("event_types:\"{kind}\""))
			.join(" OR ");
		let filter = format!("start_time=\"{since}\" AND ({kinds})");
		let mut events = Vec::new();
		let mut page = None::<PageCursor>;
		loop {
			let mut request = Request::get(Self::path(space, ["spaceEvents"]))
				.with_param("filter", &filter)
				.with_param("pageSize", "100");
			if let Some(page) = &page {
				request = request.with_param("pageToken", page.as_str());
			}
			let answer = self
				.read::<ChatEvents>("list space events", request)
				.await?;
			events.extend(answer.space_events);
			page = Self::next(answer.next_page_token);
			if page.is_none() {
				return events.xok();
			}
		}
	}

	fn next(token: Option<String>) -> Option<PageCursor> {
		token.filter(|token| !token.is_empty()).map(PageCursor::new)
	}

	/// `message` as it was said, the mention of the account left out.
	pub async fn post(
		&self,
		space: &str,
		message: &ChatMessage,
	) -> Result<VendorPost> {
		let me = self.me().await?;
		let Some(sender) = &message.sender else {
			bevybail!("Google named nobody as its author");
		};
		VendorPost {
			id: VendorPostId::parse(message.id())?,
			author: self.actor(sender).await?,
			text: ChatMarkup::read(message, &me.id)?,
			files: message
				.attachment
				.iter()
				.map(ChatAttachment::vendor_file)
				.collect(),
			sent: ChatIds::time(&message.create_time)?,
			reply_to: message.quoted().map(VendorPostId::parse).transpose()?,
			// every one begins a thread, whether or not any is in it
			thread: message
				.thread_id()
				.filter(|_| !message.thread_reply)
				.map(|thread| ChatIds::thread(space, Some(thread)))
				.transpose()?,
		}
		.xok()
	}

	/// `message` of `space` as the change it lands as, `None` for one no other
	/// person said, `edited` being when it was made to say this.
	pub async fn change(
		&self,
		space: &ChatSpace,
		message: &ChatMessage,
		edited: Option<&str>,
	) -> Result<Option<Change>> {
		let me = self.me().await?;
		// 1. a bot is never answered, nor is the account itself
		let Some(sender) = message.sender.as_ref().filter(|sender| {
			message.is_said() && !sender.is_bot() && sender.id() != me.id
		}) else {
			return None.xok();
		};
		if space.is_direct()
			&& let Some(name) = &sender.display_name
		{
			self.known().others.insert(space.id().into(), name.clone());
		}
		// 2. where it was said, and whether that is to the account
		let addressed = space.is_direct()
			|| message.mentioned().any(|user| user.id() == me.id)
			|| self.answers(space.id(), message, &me.id).await?;
		let post = self.post(space.id(), message).await?;
		let id = format!("{}:{}", space.id(), message.id());
		let (event, id) = match edited {
			Some(time) => (PostEvent::Edited(post), format!("{id}@{time}")),
			None => (PostEvent::Posted(post), id),
		};
		PostArrival {
			product: GoogleChat::ID.into(),
			account: self.account.clone(),
			thread: self.thread(space, message.beneath()).await?,
			event,
			addressed,
		}
		.into_change(id.into())
		.xsome()
		.xok()
	}

	/// Whether `message` quotes something of `user`'s, or is in the thread
	/// beneath it.
	async fn answers(
		&self,
		space: &str,
		message: &ChatMessage,
		user: &str,
	) -> Result<bool> {
		if let Some(thread) = message.beneath() {
			let root = self.root(space, thread).await?;
			if root.and_then(|root| root.sender).as_deref() == Some(user) {
				return true.xok();
			}
		}
		let Some(quoted) = message.quoted() else {
			return false.xok();
		};
		match self.message(space, quoted).await {
			Ok(quoted) => quoted
				.sender
				.is_some_and(|sender| sender.id() == user)
				.xok(),
			Err(err) if Self::is_closed(&err) => false.xok(),
			Err(err) => Err(err),
		}
	}

	/// The change that `gone` is deleted.
	pub async fn deletion(
		&self,
		space: &ChatSpace,
		gone: &ChatMessage,
	) -> Result<Change> {
		let was = self.deleted(space.id(), gone).await?;
		PostArrival {
			product: GoogleChat::ID.into(),
			account: self.account.clone(),
			thread: self
				.thread(space, was.as_ref().and_then(ChatMessage::beneath))
				.await?,
			event: PostEvent::Deleted {
				author: was
					.as_ref()
					.and_then(|was| was.sender.as_ref())
					.map(|sender| ChatIds::actor(sender.id()))
					.transpose()?,
				post: VendorPostId::parse(gone.id())?,
			},
			addressed: false,
		}
		.into_change(format!("{}:{}@deleted", space.id(), gone.id()).into())
		.xok()
	}
}
