//! [`LineLink`], what the parts of a [`Line`] tag share.
use crate::prelude::*;
use crate::types::*;
use crate::words::*;
use beet::exports::futures_lite::future;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::OnceLock;
use std::sync::PoisonError;

/// One channel's client and what was heard by it, shared by the handle and the
/// hook of its tag.
#[derive(Clone)]
pub(crate) struct LineLink {
	client: LineClient,
	/// The account's name.
	account: SmolStr,
	notes: KeptNotes,
	/// Whether the token each event is answered with is held for a send.
	free_replies: bool,
	me: Arc<OnceLock<LineIdentity>>,
	heard: Arc<Mutex<LineHeard>>,
}

/// What this run was told, none of which outlives it.
#[derive(Default)]
struct LineHeard {
	/// What each person and group is called, by its id.
	names: HashMap<SmolStr, LapsingText>,
	/// What the last event of each chat may be answered with, once.
	reply_tokens: HashMap<SmolStr, LapsingText>,
}

/// Something good for a while.
struct LapsingText {
	text: SmolStr,
	expiry: Timestamp,
}

/// What a message is known by beside its id, told once and kept by it.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct LineNote {
	/// What it is quoted by, for ever
	/// ([Get quote tokens](https://developers.line.biz/en/docs/messaging-api/get-quote-tokens/)).
	pub quote_token: Option<SmolStr>,
	/// What it is marked read by, for ever
	/// ([Mark messages as read](https://developers.line.biz/en/docs/messaging-api/mark-as-read/)).
	pub read_token: Option<SmolStr>,
	/// Whether the account sent it.
	pub is_own: bool,
	/// Whether its author took it back, which is all then kept of it.
	pub is_unsent: bool,
}

impl LapsingText {
	fn new(text: impl Into<SmolStr>, good: Duration) -> Self {
		Self {
			text: text.into(),
			expiry: Timestamp::now() + good,
		}
	}
	fn is_good(&self) -> bool { self.expiry > Timestamp::now() }
}

impl LineLink {
	/// How long a name is not asked for again.
	const NAMED: Duration = Duration::from_secs(60 * 60);
	/// How long a reply token is held, "within one minute after receiving the
	/// webhook"
	/// ([Reply token](https://developers.line.biz/en/reference/messaging-api/#send-reply-message-reply-token)),
	/// with some left to use it in.
	const REPLIES: Duration = Duration::from_secs(50);
	/// How long names are waited for, LINE giving up on an answer after two
	/// seconds
	/// ([request_timeout](https://developers.line.biz/en/docs/messaging-api/check-webhook-error-statistics/#reason-request-timeout)).
	const NAMING: Duration = Duration::from_secs(1);
	/// How many are asked for at once.
	const AT_ONCE: usize = 10;

	pub fn new(mount: &ProductMount, free_replies: bool) -> Result<Self> {
		Self {
			client: LineClient::new(mount.api(
				LineClient::base()?,
				Audience::Account,
				crate::reader::LineReader,
			)?),
			account: mount.account()?.name().into(),
			notes: mount.notes(),
			free_replies,
			me: default(),
			heard: default(),
		}
		.xok()
	}

	pub fn client(&self) -> &LineClient { &self.client }
	pub fn has_free_replies(&self) -> bool { self.free_replies }
	pub fn describe(&self) -> String {
		format!("{} `{}`", Line::ID, self.account)
	}

	/// The Official Account, asked for once a run.
	pub async fn me(&self) -> Result<LineIdentity> {
		if let Some(me) = self.me.get() {
			return me.clone().xok();
		}
		let me = self.client.identity().await?;
		self.me.get_or_init(|| me).clone().xok()
	}

	// ---- what is kept ----

	/// What was kept of `post`, `None` where nothing was, or not since.
	pub async fn note(&self, post: &str) -> Result<Option<LineNote>> {
		self.notes.get(post).await
	}

	/// Keep what LINE said of a message as it was made.
	pub async fn keep_sent(&self, sent: &LineSentMessage) -> Result {
		let note = LineNote {
			quote_token: sent.quote_token.clone(),
			is_own: true,
			..default()
		};
		self.notes.keep(sent.id()?.as_str(), note).await
	}

	/// The token the last thing said in `chat` may be answered with, no longer
	/// held once taken.
	pub fn take_reply_token(&self, chat: &LineChat) -> Option<SmolStr> {
		self.heard()
			.reply_tokens
			.remove(chat.id())
			.filter(LapsingText::is_good)
			.map(|held| held.text)
	}

	// ---- names ----

