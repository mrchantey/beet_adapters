//! What the parts of a [`Discord`] tag share.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use twilight_model::channel::ChannelType;
use twilight_model::channel::message::Message;
use twilight_model::channel::message::MessageType;
use twilight_model::id::marker::GuildMarker;
use twilight_model::id::marker::MessageMarker;

/// Discord's ids as the contract's.
pub(crate) struct DiscordIds;

impl DiscordIds {
	/// The first millisecond of 2015, which a snowflake counts from, as
	/// <https://docs.discord.com/developers/reference#snowflakes> has it.
	const EPOCH: i64 = 1_420_070_400_000;

	pub fn thread(id: Id<ChannelMarker>) -> Result<VendorThreadId> {
		VendorThreadId::parse(&id.to_string())
	}
	pub fn post(id: Id<MessageMarker>) -> Result<VendorPostId> {
		VendorPostId::parse(&id.to_string())
	}
	pub fn actor(id: Id<UserMarker>) -> Result<ActorId> {
		VendorActor::id(Discord::ID, &id.to_string())
	}
	pub fn channel(id: &VendorThreadId) -> Result<Id<ChannelMarker>> {
		Self::parse(id.as_str())
	}
	pub fn message(id: &VendorPostId) -> Result<Id<MessageMarker>> {
		Self::parse(id.as_str())
	}
	pub fn user(id: &ActorId) -> Result<Id<UserMarker>> {
		Self::parse(&VendorActor::vendor_id(Discord::ID, id)?)
	}

	/// The id anything made at `time` is at or past.
	pub fn at(time: Timestamp) -> u64 {
		((time.millis() - Self::EPOCH).max(0) as u64) << 22
	}

	pub fn parse<T>(id: &str) -> Result<Id<T>> {
		id.parse::<u64>()
			.ok()
			.and_then(Id::new_checked)
			.ok_or_else(|| bevyhow!("`{id}` is no id of Discord's"))
	}
}

/// What a message is to the account reading it.
pub(crate) enum DiscordSaid {
	/// The line of a command, its prefix taken off.
	Command(String),
	Post(PostArrival),
	/// By a bot, or nothing anybody said, ie a notice that somebody joined.
	Nothing,
}

/// One bot's client, and what this run has learned of it, shared by the
/// handle, the feed and the gateway of its tag.
#[derive(Clone)]
pub(crate) struct DiscordLink {
	http: DiscordHttpClient,
	account: SmolStr,
	known: Arc<Mutex<Known>>,
}

#[derive(Default)]
struct Known {
	me: Option<DiscordBot>,
	/// Every channel told of, by id. Discord lists no direct ones, so those
	/// opened or written in are remembered here alone.
	channels: HashMap<Id<ChannelMarker>, Channel>,
	/// The gateway session to take up again.
	session: Option<GatewaySession>,
}

/// What a dropped gateway connection is taken up again with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GatewaySession {
	pub session: Session,
	/// Where Discord wants it resumed.
	pub url: String,
}

impl DiscordLink {
	pub fn new(http: DiscordHttpClient, account: impl Into<SmolStr>) -> Self {
		Self {
			http,
			account: account.into(),
			known: default(),
		}
	}

	pub fn http(&self) -> &DiscordHttpClient { &self.http }
	pub fn account(&self) -> &SmolStr { &self.account }

