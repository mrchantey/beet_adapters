//! What an [update](https://core.telegram.org/bots/api#update) holds, as far as
//! it is read.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

/// Something said, or said again in other words, in a chat or a channel.
#[derive(Deserialize)]
pub(crate) struct TelegramUpdate {
	message: Option<TelegramMessage>,
	edited_message: Option<TelegramMessage>,
	channel_post: Option<TelegramMessage>,
	edited_channel_post: Option<TelegramMessage>,
}

impl TelegramUpdate {
	/// The message, and what became of it. `None` for an update of any other
	/// kind.
	pub fn told(
		self,
	) -> Option<(TelegramMessage, fn(VendorPost) -> PostEvent)> {
		if let Some(posted) = self.message.or(self.channel_post) {
			return Some((posted, PostEvent::Posted));
		}
		self.edited_message
			.or(self.edited_channel_post)
			.map(|edited| (edited, PostEvent::Edited as _))
	}
}

/// <https://core.telegram.org/bots/api#user>
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct TelegramUser {
	pub id: i64,
	#[serde(default)]
	pub is_bot: bool,
	#[serde(default)]
	pub first_name: SmolStr,
	pub last_name: Option<SmolStr>,
}

impl TelegramUser {
	pub fn name(&self) -> String {
		match &self.last_name {
			Some(last) => format!("{} {last}", self.first_name),
			None => self.first_name.to_string(),
		}
	}
}

/// <https://core.telegram.org/bots/api#chat>
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct TelegramChat {
	pub id: i64,
	#[serde(default, rename = "type")]
	pub kind: SmolStr,
	/// Of a group or a channel.
	pub title: Option<SmolStr>,
	/// Of a person.
	pub first_name: Option<SmolStr>,
	pub last_name: Option<SmolStr>,
}

impl TelegramChat {
	pub fn is_private(&self) -> bool { self.kind == "private" }

	pub fn kind(&self) -> VendorThreadKind {
		match self.kind.as_str() {
			"private" => VendorThreadKind::Direct,
			"group" | "supergroup" => VendorThreadKind::Group,
			"channel" => VendorThreadKind::Channel,
			kind => VendorThreadKind::Unknown(kind.into()),
		}
	}

	pub fn name(&self) -> Option<SmolStr> {
		let person = || {
			[&self.first_name, &self.last_name]
				.into_iter()
				.flatten()
				.map(SmolStr::as_str)
				.collect::<Vec<_>>()
				.join(" ")
				.xmap(SmolStr::from)
		};
		self.title
			.clone()
			.unwrap_or_else(person)
			.xsome()
			.filter(|name| !name.is_empty())
	}
}

/// <https://core.telegram.org/bots/api#message>
#[derive(Deserialize)]
pub(crate) struct TelegramMessage {
	pub message_id: i64,
	pub date: i64,
	pub edit_date: Option<i64>,
	pub chat: TelegramChat,
	pub from: Option<TelegramUser>,
	/// Whom it was said for, ie a channel, or a group by one of its
	/// administrators who goes unnamed.
	pub sender_chat: Option<TelegramChat>,
	pub author_signature: Option<SmolStr>,
	/// The bot whose words a person sent as their own.
	pub via_bot: Option<TelegramUser>,
	message_thread_id: Option<i64>,
	#[serde(default)]
	is_topic_message: bool,
	/// The same for each message of one album.
	pub media_group_id: Option<SmolStr>,
	pub reply_to_message: Option<Box<TelegramMessage>>,
	forum_topic_created: Option<TelegramTopic>,

	text: Option<String>,
	#[serde(default)]
	entities: Vec<TelegramEntity>,
	caption: Option<String>,
	#[serde(default)]
	caption_entities: Vec<TelegramEntity>,
	/// The blocks of one with headings, lists or tables.
	rich_message: Option<Json>,

	/// One picture at several sizes.
	#[serde(default)]
	photo: Vec<TelegramFile>,
	/// Also there for an animation.
	document: Option<TelegramFile>,
	audio: Option<TelegramFile>,
	video: Option<TelegramFile>,
	video_note: Option<TelegramFile>,
	voice: Option<TelegramFile>,

	venue: Option<TelegramVenue>,
	/// Also there for a venue.
	location: Option<TelegramLocation>,
	contact: Option<TelegramContact>,
	poll: Option<TelegramPoll>,
}

