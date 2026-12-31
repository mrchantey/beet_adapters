//! [`TwitchThreads`], chat rooms as [`VendorThreads`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// The chat rooms of the user's own channel and of those its tag names, each a
/// thread whose id is its channel's.
#[derive(Clone)]
pub struct TwitchThreads {
	pub(crate) client: TwitchClient,
	/// Beside the user's own.
	chats: Vec<TwitchLogin>,
}

/// <https://dev.twitch.tv/docs/api/reference/chat#send-chat-message>
#[derive(Deserialize)]
struct WireSent {
	message_id: SmolStr,
	is_sent: bool,
	drop_reason: Option<WireDropReason>,
}

#[derive(Default, Deserialize)]
struct WireDropReason {
	code: SmolStr,
	#[serde(default)]
	message: String,
}

impl WireDropReason {
	/// What a drop means, by its code.
	fn kind(&self) -> ApiFailureKind {
		match self.code.as_str() {
			"channel_suspended" => ApiFailureKind::NotFound,
			// a moderator may yet let it through
			"automod_held" => ApiFailureKind::OutcomeUnknown,
			"slow_mode" => ApiFailureKind::Throttled,
			"user_banned"
			| "user_warned"
			| "user_timed_out"
			| "emote_only_mode"
			| "followers_only_mode"
			| "subs_only_mode"
			| "verified_account"
			| "banned_email_alias"
			| "banned_phone_alias"
			| "verified_phone_number" => ApiFailureKind::Forbidden,
			_ => ApiFailureKind::Invalid,
		}
	}
}

/// <https://dev.twitch.tv/docs/eventsub/reference/chat>, as
/// `channel.chat.message` tells it.
#[derive(Deserialize)]
struct WireSaid {
	broadcaster_user_id: SmolStr,
	broadcaster_user_name: SmolStr,
	chatter_user_id: SmolStr,
	chatter_user_name: SmolStr,
	message_id: SmolStr,
	message: WireMessage,
	reply: Option<WireReply>,
	/// Its id in the room it was said in, where rooms share a chat.
	source_message_id: Option<SmolStr>,
}

#[derive(Deserialize)]
struct WireReply {
	parent_message_id: SmolStr,
	parent_user_id: SmolStr,
}

#[derive(Deserialize)]
struct WireMessage {
	text: String,
	#[serde(default)]
	fragments: Vec<WireFragment>,
}

#[derive(Deserialize)]
struct WireFragment {
	text: String,
	mention: Option<WireMention>,
	gif: Option<WireGif>,
}

#[derive(Deserialize)]
struct WireMention {
	user_id: SmolStr,
}

#[derive(Deserialize)]
struct WireGif {
	url: Option<Url>,
}

/// As `channel.chat.message_delete` tells it.
#[derive(Deserialize)]
struct WireRemoved {
	broadcaster_user_id: SmolStr,
	broadcaster_user_name: SmolStr,
	/// Who had said it.
	target_user_id: SmolStr,
	message_id: SmolStr,
}

impl WireMessage {
	/// What `/me` puts around what is said.
	const ACTION: (&'static str, &'static str) = ("\u{1}ACTION ", "\u{1}");

	/// The message in Markdown: a mention names somebody, a picture is its
	/// address, and what was said by `/me` is in italics.
	fn markdown(&self) -> Result<String> {
		let mut markup = PostMarkup::default();
		if self.fragments.is_empty() {
			markup.text = self.text.clone();
		}
		for fragment in &self.fragments {
			let start = markup.text.len();
			markup.text.push_str(&fragment.text);
			let mark = match (&fragment.mention, &fragment.gif) {
				(Some(mention), _) => {
					PostMark::Mention(TwitchThreads::actor(&mention.user_id)?)
				}
				(None, Some(WireGif { url: Some(url) })) => {
					PostMark::Link(url.clone())
				}
				_ => continue,
			};
			markup.spans.push(PostMarkupSpan {
				range: start..markup.text.len(),
				mark,
			});
		}
		// what is around an action goes, and every span moves with it
		let (open, close) = Self::ACTION;
		if let Some(action) = markup.text.strip_prefix(open) {
			let action = action.strip_suffix(close).unwrap_or(action);
			markup.text = action.to_string();
			for span in &mut markup.spans {
				span.range = span.range.start.saturating_sub(open.len())
					..span.range.end.saturating_sub(open.len());
			}
			markup.spans.insert(0, PostMarkupSpan {
				range: 0..markup.text.len(),
				mark: PostMark::Italic,
			});
		}
		markup.to_markdown().xok()
	}
}