	fn known(&self) -> MutexGuard<'_, Known> {
		self.known.lock().unwrap_or_else(PoisonError::into_inner)
	}

	// ---- the account ----

	/// The bot, asked for once a run.
	pub async fn me(&self) -> Result<DiscordBot> {
		if let Some(me) = self.known().me.clone() {
			return me.xok();
		}
		let me = self.http.send(GetCurrentUser).await?;
		let me = DiscordBot::new(&me);
		self.known().me = Some(me.clone());
		me.xok()
	}

	pub fn set_me(&self, me: DiscordBot) { self.known().me = Some(me); }

	pub fn session(&self) -> Option<GatewaySession> {
		self.known().session.clone()
	}
	pub fn set_session(&self, session: Option<GatewaySession>) {
		self.known().session = session;
	}
	/// The last event dealt with, after which a resumed session goes on.
	pub fn set_sequence(&self, sequence: u64) {
		if let Some(session) = &mut self.known().session {
			session.session.set_sequence(sequence);
		}
	}

	// ---- its channels ----

	/// Remember `channels`, `guild` theirs where they do not say.
	pub fn remember(
		&self,
		guild: Option<Id<GuildMarker>>,
		channels: impl IntoIterator<Item = Channel>,
	) {
		let mut known = self.known();
		for mut channel in channels {
			channel.guild_id = channel.guild_id.or(guild);
			known.channels.insert(channel.id, channel);
		}
	}

	pub fn forget(&self, channel: Id<ChannelMarker>) {
		self.known().channels.remove(&channel);
	}

	/// The direct channels this run has seen.
	pub fn directs(&self) -> Vec<Channel> {
		let mut directs = self
			.known()
			.channels
			.values()
			.filter(|channel| {
				matches!(
					channel.kind,
					ChannelType::Private | ChannelType::Group
				)
			})
			.cloned()
			.collect::<Vec<_>>();
		directs.sort_by_key(|channel| channel.id);
		directs
	}

	/// A channel, asked for where nothing has told of it.
	pub async fn channel(&self, id: Id<ChannelMarker>) -> Result<Channel> {
		if let Some(channel) = self.known().channels.get(&id) {
			return channel.clone().xok();
		}
		let channel = self.http.send(GetChannel::new(id)).await?;
		self.remember(None, [channel.clone()]);
		channel.xok()
	}

	/// Whether people write in channels of this kind. A category holds
	/// others, and a forum its threads alone.
	pub fn is_written_in(kind: ChannelType) -> bool {
		!matches!(
			kind,
			ChannelType::GuildCategory
				| ChannelType::GuildDirectory
				| ChannelType::GuildForum
				| ChannelType::GuildMedia
		)
	}

	pub fn thread(channel: &Channel) -> Result<VendorThread> {
		let people = || {
			let names = channel
				.recipients
				.iter()
				.flatten()
				.map(|user| Self::user_name(user))
				.collect::<Vec<_>>();
			(!names.is_empty()).then(|| names.join(", "))
		};
		VendorThread {
			id: DiscordIds::thread(channel.id)?,
			name: channel.name.clone().or_else(people).map(SmolStr::from),
			kind: match (channel.kind, channel.parent_id) {
				(ChannelType::Private, _) => VendorThreadKind::Direct,
				(ChannelType::Group, _) => VendorThreadKind::Group,
				(
					ChannelType::PublicThread
					| ChannelType::PrivateThread
					| ChannelType::AnnouncementThread,
					Some(parent),
				) => VendorThreadKind::Subthread {
					parent: DiscordIds::thread(parent)?,
					// a thread and the message it was started from share an id
					beneath: (channel.kind != ChannelType::PrivateThread)
						.then(|| VendorPostId::parse(&channel.id.to_string()))
						.transpose()?,
				},
				_ => VendorThreadKind::Channel,
			},
		}
		.xok()
	}

	/// [`Self::thread`], knowing its parent: a thread of a forum or media
	/// channel holds its first message itself, hanging from no post there, as
	/// <https://docs.discord.com/developers/topics/threads#creating-threads-in-forum-and-media-channels>
	/// has it.
	pub fn thread_of(&self, channel: &Channel) -> Result<VendorThread> {
		let mut thread = Self::thread(channel)?;
		let is_in_forum = channel.parent_id.is_some_and(|parent| {
			self.known().channels.get(&parent).is_some_and(|parent| {
				matches!(
					parent.kind,
					ChannelType::GuildForum | ChannelType::GuildMedia
				)
			})
		});
		if is_in_forum
			&& let VendorThreadKind::Subthread { beneath, .. } =
				&mut thread.kind
		{
			*beneath = None;
		}
		thread.xok()
	}

	// ---- what is said ----

	/// Whether `message` is something said, by whoever. Any other kind is
	/// Discord's own notice, ie that somebody joined or pinned a message, and
	/// one with neither words nor files is a sticker or an embed.
	pub fn is_said(message: &Message) -> bool {
		let is_kind = matches!(
			message.kind,
			MessageType::Regular
				| MessageType::Reply
				| MessageType::ChatInputCommand
				| MessageType::ContextMenuCommand
		);
		let is_empty =
			message.content.trim().is_empty() && message.attachments.is_empty();
		is_kind && !is_empty
	}

	/// What `message` is to the account, `prefix` opening a command and
	/// `event` being what happened to it.
	pub async fn said(
		&self,
		message: &Message,
		prefix: Option<&str>,
		event: fn(VendorPost) -> PostEvent,
	) -> Result<DiscordSaid> {
		// 1. another bot is never answered, nor is itself
		if message.author.bot
			|| message.webhook_id.is_some()
			|| !Self::is_said(message)
		{
			return DiscordSaid::Nothing.xok();
		}
		if let Some(prefix) = prefix.filter(|prefix| !prefix.is_empty())
			&& let Some(line) = message.content.strip_prefix(prefix)
		{
			return DiscordSaid::Command(line.trim().to_string()).xok();
		}
		// 2. where it was said, and whether that is to the account
		let me = self.me().await?;
		let channel = match message.guild_id {
			Some(_) => self.channel(message.channel_id).await?,
			None => self.direct(message)?,
		};
		let thread = self.thread_of(&channel)?;
		let is_mentioned = message
			.mentions
			.iter()
			.any(|mention| mention.id == me.user_id());
		let is_reply = message
			.referenced_message
			.as_ref()
			.is_some_and(|replied| replied.author.id == me.user_id());
		let addressed = thread.kind == VendorThreadKind::Direct
			|| is_mentioned
			|| is_reply
			|| me.owns_channel(&channel);
		PostArrival {
			product: Discord::ID.into(),
			account: self.account.clone(),
			thread,
			event: event(self.post(message, &me)?),
			addressed,
		}
		.xmap(DiscordSaid::Post)
		.xok()
	}

	/// `message` as the change it lands as, `None` for one that is not said to
	/// be, or a command. An edit is another change than what it edits.
	pub async fn change(
		&self,
		message: &Message,
		prefix: Option<&str>,
		event: fn(VendorPost) -> PostEvent,
	) -> Result<Option<Change>> {
		let DiscordSaid::Post(arrival) =
			self.said(message, prefix, event).await?
		else {
			return None.xok();
		};
		let id = match (&arrival.event, message.edited_timestamp) {
			(PostEvent::Edited(_), Some(edited)) => {
				format!("{}@{}", message.id, edited.as_micros())
			}
			_ => message.id.to_string(),
		};
		arrival.into_change(id.into()).xsome().xok()
	}

	/// The direct channel `message` was written in, which Discord tells of in
	/// no event of its own, `message` now being the last it holds.
	fn direct(&self, message: &Message) -> Result<Channel> {
		let mut known = self.known();
		let last = message.id.cast();
		if let Some(channel) = known.channels.get_mut(&message.channel_id) {
			channel.last_message_id = channel.last_message_id.max(Some(last));
			return channel.clone().xok();
		}
		let channel = serde_json::from_value::<Channel>(serde_json::json!({
			"id": message.channel_id,
			"type": ChannelType::Private,
			"recipients": [message.author],
			"last_message_id": last,
		}))?;
		known.channels.insert(channel.id, channel.clone());
		channel.xok()
	}

	/// `message` as it was said, the mention of `me` left out.
	pub fn post(
		&self,
		message: &Message,
		me: &DiscordBot,
	) -> Result<VendorPost> {
		let nick = message
			.member
			.as_ref()
			.and_then(|member| member.nick.as_deref());
		let text = DiscordMarkup::read(&message.content, &DiscordNames {
			me: me.user_id(),
			user: &|id| {
				message
					.mentions
					.iter()
					.find(|mention| mention.id == id)
					.map(|mention| {
						mention
							.member
							.as_ref()
							.and_then(|member| member.nick.clone())
							.unwrap_or_else(|| mention.name.clone())
					})
			},
			channel: &|id| {
				self.known()
					.channels
					.get(&id)
					.and_then(|channel| channel.name.clone())
			},
		})?;
		// a forwarded message refers to one too, and answers nobody
		let replied = message
			.reference
			.as_ref()
			.filter(|_| message.kind == MessageType::Reply)
			.and_then(|reference| reference.message_id);
		VendorPost {
			id: DiscordIds::post(message.id)?,
			author: Self::actor(&message.author, nick)?,
			text,
			files: message
				.attachments
				.iter()
				.map(|file| VendorFile {
					reference: format!(
						"{}/{}/{}",
						message.channel_id, message.id, file.id
					)
					.into(),
					name: Some(file.filename.as_str().into()),
					media_type: file
						.content_type
						.as_deref()
						.map(MediaType::from),
					size: Some(file.size),
				})
				.collect(),
			sent: Timestamp::from_millis(message.timestamp.as_micros() / 1_000),
			reply_to: replied.map(DiscordIds::post).transpose()?,
			thread: message
				.thread
				.as_ref()
				.map(|thread| DiscordIds::thread(thread.id))
				.transpose()?,
		}
		.xok()
	}

	/// A person, by the name they go by where it is known.
	pub fn actor(user: &User, nick: Option<&str>) -> Result<ThreadActor> {
		ThreadActor::new_with_id(
			DiscordIds::actor(user.id)?,
			nick.unwrap_or_else(|| Self::user_name(user)),
			match user.bot {
				true => ThreadActorKind::Agent,
				false => ThreadActorKind::User,
			},
		)
		.xok()
	}

	fn user_name(user: &User) -> &str {
		user.global_name.as_deref().unwrap_or(&user.name)
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use crate::mock::DiscordMock;

	/// The link of a bot in `#general` and a channel named after it.
	fn link() -> DiscordLink {
		let api = ApiClient::new(
			Discord::ID,
			DiscordHttpClient::base().unwrap(),
			Arc::new(NoAuth),
			DiscordReader,
		);
		let link = DiscordLink::new(DiscordHttpClient::new(api), "bot");
		link.set_me(DiscordBot::new(
			&serde_json::from_value(DiscordMock::user(DiscordMock::BOT))
				.unwrap(),
		));
		let channel = |id: u64, name: &str| {
			serde_json::from_value(
				serde_json::json!({ "id": id.to_string(), "type": 0, "name": name }),
			)
			.unwrap()
		};
		link.remember(Some(Id::new(DiscordMock::GUILD)), [
			channel(DiscordMock::GENERAL, "general"),
			channel(8, "beetbot"),
		]);
		link
	}

	fn message(channel: u64, content: &str) -> Message {
		let mut message = serde_json::from_value::<Message>(
			DiscordMock::message(1_001, channel, DiscordMock::BILLY, content),
		)
		.unwrap();
		message.guild_id = Some(Id::new(DiscordMock::GUILD));
		message
	}

	async fn said(message: &Message) -> DiscordSaid {
		link()
			.said(message, Some("!"), PostEvent::Posted)
			.await
			.unwrap()
	}

	/// The words said and whether they were to the bot.
	async fn posted(message: &Message) -> (String, bool) {
		match said(message).await {
			DiscordSaid::Post(PostArrival {
				event: PostEvent::Posted(post),
				addressed,
				..
			}) => (post.text, addressed),
			_ => panic!("it was no post"),
		}
	}

	#[beet::test]
	async fn a_prefixed_message_is_a_command() {
		let message = message(DiscordMock::GENERAL, "!roll --sides=20");
		match said(&message).await {
			DiscordSaid::Command(line) => line.xpect_eq("roll --sides=20"),
			_ => panic!("it was no command"),
		};
	}

	/// It lands as said to nobody, which no thread answers.
	#[beet::test]
	async fn guild_chatter_is_not_addressed() {
		posted(&message(DiscordMock::GENERAL, "hello all"))
			.await
			.xpect_eq(("hello all".into(), false));
	}

	#[beet::test]
	async fn a_mention_is_a_conversation() {
		posted(&message(DiscordMock::GENERAL, "<@42> hi there"))
			.await
			.xpect_eq(("hi there".into(), true));
	}

	#[beet::test]
	async fn a_reply_to_it_is_a_conversation() {
		let mut reply = message(DiscordMock::GENERAL, "and then?");
		let mut replied = message(DiscordMock::GENERAL, "so it is");
		replied.author.id = Id::new(DiscordMock::BOT);
		reply.referenced_message = Some(Box::new(replied));
		posted(&reply).await.xpect_eq(("and then?".into(), true));
	}

	#[beet::test]
	async fn a_direct_message_is_a_conversation() {
		let mut message = message(9, "hi");
		message.guild_id = None;
		posted(&message).await.xpect_eq(("hi".into(), true));
	}

	#[beet::test]
	async fn the_bots_own_channel_is_a_conversation() {
		posted(&message(8, "hi"))
			.await
			.xpect_eq(("hi".into(), true));
	}

	#[beet::test]
	async fn a_bot_is_never_answered() {
		let mut message = message(DiscordMock::GENERAL, "!roll");
		message.author.bot = true;
		matches!(said(&message).await, DiscordSaid::Nothing).xpect_true();
	}

	#[beet::test]
	async fn a_forum_thread_hangs_from_no_post() {
		let link = link();
		let channel = |value: serde_json::Value| {
			serde_json::from_value::<Channel>(value).unwrap()
		};
		let thread = channel(
			serde_json::json!({ "id": "10", "type": 11, "parent_id": "9" }),
		);
		link.remember(None, [channel(
			serde_json::json!({ "id": "9", "type": 15 }),
		)]);
		matches!(
			link.thread_of(&thread).unwrap().kind,
			VendorThreadKind::Subthread { beneath: None, .. }
		)
		.xpect_true();
	}

	/// An edit is another change than the post it edits.
	#[beet::test]
	async fn an_edit_is_a_change_of_its_own() {
		let link = link();
		let mut message = message(DiscordMock::GENERAL, "<@42> hi");
		let posted = link.change(&message, None, PostEvent::Posted).await;
		posted.unwrap().unwrap().id.as_str().xpect_eq("1001");
		message.edited_timestamp = Some(message.timestamp);
		let edited = link.change(&message, None, PostEvent::Edited).await;
		edited
			.unwrap()
			.unwrap()
			.id
			.starts_with("1001@")
			.xpect_true();
	}
}
