//! What LINE posts and answers, holding only what is used of each.
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

/// One [webhook](https://developers.line.biz/en/reference/messaging-api/#request-body),
/// its events read each alone so that one that will not leaves the others.
#[derive(Deserialize)]
pub(crate) struct LineDelivery {
	/// None at all where LINE only asks whether it is answered.
	pub events: Vec<Json>,
}

/// Something said, changed or taken back.
pub(crate) struct LineEvent {
	/// The same for one told again.
	pub id: SmolStr,
	pub told: LineTold,
	pub chat: LineChat,
	/// Who did, unknown for somebody LINE names no bot, who uses it on no
	/// phone.
	pub user: Option<SmolStr>,
	/// Whether another module is answering the chat, so nothing is to be sent.
	pub is_standby: bool,
	pub happened: Timestamp,
	pub reply_token: Option<SmolStr>,
}

/// What an event tells, by
/// [Webhook event objects](https://developers.line.biz/en/reference/messaging-api/#webhook-event-objects).
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub(crate) enum LineTold {
	#[serde(rename = "message")]
	Said { message: LineMessage },
	#[serde(rename = "messageEdited")]
	Edited { message: LineMessage },
	#[serde(rename = "unsend")]
	Unsent { unsend: LineUnsend },
	/// Somebody came or went, a button, and whatever LINE adds.
	#[serde(other)]
	Else,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LineUnsend {
	pub message_id: SmolStr,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LineMessage {
	pub id: SmolStr,
	/// What it is quoted by, none for a recording, a file and a location.
	pub quote_token: Option<SmolStr>,
	/// What it is marked read by, none for an edit.
	pub mark_as_read_token: Option<SmolStr>,
	/// The message it quotes.
	pub quoted_message_id: Option<SmolStr>,
	#[serde(flatten)]
	pub said: LineSaid,
}

/// By [Message event](https://developers.line.biz/en/reference/messaging-api/#message-event).
#[derive(Deserialize)]
#[serde(
	tag = "type",
	rename_all = "camelCase",
	rename_all_fields = "camelCase"
)]
pub(crate) enum LineSaid {
	Text {
		text: String,
		#[serde(default)]
		mention: LineMention,
	},
	Image {
		content_provider: LineContent,
	},
	Video {
		content_provider: LineContent,
	},
	Audio {
		content_provider: LineContent,
	},
	File {
		file_name: SmolStr,
		file_size: u64,
	},
	Location {
		title: Option<String>,
		address: Option<String>,
		latitude: f64,
		longitude: f64,
	},
	Sticker {
		/// What LINE says it shows.
		#[serde(default)]
		keywords: Vec<SmolStr>,
		/// What its sender wrote on it.
		text: Option<String>,
	},
	#[serde(other)]
	Unknown,
}

#[derive(Default, Deserialize)]
pub(crate) struct LineMention {
	pub mentionees: Vec<LineMentionee>,
}

/// One mention, where it is counted in utf-16 as a sent text is, which LINE does
/// not say of one received.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LineMentionee {
	pub index: usize,
	pub length: usize,
	/// None for everybody, and for somebody LINE does not name.
	pub user_id: Option<SmolStr>,
	/// Whether it is the account itself.
	#[serde(default)]
	pub is_self: bool,
}

/// Where a file is.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub(crate) enum LineContent {
	/// Read by the message's id.
	Line,
	/// At an address that is not LINE's.
	External {
		#[serde(rename = "originalContentUrl")]
		url: SmolStr,
	},
}

/// Where something is said, and what a push goes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LineChat {
	/// One person's chat with the account.
	User(SmolStr),
	Group(SmolStr),
	/// A multi-person chat, which nobody has begun since LINE 10.17.0.
	Room(SmolStr),
}

/// What an account answers of what it sent.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LineSentMessages {
	pub sent_messages: Vec<LineSentMessage>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LineSentMessage {
	id: LineMessageId,
	pub quote_token: Option<SmolStr>,
}

/// Documented as a number and shown as a string.
#[derive(Deserialize)]
#[serde(untagged)]
enum LineMessageId {
	Text(SmolStr),
	Number(u64),
}

impl LineSentMessage {
	pub fn id(&self) -> Result<VendorPostId> {
		match &self.id {
			LineMessageId::Text(id) => VendorPostId::parse(id),
			LineMessageId::Number(id) => VendorPostId::parse(&id.to_string()),
		}
	}
}

impl LineEvent {
	/// What `event` tells, `None` where nothing was said.
	///
	/// # Errors
	/// Errors where it does not read.
	pub fn read(event: Json) -> Result<Option<Self>> {
		#[derive(Deserialize)]
		#[serde(rename_all = "camelCase")]
		struct Told {
			webhook_event_id: SmolStr,
			#[serde(default)]
			mode: SmolStr,
			timestamp: i64,
			reply_token: Option<SmolStr>,
			source: Source,
		}
		#[derive(Deserialize)]
		#[serde(
			tag = "type",
			rename_all = "camelCase",
			rename_all_fields = "camelCase"
		)]
		enum Source {
			User {
				user_id: SmolStr,
			},
			Group {
				group_id: SmolStr,
				user_id: Option<SmolStr>,
			},
			Room {
				room_id: SmolStr,
				user_id: Option<SmolStr>,
			},
		}
		let told = LineTold::deserialize(&event)?;
		if let LineTold::Else = told {
			return None.xok();
		}
		let Told {
			webhook_event_id,
			mode,
			timestamp,
			reply_token,
			source,
		} = Told::deserialize(event)?;
		let (chat, user) = match source {
			Source::User { user_id } => {
				(LineChat::User(user_id.clone()), Some(user_id))
			}
			Source::Group { group_id, user_id } => {
				(LineChat::Group(group_id), user_id)
			}
			Source::Room { room_id, user_id } => {
				(LineChat::Room(room_id), user_id)
			}
		};
		Self {
			id: webhook_event_id,
			told,
			chat,
			user,
			is_standby: mode == "standby",
			happened: Timestamp::from_millis(timestamp),
			reply_token,
		}
		.xsome()
		.xok()
	}
}

