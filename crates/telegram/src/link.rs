//! [`TelegramLink`], what the parts of a [`Telegram`] tag share.
use crate::markup::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use std::sync::Arc;
use std::sync::OnceLock;

/// One bot's client, shared by the handle, the feed and the hook of its tag.
#[derive(Clone)]
pub(crate) struct TelegramLink {
	client: TelegramClient,
	account: SmolStr,
	me: Arc<OnceLock<TelegramIdentity>>,
}

/// One message of an update as it lands.
struct Heard {
	arrival: PostArrival,
	id: String,
	album: Option<SmolStr>,
}

impl TelegramLink {
	pub fn new(client: TelegramClient, account: impl Into<SmolStr>) -> Self {
		Self {
			client,
			account: account.into(),
			me: default(),
		}
	}

	pub fn client(&self) -> &TelegramClient { &self.client }
	pub fn describe(&self) -> String { format!("telegram `{}`", self.account) }

	/// The bot, asked for once a run.
	pub async fn me(&self) -> Result<TelegramIdentity> {
		if let Some(me) = self.me.get() {
			return me.clone().xok();
		}
		let me = self.client.identity().await?;
		self.me.get_or_init(|| me).clone().xok()
	}

	/// An update's place in the queue.
	pub fn number(update: &Json) -> Option<i64> { update["update_id"].as_i64() }

	/// What `updates` say as they land, an album in one, and one that will not
	/// read beside the others.
	pub async fn changes(&self, updates: Vec<Json>) -> Result<Vec<Change>> {
		let me = self.me().await?;
		let mut heard = Vec::<Heard>::new();
		let mut unread = Vec::new();
		for update in updates {
			let number = Self::number(&update).ok_or_else(|| {
				bevyhow!("an update of Telegram's has no number")
			})?;
			let next = TelegramUpdate::deserialize(update)
				.map_err(BevyError::from)
				.and_then(|update| self.hear(update, &me));
			match next {
				Ok(Some(next)) => match heard.last_mut() {
					Some(last) if last.is_beside(&next) => last.join(next),
					_ => heard.push(next),
				},
				Ok(None) => {}
				Err(err) => unread.push(Change::unread(
					"posts",
					format!("update-{number}"),
					err.to_string(),
				)),
			}
		}
		heard
			.into_iter()
			.map(|heard| heard.arrival.into_change(heard.id.into()))
			.chain(unread)
			.collect::<Vec<_>>()
			.xok()
	}

	/// What `update` tells of, `None` where nobody else said anything.
	fn hear(
		&self,
		update: TelegramUpdate,
		me: &TelegramIdentity,
	) -> Result<Option<Heard>> {
		let Some((message, event)) = update.told() else {
			return None.xok();
		};
		// 1. a bot is never answered, nor its words sent by a person
		let is_by_bot = message.sender_chat.is_none()
			&& message.from.as_ref().is_some_and(|from| from.is_bot);
		let is_own =
			message.via_bot.as_ref().is_some_and(|via| via.id == me.id);
		if is_by_bot || is_own || !message.is_said() {
			return None.xok();
		}
		// 2. where it was said, and whether that is to the bot
		let chat = &message.chat;
		let parent = TelegramIds::thread(chat.id, None)?;
		let thread = match message.topic() {
			Some(topic) => VendorThread {
				id: TelegramIds::thread(chat.id, Some(topic))?,
				name: message.topic_name(),
				kind: VendorThreadKind::Subthread {
					parent,
					beneath: None,
				},
			},
			None => VendorThread {
				id: parent,
				name: chat.name(),
				kind: chat.kind(),
			},
		};
		let is_answer = message
			.answered()
			.and_then(|held| held.from.as_ref())
			.is_some_and(|from| from.id == me.id);
		let addressed = chat.is_private()
			|| is_answer
			|| message.marked().is_some_and(|(text, entities)| {
				TelegramMarkup::is_addressed(text, entities, me)
			});
		// 3. an edit is of the message, and is its own by when it was made
		let mut id = format!("{}:{}", chat.id, message.message_id);
		let event = event(Self::post(&message, me)?);
		if let (PostEvent::Edited(_), Some(edited)) =
			(&event, message.edit_date)
		{
			id.push_str(&format!("@{edited}"));
		}
		Heard {
			arrival: PostArrival {
				product: Telegram::ID.into(),
				account: self.account.clone(),
				thread,
				event,
				addressed,
			},
			id,
			album: message.media_group_id,
		}
		.xsome()
		.xok()
	}

	fn post(
		message: &TelegramMessage,
		me: &TelegramIdentity,
	) -> Result<VendorPost> {
		// by a person, or for a chat by somebody who may sign it
		let author = match (&message.sender_chat, &message.from) {
			(Some(chat), _) => ThreadActor::new_with_id(
				TelegramIds::actor(chat.id)?,
				message
					.author_signature
					.clone()
					.or_else(|| chat.name())
					.unwrap_or_default()
					.as_str(),
				ThreadActorKind::User,
			),
			(None, Some(user)) => ThreadActor::new_with_id(
				TelegramIds::actor(user.id)?,
				user.name(),
				match user.is_bot {
					true => ThreadActorKind::Agent,
					false => ThreadActorKind::User,
				},
			),
			(None, None) => bevybail!("Telegram named nobody as its author"),
		};
		VendorPost {
			id: TelegramIds::post(message)?,
			author,
			text: match message.marked() {
				Some((text, entities)) => {
					TelegramMarkup::read(text, entities, me)?
				}
				None => message.told().unwrap_or_default(),
			},
			files: message.files(),
			sent: Timestamp::from_secs(message.date),
			reply_to: message.answered().map(TelegramIds::post).transpose()?,
			thread: None,
		}
		.xok()
	}
}

impl Heard {
	/// Whether `next` is of the same album, each picture of which is a message.
	fn is_beside(&self, next: &Self) -> bool {
		self.album.is_some()
			&& self.album == next.album
			&& self.arrival.thread.id == next.arrival.thread.id
			&& matches!(self.arrival.event, PostEvent::Posted(_))
			&& matches!(next.arrival.event, PostEvent::Posted(_))
	}

	/// Take in `next`, whose words are the album's where this has none.
	fn join(&mut self, next: Self) {
		self.arrival.addressed |= next.arrival.addressed;
		if let (PostEvent::Posted(post), PostEvent::Posted(next)) =
			(&mut self.arrival.event, next.arrival.event)
		{
			post.files.extend(next.files);
			if post.text.is_empty() {
				post.text = next.text;
			}
		}
	}
}