impl TwitchThreads {
	/// By [Send Chat Message](https://dev.twitch.tv/docs/api/reference/chat#send-chat-message)
	/// and [Send Chat Announcement](https://dev.twitch.tv/docs/api/reference/chat#send-chat-announcement).
	pub(crate) const LIMIT: TextLimit = TextLimit {
		chars: 500,
		..TextLimit::UNLIMITED
	};
	/// "1 message per second" in a channel and 20 in any 30 seconds
	/// ([Rate limits](https://dev.twitch.tv/docs/chat)), past which a user who
	/// neither owns nor moderates the room goes unheard for an hour. Twice as many a minute may be 30 seconds' at
	/// once, so it is held to the one.
	pub(crate) const PACE: Pace = Pace {
		at_once: 1,
		per_second: 1,
		per_minute: 20,
	};
	const LOOK: &'static str = "look in the chat";

	pub(crate) fn new(client: TwitchClient, chats: &[SmolStr]) -> Result<Self> {
		Self {
			client,
			chats: chats
				.iter()
				.map(|chat| TwitchLogin::parse(chat))
				.collect::<Result<_>>()?,
		}
		.xok()
	}

	pub(crate) fn actor(user: &str) -> Result<ActorId> {
		VendorActor::id(Twitch::ID, user)
	}

	fn person(id: &str, name: &str) -> Result<ThreadActor> {
		ThreadActor::new_with_id(Self::actor(id)?, name, ThreadActorKind::User)
			.xok()
	}

	fn thread(id: &str, name: &str) -> Result<VendorThread> {
		VendorThread {
			id: VendorThreadId::from_parts(&[id])?,
			name: Some(name.into()),
			kind: VendorThreadKind::Channel,
		}
		.xok()
	}

	/// The channel whose room a thread is.
	fn room(thread: &VendorThreadId) -> Result<SmolStr> {
		match thread.parts().as_slice() {
			[room] => room.clone().xok(),
			_ => bevybail!("`{thread}` is no chat room of Twitch's, ie `1337`"),
		}
	}

	/// A page of the rooms, the user's own first, a hundred of them being asked
	/// after at once. One nobody has is warned of and left out.
	pub(crate) async fn rooms(
		&self,
		page: Option<PageCursor>,
	) -> Result<Paged<TwitchUser>> {
		let start = match &page {
			Some(page) => page.as_str().parse::<usize>()?,
			None => 0,
		};
		// 1. whose rooms, each once
		let mut logins = vec![self.client.me().await?.login];
		for chat in &self.chats {
			if !logins.iter().any(|login| login == chat.as_str()) {
				logins.push(chat.as_str().into());
			}
		}
		let asked = logins.iter().skip(start).take(100).cloned();
		let asked = asked.collect::<Vec<_>>();
		// 2. in the order they were named
		let found = self.client.users(&asked).await?;
		let mut items = Vec::with_capacity(found.len());
		for login in &asked {
			match found
				.iter()
				.map(WireUser::user)
				.find(|user| user.login == *login)
			{
				Some(user) => items.push(user),
				None => warn!("nobody at Twitch is called `{login}`"),
			}
		}
		let next = start + asked.len();
		Paged {
			items,
			next: (next < logins.len())
				.then(|| PageCursor::new(next.to_string())),
		}
		.xok()
	}