#[derive(Deserialize)]
struct TelegramTopic {
	name: SmolStr,
}

/// A file of any kind, each [naming](https://core.telegram.org/bots/api#document)
/// what it knows.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct TelegramFile {
	pub file_id: SmolStr,
	file_name: Option<SmolStr>,
	/// A recording's own.
	title: Option<SmolStr>,
	mime_type: Option<SmolStr>,
	file_size: Option<u64>,
	/// Where it is, once it is asked after.
	pub file_path: Option<String>,
}

impl TelegramFile {
	/// The largest file a bot may read
	/// ([getFile](https://core.telegram.org/bots/api#getfile)).
	const LARGEST: u64 = 20 * 1024 * 1024;

	fn vendor_file(&self) -> VendorFile {
		VendorFile {
			reference: self.file_id.clone(),
			name: self.file_name.clone().or_else(|| self.title.clone()),
			media_type: self.mime_type.as_deref().map(MediaType::from),
			size: self.file_size,
		}
	}
}

/// <https://core.telegram.org/bots/api#messageentity>, `offset` and `length`
/// being in utf-16 units.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct TelegramEntity {
	#[serde(rename = "type")]
	pub kind: SmolStr,
	pub offset: usize,
	pub length: usize,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub url: Option<String>,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub language: Option<SmolStr>,
	/// Somebody with no name to mention them by.
	#[serde(default, skip_serializing)]
	pub user: Option<TelegramMentioned>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(crate) struct TelegramMentioned {
	pub id: i64,
}

#[derive(Deserialize)]
struct TelegramLocation {
	latitude: f64,
	longitude: f64,
}

#[derive(Deserialize)]
struct TelegramVenue {
	location: TelegramLocation,
	title: String,
	address: String,
}

#[derive(Deserialize)]
struct TelegramContact {
	phone_number: String,
	first_name: String,
	last_name: Option<String>,
}

#[derive(Deserialize)]
struct TelegramPoll {
	question: String,
	options: Vec<TelegramOption>,
}

#[derive(Deserialize)]
struct TelegramOption {
	text: String,
}

impl TelegramMessage {
	/// The topic it is in, where its chat has them. A chain of replies in a
	/// group without any is numbered too, and is no place of its own.
	pub fn topic(&self) -> Option<i64> {
		self.message_thread_id.filter(|_| self.is_topic_message)
	}

	/// The topic's name, which the message that opened it says.
	pub fn topic_name(&self) -> Option<SmolStr> {
		self.reply_to_message
			.as_ref()
			.and_then(|opening| opening.forum_topic_created.as_ref())
			.map(|topic| topic.name.clone())
	}

	/// The message this answers. In a topic one that answers none holds the
	/// notice that opened it.
	pub fn answered(&self) -> Option<&TelegramMessage> {
		self.reply_to_message
			.as_deref()
			.filter(|held| held.forum_topic_created.is_none())
	}

	/// Whether its words are beside a file, which are edited otherwise than
	/// words alone.
	pub fn is_captioned(&self) -> bool { !self.files().is_empty() }

	pub fn files(&self) -> Vec<VendorFile> {
		let picture = self
			.photo
			.iter()
			.filter(|size| {
				size.file_size
					.is_none_or(|bytes| bytes <= TelegramFile::LARGEST)
			})
			.max_by_key(|size| size.file_size);
		[
			picture,
			self.document.as_ref(),
			self.audio.as_ref(),
			self.video.as_ref(),
			self.video_note.as_ref(),
			self.voice.as_ref(),
		]
		.into_iter()
		.flatten()
		.map(TelegramFile::vendor_file)
		.collect()
	}

	/// Its words and what is marked in them.
	pub fn marked(&self) -> Option<(&str, &[TelegramEntity])> {
		if let Some(text) = &self.text {
			return Some((text, &self.entities));
		}
		self.caption
			.as_deref()
			.map(|caption| (caption, self.caption_entities.as_slice()))
	}

