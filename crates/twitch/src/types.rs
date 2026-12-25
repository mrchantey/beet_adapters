//! What Twitch answers, by its [reference](https://dev.twitch.tv/docs/api/reference),
//! and what is told of it here.
use beet::prelude::*;
use serde::Deserializer;

/// Somebody at Twitch, whose channel and chat room go by the same id.
#[derive(Debug, Clone, PartialEq, Eq, Reflect, Serialize, Deserialize)]
pub struct TwitchUser {
	pub id: SmolStr,
	/// What their address ends with, ie `beetmania`, which they may change.
	pub login: SmolStr,
	/// The name they are shown by.
	pub name: SmolStr,
}

/// A game, or anything else a stream is of.
#[derive(Debug, Clone, PartialEq, Eq, Reflect, Serialize, Deserialize)]
pub struct TwitchCategory {
	pub id: SmolStr,
	pub name: SmolStr,
}

impl TwitchCategory {
	/// `None` for the empty text of a channel with none.
	fn new(id: SmolStr, name: SmolStr) -> Option<Self> {
		(!id.is_empty()).then_some(Self { id, name })
	}
}

/// A stream that is on now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TwitchStream {
	pub id: SmolStr,
	pub channel: TwitchUser,
	pub title: String,
	pub category: Option<TwitchCategory>,
	pub tags: Vec<SmolStr>,
	pub viewers: u64,
	#[serde(with = "beet::prelude::timestamp_iso8601")]
	pub started: Timestamp,
	/// Two letters, or `other`.
	pub language: SmolStr,
}

// ---- as they are answered ----

/// Every answer but a schedule's, a list whatever it holds.
#[derive(Deserialize)]
pub(crate) struct WireList<T> {
	pub data: Vec<T>,
	#[serde(default)]
	pub pagination: WirePagination,
	/// How many there are on every page together, of a listing that says.
	pub total: Option<u64>,
}

/// "The object is empty if there are no more pages left".
#[derive(Default, Deserialize)]
pub(crate) struct WirePagination {
	pub cursor: Option<SmolStr>,
}

/// Reads a time that may be `null`, left out or empty text.
pub(crate) fn wire_time<'de, D: Deserializer<'de>>(
	deserializer: D,
) -> Result<Option<Timestamp>, D::Error> {
	match Option::<SmolStr>::deserialize(deserializer)? {
		Some(text) if !text.is_empty() => Timestamp::parse_rfc3339(&text)
			.map(Some)
			.ok_or_else(|| serde::de::Error::custom("it is no time")),
		_ => Ok(None),
	}
}

/// <https://dev.twitch.tv/docs/api/reference/users#get-users>
#[derive(Deserialize)]
pub(crate) struct WireUser {
	id: SmolStr,
	login: SmolStr,
	display_name: SmolStr,
	#[serde(default)]
	pub description: String,
}

impl WireUser {
	pub fn user(&self) -> TwitchUser {
		TwitchUser {
			id: self.id.clone(),
			login: self.login.clone(),
			name: self.display_name.clone(),
		}
	}
}

/// Somebody within another answer, ie a chatter or a follower.
#[derive(Deserialize)]
pub(crate) struct WirePerson {
	#[serde(alias = "broadcaster_id")]
	user_id: SmolStr,
	#[serde(alias = "broadcaster_login")]
	user_login: SmolStr,
	#[serde(alias = "broadcaster_name")]
	user_name: SmolStr,
	/// When they followed, or were followed.
	#[serde(default, deserialize_with = "wire_time")]
	pub followed_at: Option<Timestamp>,
}

impl From<WirePerson> for TwitchUser {
	fn from(person: WirePerson) -> Self {
		Self {
			id: person.user_id,
			login: person.user_login,
			name: person.user_name,
		}
	}
}

/// <https://dev.twitch.tv/docs/api/reference/streams#get-streams>
#[derive(Deserialize)]
pub(crate) struct WireStream {
	id: SmolStr,
	user_id: SmolStr,
	user_login: SmolStr,
	user_name: SmolStr,
	#[serde(default)]
	game_id: SmolStr,
	#[serde(default)]
	game_name: SmolStr,
	title: String,
	tags: Option<Vec<SmolStr>>,
	viewer_count: u64,
	#[serde(with = "beet::prelude::timestamp_iso8601")]
	started_at: Timestamp,
	#[serde(default)]
	language: SmolStr,
}

impl From<WireStream> for TwitchStream {
	fn from(stream: WireStream) -> Self {
		Self {
			id: stream.id,
			channel: TwitchUser {
				id: stream.user_id,
				login: stream.user_login,
				name: stream.user_name,
			},
			title: stream.title,
			category: TwitchCategory::new(stream.game_id, stream.game_name),
			tags: stream.tags.unwrap_or_default(),
			viewers: stream.viewer_count,
			started: stream.started_at,
			language: stream.language,
		}
	}
}

/// <https://dev.twitch.tv/docs/api/reference/channels#get-channel-information>
#[derive(Deserialize)]
pub(crate) struct WireChannel {
	#[serde(default)]
	game_id: SmolStr,
	#[serde(default)]
	game_name: SmolStr,
	pub title: String,
	#[serde(default)]
	pub tags: Vec<SmolStr>,
	#[serde(default)]
	pub broadcaster_language: SmolStr,
}

impl WireChannel {
	pub fn category(&self) -> Option<TwitchCategory> {
		TwitchCategory::new(self.game_id.clone(), self.game_name.clone())
	}
}

/// <https://dev.twitch.tv/docs/api/reference/search#search-channels>
#[derive(Deserialize)]
pub(crate) struct WireFound {
	pub id: SmolStr,
	pub broadcaster_login: SmolStr,
	pub display_name: SmolStr,
	#[serde(default)]
	game_id: SmolStr,
	#[serde(default)]
	game_name: SmolStr,
	pub title: String,
	/// Empty for one that is not live.
	#[serde(default, deserialize_with = "wire_time")]
	pub started_at: Option<Timestamp>,
	pub is_live: bool,
}

impl WireFound {
	pub fn category(&self) -> Option<TwitchCategory> {
		TwitchCategory::new(self.game_id.clone(), self.game_name.clone())
	}
}