	/// `posts` as one message: a chat shows no markup and no second line.
	///
	/// # Errors
	/// Errors where there is nothing to say, or too much.
	fn message(posts: Vec<IntoPost>) -> Result<String> {
		let mut words = Vec::new();
		for post in posts {
			let text = match post {
				IntoPost::Text(text) => PostMarkup::parse(&text).to_plain(),
				IntoPost::Url { url, .. } => url.to_string(),
				_ => bevybail!("a chat room takes words and addresses alone"),
			};
			words.extend(text.split_whitespace().map(str::to_string));
		}
		let message = words.join(" ");
		if message.is_empty() {
			bevybail!("there is nothing to say");
		}
		match Self::LIMIT.exceeded_by(&message) {
			Some(found) => Err(VendorThreadError::TooLong {
				limit: Self::LIMIT,
				found,
			}
			.into()),
			None => message.xok(),
		}
	}

	async fn say(
		&self,
		room: &str,
		message: &str,
		reply_to: Option<VendorPostId>,
	) -> Result<VendorPostId> {
		const ACTION: &str = "send message";
		// 1. the message
		let mut body = json!({
			"broadcaster_id": room,
			"sender_id": self.client.me().await?.id,
			"message": message,
		});
		if let Some(reply_to) = reply_to {
			body["reply_parent_message_id"] = reply_to.as_str().into();
		}
		let request = Request::post("chat/messages").with_json_body(&body)?;
		let sent = self
			.client
			.chat
			.send(ACTION, request, Resend::Once { look: Self::LOOK })
			.await?
			.json::<WireList<WireSent>>()?
			.data
			.into_iter()
			.next();
		// 2. whether it was said, which its status does not tell
		let Some(sent) = sent else {
			return Err(self.client.error(
				ACTION,
				ApiFailureKind::OutcomeUnknown,
				format!("the answer names no message: {}", Self::LOOK),
			));
		};
		if sent.is_sent {
			return VendorPostId::parse(&sent.message_id);
		}
		let reason = sent.drop_reason.unwrap_or_default();
		let mut failure = ApiFailure::new(reason.kind(), reason.message);
		failure.code = reason.code;
		Err(ApiError {
			product: Twitch::ID.into(),
			action: ACTION.into(),
			failure,
		}
		.into())
	}

	/// What a `channel.chat.message` said at `sent` tells of, `None` for the
	/// user's own words.
	pub(crate) async fn said(
		&self,
		event: serde_json::Value,
		sent: Timestamp,
	) -> Result<Option<Change>> {
		let said = serde_json::from_value::<WireSaid>(event)?;
		let me = self.client.me().await?.id;
		if said.chatter_user_id == me {
			return None.xok();
		}
		// in a room of many only what is said to the user is to them, their
		// own room among them
		let is_mentioned = said
			.message
			.fragments
			.iter()
			.filter_map(|fragment| fragment.mention.as_ref())
			.any(|mention| mention.user_id == me);
		let is_answered = said
			.reply
			.as_ref()
			.is_some_and(|reply| reply.parent_user_id == me);
		let post = VendorPost {
			id: VendorPostId::parse(&said.message_id)?,
			author: Self::person(
				&said.chatter_user_id,
				&said.chatter_user_name,
			)?,
			text: said.message.markdown()?,
			files: Vec::new(),
			sent,
			reply_to: said
				.reply
				.map(|reply| VendorPostId::parse(&reply.parent_message_id))
				.transpose()?,
			thread: None,
		};
		PostArrival {
			product: Twitch::ID.into(),
			account: self.client.account.name().into(),
			thread: Self::thread(
				&said.broadcaster_user_id,
				&said.broadcaster_user_name,
			)?,
			event: PostEvent::Posted(post),
			addressed: is_mentioned || is_answered,
		}
		// once, where two rooms watched share a chat
		.into_change(said.source_message_id.unwrap_or(said.message_id))
		.xsome()
		.xok()
	}

