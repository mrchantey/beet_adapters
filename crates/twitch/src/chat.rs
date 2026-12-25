//! What a moderator does in a chat room.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// Say something in a chat room that stands out, as one who moderates it.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TwitchAnnounce(
	/// In 500 characters at the most.
	#[param]
	message: String,
	/// What the address of the channel ends with, ie `beetmania`, the account's
	/// own by default.
	#[param]
	channel: Option<SmolStr>,
	/// `blue`, `green`, `orange`, `purple` or `primary`, the channel's own
	/// color, by default.
	#[param]
	color: Option<SmolStr>,
	/// Names this act, so asking again says it once. Minted where left out.
	#[param]
	token: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let client = ProductMount::own_of::<TwitchClient>(&cx.caller).await?;
	client
		.announce(
			&client.receipts(&cx.caller),
			TwitchAnnouncement {
				channel: channel
					.as_deref()
					.map(TwitchLogin::parse)
					.transpose()?,
				message,
				color: color
					.as_deref()
					.map(TwitchAnnouncementColor::parse)
					.transpose()?
					.unwrap_or_default(),
			},
			token.map_or_else(CallToken::mint, CallToken::new),
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &())
}

/// Take what somebody said out of a chat room, as one who moderates it.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TwitchDeleteMessage(
	/// The id of a post told of by `watch`, of the last six hours.
	#[param]
	message: SmolStr,
	/// What the address of the channel ends with, ie `beetmania`, the account's
	/// own by default.
	#[param]
	channel: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let channel = channel.as_deref().map(TwitchLogin::parse).transpose()?;
	ProductMount::own_of::<TwitchClient>(&cx.caller)
		.await?
		.delete_message(channel.as_ref(), &message)
		.await?;
	MediaBytes::serialize(MediaType::Json, &())
}

/// What to announce.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TwitchAnnouncement {
	/// The user's own for `None`.
	pub channel: Option<TwitchLogin>,
	pub message: String,
	pub color: TwitchAnnouncementColor,
}

/// What an announcement is marked with.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TwitchAnnouncementColor {
	Blue,
	Green,
	Orange,
	Purple,
	/// The channel's own.
	#[default]
	Primary,
}

impl TwitchAnnouncementColor {
	/// # Errors
	/// Errors where `color` is none of the five.
	pub fn parse(color: &str) -> Result<Self> {
		match color {
			"blue" => Self::Blue,
			"green" => Self::Green,
			"orange" => Self::Orange,
			"purple" => Self::Purple,
			"primary" => Self::Primary,
			_ => bevybail!(
				"`{color}` is none of `blue`, `green`, `orange`, `purple`, \
				 `primary`"
			),
		}
		.xok()
	}
}

/// The lines shown to whoever is asked to consent.
impl TwitchClient {
	/// The channel whose chat room a call names.
	async fn described_room(cx: &ActionContext<Request>) -> Result<SmolStr> {
		match Verb::find_argument(&cx.input, "channel")? {
			Some(channel) => {
				SmolStr::from(TwitchLogin::parse(&channel)?.as_str()).xok()
			}
			None => ProductMount::own_of::<Self>(&cx.caller)
				.await?
				.me()
				.await?
				.login
				.xok(),
		}
	}

	pub(crate) async fn describe_announce(
		cx: ActionContext<Request>,
	) -> Result<String> {
		format!(
			"`{}`, announced in the chat of `{}`",
			Verb::argument(&cx.input, "message")?,
			Self::described_room(&cx).await?
		)
		.xok()
	}

	pub(crate) async fn describe_delete_message(
		cx: ActionContext<Request>,
	) -> Result<String> {
		format!(
			"the message `{}` in the chat of `{}`",
			Verb::argument(&cx.input, "message")?,
			Self::described_room(&cx).await?
		)
		.xok()
	}
}

impl TwitchClient {
	/// ([Send Chat Announcement](https://dev.twitch.tv/docs/api/reference/chat#send-chat-announcement))
	///
	/// # Errors
	/// Errors where the message is longer than Twitch keeps.
	pub fn announce(
		&self,
		receipts: &CallReceipts,
		announcement: TwitchAnnouncement,
		token: CallToken,
	) -> Reply {
		const LOOK: &str = "look in the chat";
		let client = self.clone();
		let arguments = announcement.clone();
		CallReceipts::once(
			Some(receipts),
			"twitch/announce",
			token,
			arguments,
			move |_| {
				Box::pin(async move {
					// one longer is cut short, and not refused
					let message = announcement.message.trim();
					let limit = TwitchThreads::LIMIT;
					if message.is_empty() {
						bevybail!("there is nothing to announce");
					}
					if let Some(found) = limit.exceeded_by(message) {
						return Err(VendorThreadError::TooLong {
							limit,
							found,
						}
						.into());
					}
					let channel = client
						.channel_id(announcement.channel.as_ref())
						.await?;
					let request = Request::post("chat/announcements")
						.with_param("broadcaster_id", &channel)
						.with_param("moderator_id", &client.me().await?.id)
						.with_json_body(&json!({
							"message": message,
							"color": announcement.color,
						}))?;
					client
						.request("announce", request, Resend::Once {
							look: LOOK,
						})
						.await
						.map(drop)
				})
			},
			|_| Vec::new(),
			|_| Box::pin(async { OK }),
		)
	}

	/// ([Delete Chat Messages](https://dev.twitch.tv/docs/api/reference/moderation#delete-chat-messages))
	///
	/// # Errors
	/// Errors where `message` is empty, which Twitch would take to be every
	/// message in the room.
	pub async fn delete_message(
		&self,
		channel: Option<&TwitchLogin>,
		message: &str,
	) -> Result {
		let message = message.trim();
		if message.is_empty() {
			bevybail!("name the message to delete");
		}
		let request = Request::delete("moderation/chat")
			.with_param("broadcaster_id", &self.channel_id(channel).await?)
			.with_param("moderator_id", &self.me().await?.id)
			.with_param("message_id", message);
		// one that is gone is refused as one that never was, so asked again
		// this would say it was not there
		self.request("delete message", request, Resend::Once {
			look: "look in the chat",
		})
		.await
		.map(drop)
	}
}