	/// What it says otherwise than in words, `None` for a sticker, a notice or
	/// anything else nobody said.
	pub fn told(&self) -> Option<String> {
		let point = |place: &TelegramLocation| {
			format!("{}, {}", place.latitude, place.longitude)
		};
		if let Some(venue) = &self.venue {
			return Some(format!(
				"Location: {}, {} ({})",
				venue.title,
				venue.address,
				point(&venue.location)
			));
		}
		if let Some(location) = &self.location {
			return Some(format!("Location: {}", point(location)));
		}
		if let Some(contact) = &self.contact {
			let last = contact
				.last_name
				.as_ref()
				.map(|last| format!(" {last}"))
				.unwrap_or_default();
			return Some(format!(
				"Contact: {}{last}, {}",
				contact.first_name, contact.phone_number
			));
		}
		if let Some(poll) = &self.poll {
			let options = poll
				.options
				.iter()
				.map(|option| option.text.as_str())
				.collect::<Vec<_>>()
				.join(", ");
			return Some(format!("Poll: {} ({options})", poll.question));
		}
		self.rich_message
			.as_ref()
			.map(RichWords::of)
			.filter(|words| !words.is_empty())
	}

	/// Whether somebody said something: not a service message, a sticker, nor
	/// one numbered zero, ephemeral or not yet sent, which no verb can answer
	/// or edit.
	pub fn is_said(&self) -> bool {
		self.message_id != 0
			&& (self.marked().is_some()
				|| self.told().is_some()
				|| self.is_captioned())
	}
}

/// The words of a [rich message](https://core.telegram.org/bots/api#richmessage),
/// a line for each of its blocks.
struct RichWords;

impl RichWords {
	/// What may hold words or more blocks, in the order they are read.
	const HOLDS: [&'static str; 9] = [
		"label",
		"summary",
		"text",
		"expression",
		"blocks",
		"items",
		"cells",
		"caption",
		"credit",
	];

	fn of(message: &Json) -> String {
		let mut lines = Vec::new();
		Self::blocks(&message["blocks"], &mut lines);
		lines.retain(|line| !line.trim().is_empty());
		lines.join("\n")
	}

	/// `held` as lines of its own.
	fn blocks(held: &Json, lines: &mut Vec<String>) {
		match held {
			Json::Array(blocks) => {
				for block in blocks {
					Self::blocks(block, lines);
				}
			}
			Json::Object(block) => {
				for name in Self::HOLDS {
					match block.get(name) {
						// the rows of a table, each of cells
						Some(Json::Array(rows)) if name == "cells" => {
							lines.extend(rows.iter().map(Self::row))
						}
						Some(blocks) if name == "blocks" || name == "items" => {
							Self::blocks(blocks, lines)
						}
						// a media block's caption is words and a credit, where
						// every mark of a text names its type
						Some(caption)
							if name == "caption"
								&& Self::is_caption(caption) =>
						{
							Self::blocks(caption, lines)
						}
						Some(words) => lines.push(Self::text(words)),
						None => {}
					}
				}
			}
			_ => {}
		}
	}

	fn is_caption(held: &Json) -> bool {
		held.is_object() && held.get("type").is_none()
	}

	fn row(cells: &Json) -> String {
		cells
			.as_array()
			.into_iter()
			.flatten()
			.map(|cell| Self::text(&cell["text"]))
			.collect::<Vec<_>>()
			.join(" | ")
	}

	/// A [text](https://core.telegram.org/bots/api#richtext), which is words, a
	/// list of texts, or a mark around one.
	fn text(text: &Json) -> String {
		match text {
			Json::String(words) => words.clone(),
			Json::Array(texts) => texts.iter().map(Self::text).collect(),
			Json::Object(mark) => mark
				.get("text")
				.or_else(|| mark.get("expression"))
				// a custom emoji is the emoji it stands for
				.or_else(|| mark.get("alternative_text"))
				.map(Self::text)
				.unwrap_or_default(),
			_ => String::new(),
		}
	}
}

/// Telegram's ids as a thread's, a post's and a person's.
pub(crate) struct TelegramIds;

impl TelegramIds {
	/// What a post whose words are beside a file ends with.
	const CAPTION: &'static str = "-caption";

	/// A chat, or a topic of one.
	pub fn thread(chat: i64, topic: Option<i64>) -> Result<VendorThreadId> {
		let chat = chat.to_string();
		match topic {
			Some(topic) => {
				VendorThreadId::from_parts(&[&chat, &topic.to_string()])
			}
			None => VendorThreadId::from_parts(&[&chat]),
		}
	}