	/// What a `channel.chat.message_delete` tells of, `None` for the user's own
	/// words.
	pub(crate) async fn removed(
		&self,
		event: serde_json::Value,
	) -> Result<Option<Change>> {
		let removed = serde_json::from_value::<WireRemoved>(event)?;
		if removed.target_user_id == self.client.me().await?.id {
			return None.xok();
		}
		PostArrival {
			product: Twitch::ID.into(),
			account: self.client.account.name().into(),
			thread: Self::thread(
				&removed.broadcaster_user_id,
				&removed.broadcaster_user_name,
			)?,
			event: PostEvent::Deleted {
				author: Some(Self::actor(&removed.target_user_id)?),
				post: VendorPostId::parse(&removed.message_id)?,
			},
			addressed: false,
		}
		.into_change(format!("deleted@{}", removed.message_id).into())
		.xsome()
		.xok()
	}
}

impl ProductProvider for TwitchThreads {
	fn id(&self) -> &'static str { Twitch::ID }
	fn describe(&self) -> String { self.client.describe() }
}

impl VendorThreadProvider for TwitchThreads {
	fn lacks(&self, ability: VendorThreadAbility) -> Option<&'static str> {
		match ability {
			VendorThreadAbility::History
			| VendorThreadAbility::OlderHistory => Some(
				"no endpoint reads a chat back: it is told of as it is said",
			),
			VendorThreadAbility::Open => Some(
				"a whisper is sent and never read back, and only by a user \
				 with a verified phone number",
			),
			VendorThreadAbility::SendFiles => {
				Some("a chat message holds text alone")
			}
			VendorThreadAbility::Revise => Some(
				"no endpoint changes a message, and only a moderator deletes \
				 one, by `twitch/delete-message`",
			),
			VendorThreadAbility::MarkRead => {
				Some("a chat room shows nobody what was read")
			}
			VendorThreadAbility::ShowTyping => {
				Some("a chat room shows nobody typing")
			}
			VendorThreadAbility::Keyed => Some(
				"`POST /chat/messages` documents no parameter that has a \
				 message made once",
			),
			VendorThreadAbility::List
			| VendorThreadAbility::Actors
			| VendorThreadAbility::ReplyTo
			| VendorThreadAbility::TellsRevisions => None,
		}
	}

	fn text_limit(&self) -> TextLimit { Self::LIMIT }

	fn me(&self) -> Reply<ThreadActor> {
		let this = self.clone();
		Box::pin(async move {
			let me = this.client.me().await?;
			ThreadActor::new_with_id(
				Self::actor(&me.id)?,
				me.login.as_str(),
				ThreadActorKind::Agent,
			)
			.xok()
		})
	}

	fn send(
		&self,
		thread: VendorThreadId,
		posts: Vec<IntoPost>,
		reply_to: Option<VendorPostId>,
		_: CallToken,
	) -> Reply<Vec<VendorPostId>> {
		let this = self.clone();
		Box::pin(async move {
			let message = Self::message(posts)?;
			let room = Self::room(&thread)?;
			vec![this.say(&room, &message, reply_to).await?].xok()
		})
	}

	fn read_file(&self, _: VendorFile) -> Reply<MediaBytes> {
		Box::pin(async move { bevybail!("a chat room holds no files") })
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<VendorThread>> {
		let this = self.clone();
		Box::pin(async move {
			this.rooms(page)
				.await?
				.try_map(|room| Self::thread(&room.id, &room.name))
		})
	}

	/// Whoever is in the room now, told to its moderators alone
	/// ([Get Chatters](https://dev.twitch.tv/docs/api/reference/chat#get-chatters)).
	fn actors(
		&self,
		thread: VendorThreadId,
		page: Option<PageCursor>,
	) -> Reply<Paged<ThreadActor>> {
		let this = self.clone();
		Box::pin(async move {
			let me = this.client.me().await?.id;
			let request = Request::get("chat/chatters")
				.with_param("broadcaster_id", &Self::room(&thread)?)
				.with_param("moderator_id", &me);
			// "The maximum is 1,000 items per page"
			let request = TwitchClient::paged(request, "1000", page.as_ref());
			let found = match this
				.client
				.read::<WirePerson>("list chatters", request)
				.await
			{
				Ok(found) => found.paged(),
				// a cursor is "past the end of the list" where users left
				// since it was given
				Err(err)
					if page.is_some()
						&& TwitchClient::kind(&err)
							== Some(ApiFailureKind::Invalid) =>
				{
					Paged::whole(Vec::new())
				}
				Err(err) => return Err(err),
			};
			found.try_map(|person| {
				let person = TwitchUser::from(person);
				match person.id == me {
					true => ThreadActor::new_with_id(
						Self::actor(&person.id)?,
						person.name.as_str(),
						ThreadActorKind::Agent,
					)
					.xok(),
					false => Self::person(&person.id, &person.name),
				}
			})
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn markdown(message: serde_json::Value) -> String {
		serde_json::from_value::<WireMessage>(message)
			.unwrap()
			.markdown()
			.unwrap()
	}

	#[beet::test]
	fn reads_each_fragment() {
		markdown(json!({
			"text": "@Robin look at Kappa cat 2*3",
			"fragments": [
				{ "type": "mention", "text": "@Robin", "mention": {
					"user_id": "7734", "user_name": "Robin",
					"user_login": "robin",
				}},
				{ "type": "text", "text": " look at " },
				{ "type": "emote", "text": "Kappa", "emote": { "id": "25" }},
				{ "type": "text", "text": " " },
				{ "type": "gif", "text": "cat", "gif": {
					"id": "g1", "url": "https://example.com/cat.gif",
				}},
				{ "type": "text", "text": " 2*3" },
			],
		}))
		.as_str()
		.xpect_contains("7734")
		.xpect_contains("look at Kappa [cat](https://example.com/cat.gif)");
	}

	#[beet::test]
	fn reads_an_action() {
		markdown(json!({
			"text": "\u{1}ACTION waves\u{1}",
			"fragments": [
				{ "type": "text", "text": "\u{1}ACTION waves\u{1}" },
			],
		}))
		.as_str()
		.xpect_eq("_waves_");
	}

	#[beet::test]
	fn says_it_in_one_line() {
		TwitchThreads::message(vec![
			"**Hello**\n\nfrom [here](https://example.com/a)".into(),
			"and   there".into(),
		])
		.unwrap()
		.as_str()
		.xpect_eq("Hello from here (https://example.com/a) and there");
		TwitchThreads::message(vec!["  ".into()]).xpect_err();
		TwitchThreads::message(vec!["a".repeat(500).into()]).unwrap();
		TwitchThreads::message(vec!["a".repeat(501).into()])
			.unwrap_err()
			.is::<VendorThreadError>()
			.xpect_true();
	}

	/// Every [code](https://dev.twitch.tv/docs/api/reference/chat#send-chat-message)
	/// of a message that was dropped, and one added since.
	#[beet::test]
	fn reads_why_it_was_dropped() {
		for (code, kind) in [
			("msg_duplicate", ApiFailureKind::Invalid),
			("user_banned", ApiFailureKind::Forbidden),
			("user_warned", ApiFailureKind::Forbidden),
			("user_timed_out", ApiFailureKind::Forbidden),
			("emote_only_mode", ApiFailureKind::Forbidden),
			("slow_mode", ApiFailureKind::Throttled),
			("followers_only_mode", ApiFailureKind::Forbidden),
			("subs_only_mode", ApiFailureKind::Forbidden),
			("unique_mode", ApiFailureKind::Invalid),
			("verified_account", ApiFailureKind::Forbidden),
			("channel_settings", ApiFailureKind::Invalid),
			("automod_held", ApiFailureKind::OutcomeUnknown),
			("msg_rejected", ApiFailureKind::Invalid),
			("msg_bad_characters", ApiFailureKind::Invalid),
			("banned_email_alias", ApiFailureKind::Forbidden),
			("banned_phone_alias", ApiFailureKind::Forbidden),
			("verified_phone_number", ApiFailureKind::Forbidden),
			("channel_suspended", ApiFailureKind::NotFound),
			("added_since", ApiFailureKind::Invalid),
		] {
			WireDropReason {
				code: code.into(),
				message: String::new(),
			}
			.kind()
			.xpect_eq(kind);
		}
	}
}