impl LineSaid {
	/// A location and a sticker as words.
	///
	/// `None` for a text, whose mentions are read from it, and for a file.
	pub fn words(&self) -> Option<String> {
		match self {
			Self::Text { .. }
			| Self::Image { .. }
			| Self::Video { .. }
			| Self::Audio { .. }
			| Self::File { .. } => return None,
			Self::Location {
				title,
				address,
				latitude,
				longitude,
			} => {
				let place = [title, address]
					.into_iter()
					.flatten()
					.filter(|words| !words.is_empty())
					.map(String::as_str)
					.collect::<Vec<_>>()
					.join(", ");
				format!("Location: {place} ({latitude}, {longitude})")
					.replace("  ", " ")
			}
			Self::Sticker { keywords, text } => {
				let shown = match text.as_deref() {
					Some(text) if !text.is_empty() => text.to_string(),
					_ => keywords.join(", "),
				};
				match shown.is_empty() {
					true => "[sticker]".into(),
					false => format!("[sticker: {shown}]"),
				}
			}
			Self::Unknown => {
				"[a message of a kind this adapter does not read]".into()
			}
		}
		.xsome()
	}

	/// Whether the account itself is mentioned.
	pub fn mentions_account(&self) -> bool {
		matches!(self, Self::Text { mention, .. }
			if mention.mentionees.iter().any(|mention| mention.is_self))
	}

	/// The file of the message `id`, its reference that id where LINE keeps it
	/// and else its address.
	pub fn file(&self, id: &SmolStr) -> Option<VendorFile> {
		let (reference, name, size) = match self {
			Self::Image { content_provider }
			| Self::Video { content_provider }
			| Self::Audio { content_provider } => match content_provider {
				LineContent::Line => (id.clone(), None, None),
				LineContent::External { url } => (url.clone(), None, None),
			},
			Self::File {
				file_name,
				file_size,
			} => (id.clone(), Some(file_name.clone()), Some(*file_size)),
			_ => return None,
		};
		VendorFile {
			reference,
			media_type: name
				.as_deref()
				.map(MediaType::from_path)
				.filter(|media_type| *media_type != MediaType::Bytes),
			name,
			size,
		}
		.xsome()
	}
}

impl LineChat {
	/// The chat `thread` is.
	///
	/// A user's id is documented to begin with `U`, a group's with `C` and a
	/// room's with `R`
	/// ([user, group and room ids](https://developers.line.biz/en/faq/)).
	pub fn of(thread: &VendorThreadId) -> Result<Self> {
		let id = SmolStr::new(thread.as_str());
		let is_id = id.bytes().all(|byte| byte.is_ascii_alphanumeric());
		match id.chars().next() {
			Some('U') if is_id => Self::User(id),
			Some('C') if is_id => Self::Group(id),
			Some('R') if is_id => Self::Room(id),
			_ => bevybail!(
				"`{thread}` is no chat of LINE's, which goes by the id a \
				 webhook gives a person (`U..`), a group (`C..`) or a room \
				 (`R..`), and never by the LINE ID people search for"
			),
		}
		.xok()
	}

	pub fn id(&self) -> &SmolStr {
		let (Self::User(id) | Self::Group(id) | Self::Room(id)) = self;
		id
	}

	pub fn thread(&self) -> Result<VendorThreadId> {
		VendorThreadId::parse(self.id())
	}

	pub fn kind(&self) -> VendorThreadKind {
		match self {
			Self::User(_) => VendorThreadKind::Direct,
			Self::Group(_) | Self::Room(_) => VendorThreadKind::Group,
		}
	}

	/// Whether several people are in it.
	pub fn is_shared(&self) -> bool { !matches!(self, Self::User(_)) }

	/// Where the profile of `user` is, as somebody here
	/// ([Get profile](https://developers.line.biz/en/reference/messaging-api/#get-profile),
	/// [Get group chat member profile](https://developers.line.biz/en/reference/messaging-api/#get-group-member-profile)).
	pub fn profile(&self, user: &str) -> String {
		match self {
			Self::User(_) => format!("v2/bot/profile/{user}"),
			Self::Group(id) => format!("v2/bot/group/{id}/member/{user}"),
			Self::Room(id) => format!("v2/bot/room/{id}/member/{user}"),
		}
	}

	/// Where the ids of those in it are, `None` for one person's
	/// ([Get group chat member user IDs](https://developers.line.biz/en/reference/messaging-api/#get-group-member-user-ids)).
	pub fn members(&self) -> Option<String> {
		match self {
			Self::User(_) => None,
			Self::Group(id) => Some(format!("v2/bot/group/{id}/members/ids")),
			Self::Room(id) => Some(format!("v2/bot/room/{id}/members/ids")),
		}
	}
}