	/// Somebody in `chat`, as LINE says now.
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::NotFound`] for one it will not name, for
	/// the reasons of
	/// [Consent](https://developers.line.biz/en/docs/messaging-api/user-consent/).
	pub async fn profile(
		&self,
		chat: &LineChat,
		user: &str,
	) -> Result<ThreadActor> {
		#[derive(Deserialize)]
		#[serde(rename_all = "camelCase")]
		struct Profile {
			display_name: SmolStr,
		}
		let request = Request::get(chat.profile(user));
		let name = self
			.client
			.call::<Profile>("get profile", request, Resend::Safe)
			.await?
			.display_name;
		self.keep_name(user, name.clone());
		Self::actor(user, &name)
	}

	/// Somebody in `chat`, asked for where they were not lately, one LINE will
	/// not name having an empty name.
	pub async fn person(
		&self,
		chat: &LineChat,
		user: &str,
	) -> Result<ThreadActor> {
		if let Some(name) = self.name(user) {
			return Self::actor(user, &name);
		}
		match Self::known(self.profile(chat, user).await)? {
			Some(person) => person.xok(),
			None => {
				self.keep_name(user, default());
				Self::actor(user, "")
			}
		}
	}

	/// Ask what a group is called, no call telling a room's name
	/// ([Get group chat summary](https://developers.line.biz/en/reference/messaging-api/#get-group-summary)).
	async fn learn_group(&self, group: &str) -> Result {
		#[derive(Deserialize)]
		#[serde(rename_all = "camelCase")]
		struct Summary {
			group_name: SmolStr,
		}
		if self.name(group).is_none() {
			let request = Request::get(format!("v2/bot/group/{group}/summary"));
			let summary = self
				.client
				.call::<Summary>("get group", request, Resend::Safe)
				.await;
			let name = Self::known(summary)?
				.map(|summary| summary.group_name)
				.unwrap_or_default();
			self.keep_name(group, name);
		}
		OK
	}

	/// Ask what everybody and every group of `events` is called, for no longer
	/// than a delivery can wait: one not known by then has no name.
	async fn learn_names(&self, events: &[LineEvent]) {
		let mut asked = HashSet::new();
		let mut names = Vec::new();
		for event in events {
			if let Some(user) = &event.user
				&& asked.insert(user)
			{
				names.push((&event.chat, Some(user)));
			}
			if let LineChat::Group(group) = &event.chat
				&& asked.insert(group)
			{
				names.push((&event.chat, None));
			}
		}
		let asked = names.into_iter().map(|(chat, user)| async move {
			let learned = match user {
				Some(user) => self.person(chat, user).await.map(drop),
				None => self.learn_group(chat.id()).await,
			};
			if let Err(err) = learned {
				debug!("not named in time to be told of: {err}");
			}
		});
		let learned = async {
			async_ext::join_all_bounded(Self::AT_ONCE, asked).await;
		};
		future::or(learned, Self::wait(Self::NAMING)).await;
	}

	/// What was answered, `None` for somebody or somewhere not to be had.
	pub fn known<T>(answer: Result<T>) -> Result<Option<T>> {
		match answer {
			Ok(answer) => Some(answer).xok(),
			Err(err) => match err.downcast_ref::<ApiError>() {
				Some(refused)
					if refused.failure.kind == ApiFailureKind::NotFound =>
				{
					None.xok()
				}
				_ => Err(err),
			},
		}
	}

	fn actor(user: &str, name: &str) -> Result<ThreadActor> {
		ThreadActor::new_with_id(
			VendorActor::id(Line::ID, user)?,
			name,
			ThreadActorKind::User,
		)
		.xok()
	}

	/// What `id` was lately called, empty for one LINE would not name.
	fn name(&self, id: &str) -> Option<SmolStr> {
		self.heard()
			.names
			.get(id)
			.filter(|held| held.is_good())
			.map(|held| held.text.clone())
	}

	fn keep_name(&self, id: &str, name: SmolStr) {
		let mut heard = self.heard();
		heard.names.retain(|_, held| held.is_good());
		heard
			.names
			.insert(id.into(), LapsingText::new(name, Self::NAMED));
	}

	fn heard(&self) -> MutexGuard<'_, LineHeard> {
		self.heard.lock().unwrap_or_else(PoisonError::into_inner)
	}

	/// The future `Send` on every target.
	async fn wait(time: Duration) {
		cfg_if! {
			if #[cfg(target_arch = "wasm32")] {
				beet::exports::SendWrapper::new(time_ext::sleep(time)).await;
			} else {
				time_ext::sleep(time).await;
			}
		}
	}

	// ---- what is said ----

	/// What `delivery` says as it lands, an event that will not read beside
	/// the others.
	///
	/// # Errors
	/// Errors where what must be kept of it cannot be.
	pub async fn changes(&self, delivery: LineDelivery) -> Result<Vec<Change>> {
		// 1. each event alone
		let mut events = Vec::new();
		let mut changes = Vec::new();
		for event in delivery.events {
			let id = Self::event_id(&event);
			match LineEvent::read(event) {
				Ok(event) => events.extend(event),
				Err(err) => changes.push(Self::unread(id, err)),
			}
		}
		// 2. who and where, together
		self.learn_names(&events).await;
		// 3. what each says
		for event in events {
			if !self.keep_event(&event).await? {
				continue;
			}
			let answers_own = self.answers_own(&event).await?;
			let id = event.id.clone();
			match self.arrival(event, answers_own) {
				Ok(change) => changes.push(change),
				Err(err) => changes.push(Self::unread(id, err)),
			}
		}
		changes.xok()
	}

	fn event_id(event: &Json) -> SmolStr {
		event["webhookEventId"].as_str().unwrap_or("event").into()
	}

	fn unread(event: SmolStr, err: BevyError) -> Change {
		Change::unread(Line::POSTS, event, err.to_string())
	}

	/// Keep what an event says of its message for a later call, answering
	/// whether it is told of at all.
	///
	/// It is not for a message its author has taken back, which one told again
	/// late does not bring back: LINE recommends it be neither seen nor used
	/// again
	/// ([Processing on receipt of unsend event](https://developers.line.biz/en/docs/messaging-api/receiving-messages/#webhook-unsend-message)).
	async fn keep_event(&self, event: &LineEvent) -> Result<bool> {
		let (message, before) = match &event.told {
			LineTold::Unsent { unsend } => {
				let note = LineNote {
					is_unsent: true,
					..default()
				};
				self.notes.keep(&unsend.message_id, &note).await?;
				return true.xok();
			}
			LineTold::Said { message } | LineTold::Edited { message } => {
				let before = self.note(&message.id).await?.unwrap_or_default();
				(message, before)
			}
			LineTold::Else => return false.xok(),
		};
		if before.is_unsent {
			return false.xok();
		}
		let note = LineNote {
			quote_token: message.quote_token.clone().or(before.quote_token),
			// an edit has none, the message's own still marking it
			read_token: message
				.mark_as_read_token
				.clone()
				.or(before.read_token),
			..default()
		};
		self.notes.keep(&message.id, &note).await?;
		if self.free_replies
			&& let Some(token) = &event.reply_token
		{
			let held = LapsingText::new(token.clone(), Self::REPLIES);
			let mut heard = self.heard();
			heard.reply_tokens.retain(|_, held| held.is_good());
			heard.reply_tokens.insert(event.chat.id().clone(), held);
		}
		true.xok()
	}

	/// Whether an event quotes something the account sent.
	async fn answers_own(&self, event: &LineEvent) -> Result<bool> {
		let quoted = match &event.told {
			LineTold::Said { message } | LineTold::Edited { message } => {
				message.quoted_message_id.as_ref()
			}
			_ => None,
		};
		match quoted {
			Some(quoted) => {
				self.note(quoted).await?.is_some_and(|note| note.is_own)
			}
			None => false,
		}
		.xok()
	}

	fn arrival(&self, event: LineEvent, answers_own: bool) -> Result<Change> {
		// 1. where, and by whom
		let LineEvent {
			id,
			told,
			chat,
			user,
			is_standby,
			happened,
			..
		} = event;
		let named = |id: &str| self.name(id).filter(|name| !name.is_empty());
		let thread = VendorThread {
			id: chat.thread()?,
			name: named(chat.id()),
			kind: chat.kind(),
		};
		// somebody LINE does not name is whoever speaks for the chat
		let author = user.as_ref().unwrap_or(chat.id());
		let author = match &user {
			Some(user) => Self::actor(author, &named(user).unwrap_or_default()),
			None => Self::actor(author, ""),
		}?;
		// 2. what, and whether to the account
		let (change, event, is_mentioned) = match told {
			LineTold::Said { message } => {
				let is_mentioned = message.said.mentions_account();
				let change = message.id.clone();
				let post = Self::post(message, author, happened)?;
				(change, PostEvent::Posted(post), is_mentioned)
			}
			LineTold::Edited { message } => {
				let is_mentioned = message.said.mentions_account();
				let change = format!("{}@{id}", message.id).into();
				let post = Self::post(message, author, happened)?;
				(change, PostEvent::Edited(post), is_mentioned)
			}
			LineTold::Unsent { unsend } => {
				let change = format!("{}@gone", unsend.message_id).into();
				let event = PostEvent::Deleted {
					author: user.is_some().then(|| author.id().clone()),
					post: VendorPostId::parse(&unsend.message_id)?,
				};
				(change, event, false)
			}
			LineTold::Else => bevybail!("nothing was said"),
		};
		PostArrival {
			product: Line::ID.into(),
			account: self.account.clone(),
			thread,
			event,
			addressed: !is_standby
				&& (!chat.is_shared() || is_mentioned || answers_own),
		}
		.into_change(change)
		.xok()
	}

	fn post(
		message: LineMessage,
		author: ThreadActor,
		sent: Timestamp,
	) -> Result<VendorPost> {
		let LineMessage {
			id,
			quoted_message_id,
			said,
			..
		} = message;
		let files = said.file(&id).into_iter().collect();
		let text = match (said.words(), said) {
			(Some(words), _) => PostMarkup::plain(words).to_markdown(),
			(None, LineSaid::Text { text, mention }) => {
				LineWords::read(text, &mention)?
			}
			(None, _) => String::new(),
		};
		VendorPost {
			id: VendorPostId::parse(&id)?,
			author,
			text,
			files,
			sent,
			reply_to: quoted_message_id
				.map(|quoted| VendorPostId::parse(&quoted))
				.transpose()?,
			thread: None,
		}
		.xok()
	}
}