	/// The chat and the topic `thread` names, as a method takes them. One that
	/// is no number is the name of a channel or a group anybody may find.
	pub fn place(thread: &VendorThreadId) -> Result<(Json, Option<i64>)> {
		let parts = thread.parts();
		let chat = |part: &SmolStr| match part.parse::<i64>() {
			Ok(id) => id.into(),
			Err(_) => format!("@{}", part.trim_start_matches('@')).into(),
		};
		match parts.as_slice() {
			[id] => (chat(id), None).xok(),
			[id, topic] => (chat(id), topic.parse::<i64>()?.xsome()).xok(),
			_ => bevybail!(
				"`{thread}` is no chat of Telegram's, ie `1111111` or \
				 `beetmania_news`"
			),
		}
	}

	pub fn post(message: &TelegramMessage) -> Result<VendorPostId> {
		let kind = match message.is_captioned() {
			true => Self::CAPTION,
			false => "",
		};
		VendorPostId::parse(&format!("{}{kind}", message.message_id))
	}

	/// The message `post` names, and whether its words are a caption.
	pub fn message(post: &VendorPostId) -> Result<(i64, bool)> {
		let id = post.as_str().strip_suffix(Self::CAPTION);
		id.unwrap_or(post.as_str())
			.parse::<i64>()
			.map(|number| (number, id.is_some()))
			.map_err(|_| bevyhow!("`{post}` is no message of Telegram's"))
	}

	pub fn actor(id: i64) -> Result<ActorId> {
		VendorActor::id(Telegram::ID, &id.to_string())
	}

	/// The person `actor` is, `None` for one of another product.
	pub fn user(actor: &ActorId) -> Option<i64> {
		VendorActor::vendor_id(Telegram::ID, actor)
			.ok()?
			.parse()
			.ok()
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::json;

	#[beet::test]
	fn a_place_is_a_number_or_a_name() {
		let place = |parts: &[&str]| {
			TelegramIds::place(&VendorThreadId::from_parts(parts).unwrap())
		};
		place(&["-1001234567890", "7"])
			.unwrap()
			.xpect_eq((json!(-1001234567890_i64), Some(7)));
		place(&["beetmania_news"])
			.unwrap()
			.xpect_eq((json!("@beetmania_news"), None));
		place(&["@beetmania_news"])
			.unwrap()
			.xpect_eq((json!("@beetmania_news"), None));
		place(&["1", "2", "3"]).xpect_err();
		TelegramIds::thread(-1001234567890, Some(7))
			.unwrap()
			.xmap(|thread| TelegramIds::place(&thread).unwrap())
			.xpect_eq((json!(-1001234567890_i64), Some(7)));
	}

	#[beet::test]
	fn a_post_says_whether_it_is_a_caption() {
		let message =
			|id| TelegramIds::message(&VendorPostId::parse(id).unwrap());
		message("1365").unwrap().xpect_eq((1365, false));
		message("1365-caption").unwrap().xpect_eq((1365, true));
		message("a-caption").xpect_err();
	}

	/// Every kind of block is lines of words.
	#[beet::test]
	fn a_rich_message_is_its_words() {
		RichWords::of(&json!({ "blocks": [
			{ "type": "heading", "size": 1, "text": "Beds" },
			{ "type": "paragraph", "text": [
				"Water ", { "type": "bold", "text": ["both", " beds"] }, ".",
			]},
			{ "type": "divider" },
			{ "type": "list", "items": [
				{ "label": "1.", "blocks": [
					{ "type": "paragraph", "text": "beets" },
				]},
			]},
			{ "type": "table", "cells": [
				[{ "text": "bed", "is_header": true }, { "text": "days" }],
				[{ "text": "north" }, { "text": "3" }],
			]},
		]}))
		.as_str()
		.xpect_eq("Beds\nWater both beds.\n1.\nbeets\nbed | days\nnorth | 3");
		// an emoji of its own, and a picture's caption with its credit
		RichWords::of(&json!({ "blocks": [
			{ "type": "paragraph", "text": ["beets ", {
				"type": "custom_emoji",
				"custom_emoji_id": "5368324170671202286",
				"alternative_text": "🌱",
			}]},
			{ "type": "photo", "photo": [], "caption": {
				"text": "north bed", "credit": "Test",
			}},
		]}))
		.as_str()
		.xpect_eq("beets 🌱\nnorth bed\nTest");
	}
}
