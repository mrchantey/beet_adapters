//! What Slack writes, by <https://docs.slack.dev/reference/objects>.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Slack's ids as the contract's.
pub(crate) struct SlackIds;

impl SlackIds {
	/// A channel, or the thread beneath one of its messages.
	pub fn thread(
		channel: &str,
		beneath: Option<&str>,
	) -> Result<VendorThreadId> {
		match beneath {
			Some(beneath) => VendorThreadId::from_parts(&[channel, beneath]),
			None => VendorThreadId::from_parts(&[channel]),
		}
	}
	/// The channel, and the message a thread is beneath.
	pub fn place(id: &VendorThreadId) -> Result<(SmolStr, Option<SmolStr>)> {
		let mut parts = id.parts().into_iter();
		match (parts.next(), parts.next(), parts.next()) {
			(Some(channel), beneath, None) => (channel, beneath).xok(),
			_ => bevybail!("`{id}` is no thread of Slack's, ie `C123ABC456`"),
		}
	}
	pub fn post(ts: &str) -> Result<VendorPostId> { VendorPostId::parse(ts) }
	pub fn actor(user: &str) -> Result<ActorId> {
		VendorActor::id(Slack::ID, user)
	}
	pub fn user(actor: &ActorId) -> Result<SmolStr> {
		VendorActor::vendor_id(Slack::ID, actor)
	}
}

/// When a message was said, which is also its id within its channel, ie
/// `1503435956.000247`, held in microseconds.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct SlackTime(i64);

impl SlackTime {
	/// `None` for what is no time.
	pub fn parse(ts: &str) -> Option<Self> {
		let (secs, micros) = ts.split_once('.').unwrap_or((ts, "0"));
		let micros = format!("{micros:0<6}");
		let secs = secs.parse::<i64>().ok()?;
		let micros = micros.get(..6)?.parse::<u32>().ok()?;
		Self(secs.checked_mul(1_000_000)? + micros as i64).xsome()
	}
	pub fn new(time: Timestamp) -> Self { Self(time.millis() * 1_000) }
	pub fn timestamp(self) -> Timestamp {
		Timestamp::from_millis(self.0.div_euclid(1_000))
	}
}

impl core::fmt::Display for SlackTime {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		let (secs, micros) =
			(self.0.div_euclid(1_000_000), self.0.rem_euclid(1_000_000));
		write!(f, "{secs}.{micros:06}")
	}
}

/// Where the next page begins, by
/// <https://docs.slack.dev/apis/web-api/pagination>. A page may be short, or
/// empty, with more behind it.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct SlackPaging {
	#[serde(default)]
	next_cursor: Option<String>,
}

impl SlackPaging {
	pub fn next(self) -> Option<PageCursor> {
		self.next_cursor
			.filter(|cursor| !cursor.is_empty())
			.map(PageCursor::new)
	}
}

/// <https://docs.slack.dev/reference/objects/conversation-object>
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct SlackChannel {
	pub id: SmolStr,
	#[serde(default)]
	pub name: Option<SmolStr>,
	#[serde(default)]
	pub is_im: bool,
	#[serde(default)]
	pub is_mpim: bool,
	/// The other person of a direct one.
	#[serde(default)]
	pub user: Option<SmolStr>,
}

impl SlackChannel {
	/// What an event says of one, by the `channel_type` of
	/// <https://docs.slack.dev/reference/events/message>, else by its id.
	pub fn told(id: &str, kind: Option<&str>) -> Self {
		Self {
			id: id.into(),
			name: None,
			is_im: kind.map_or(id.starts_with('D'), |kind| kind == "im"),
			is_mpim: kind == Some("mpim"),
			user: None,
		}
	}

	pub fn kind(&self) -> VendorThreadKind {
		match (self.is_im, self.is_mpim) {
			(true, _) => VendorThreadKind::Direct,
			(_, true) => VendorThreadKind::Group,
			_ => VendorThreadKind::Channel,
		}
	}
}

/// <https://docs.slack.dev/reference/events/message>, in a history or an event.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct SlackMessage {
	#[serde(default)]
	pub subtype: Option<SmolStr>,
	#[serde(default)]
	pub user: Option<SmolStr>,
	#[serde(default)]
	pub bot_id: Option<SmolStr>,
	/// The name a bot went by.
	#[serde(default)]
	pub username: Option<SmolStr>,
	#[serde(default)]
	pub text: Option<String>,
	pub ts: SmolStr,
	/// The message whose thread it is in, itself where it has one beneath it.
	#[serde(default)]
	pub thread_ts: Option<SmolStr>,
	/// Whose thread it answers in.
	#[serde(default)]
	pub parent_user_id: Option<SmolStr>,
	/// When its own thread was last written in.
	#[serde(default)]
	pub latest_reply: Option<SmolStr>,
	#[serde(default)]
	pub edited: Option<SlackEdited>,
	#[serde(default)]
	pub files: Option<Vec<SlackFile>>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct SlackEdited {
	pub ts: SmolStr,
}

impl SlackMessage {
	/// Slackbot, who is a person by every other sign.
	const SLACKBOT: &'static str = "USLACKBOT";

	pub fn time(&self) -> SlackTime {
		SlackTime::parse(&self.ts).unwrap_or_default()
	}

	/// The message whose thread it was said in, `None` for one said in the
	/// channel.
	pub fn beneath(&self) -> Option<&str> {
		self.thread_ts
			.as_deref()
			.filter(|parent| *parent != self.ts.as_str())
	}

	/// Whether it is something said, by whoever. Any other subtype is Slack's
	/// own notice, ie that somebody joined, and one with neither words nor
	/// files is blocks alone.
	pub fn is_said(&self) -> bool {
		let is_kind = matches!(
			self.subtype.as_deref(),
			None | Some(
				"bot_message"
					| "me_message" | "file_share"
					| "thread_broadcast"
			)
		);
		let has_author = self.user.is_some() || self.bot_id.is_some();
		let is_empty =
			self.words().trim().is_empty() && self.files().is_empty();
		is_kind && has_author && !is_empty
	}

	/// Whether an app posted it, or nobody.
	pub fn is_by_bot(&self) -> bool {
		self.bot_id.is_some()
			|| self
				.user
				.as_deref()
				.is_none_or(|user| user == Self::SLACKBOT)
	}

	/// What stands where one with a thread beneath it was deleted.
	pub fn is_tombstone(&self) -> bool {
		self.subtype.as_deref() == Some("tombstone")
	}

	pub fn words(&self) -> &str { self.text.as_deref().unwrap_or_default() }
	pub fn files(&self) -> &[SlackFile] {
		self.files.as_deref().unwrap_or_default()
	}
}

/// <https://docs.slack.dev/reference/objects/file-object>, all but its id left
/// out where it was shared from another workspace.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct SlackFile {
	pub id: SmolStr,
	#[serde(default)]
	pub name: Option<SmolStr>,
	#[serde(default)]
	pub mimetype: Option<SmolStr>,
	#[serde(default)]
	pub size: Option<u64>,
	/// Kept somewhere else, `url_private` being any address an app chose.
	#[serde(default)]
	pub is_external: bool,
	#[serde(default)]
	pub url_private: Option<String>,
	/// Where it was shared, by whether everybody can see it and by channel.
	#[serde(default)]
	pub shares: HashMap<SmolStr, HashMap<SmolStr, Vec<SlackShare>>>,
}

/// One message a file is in.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct SlackShare {
	pub ts: SmolStr,
}

impl SlackFile {
	/// The message sharing it in `channel`, where Slack has made it.
	pub fn shared_in(&self, channel: &str) -> Option<&SmolStr> {
		self.shares
			.values()
			.filter_map(|channels| channels.get(channel))
			.flatten()
			.map(|share| &share.ts)
			.max()
	}

	pub fn vendor_file(&self) -> VendorFile {
		VendorFile {
			reference: self.id.clone(),
			name: self.name.clone(),
			media_type: self
				.mimetype
				.as_deref()
				.filter(|mimetype| !mimetype.is_empty())
				.map(MediaType::from),
			size: self.size,
		}
	}
}

/// <https://docs.slack.dev/reference/objects/user-object>
#[derive(Debug, Deserialize)]
pub(crate) struct SlackUser {
	#[serde(default)]
	name: SmolStr,
	#[serde(default)]
	is_bot: bool,
	#[serde(default)]
	profile: SlackProfile,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct SlackProfile {
	display_name: Option<SmolStr>,
	real_name: Option<SmolStr>,
}

/// Somebody by the name they go by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SlackPerson {
	pub name: SmolStr,
	pub is_bot: bool,
}

impl From<SlackUser> for SlackPerson {
	fn from(user: SlackUser) -> Self {
		Self {
			name: [user.profile.display_name, user.profile.real_name]
				.into_iter()
				.flatten()
				.find(|name| !name.is_empty())
				.unwrap_or(user.name),
			is_bot: user.is_bot,
		}
	}
}

// ---- answers ----

#[derive(Deserialize)]
pub(crate) struct SlackChannels {
	pub channels: Vec<SlackChannel>,
	#[serde(default)]
	pub response_metadata: Option<SlackPaging>,
}

#[derive(Deserialize)]
pub(crate) struct SlackMessages {
	pub messages: Vec<SlackMessage>,
	#[serde(default)]
	pub response_metadata: Option<SlackPaging>,
}

#[derive(Deserialize)]
pub(crate) struct SlackMembers {
	pub members: Vec<SmolStr>,
	#[serde(default)]
	pub response_metadata: Option<SlackPaging>,
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn a_time_is_an_id() {
		let time = SlackTime::parse("1503435956.000247").unwrap();
		time.to_string().xpect_eq("1503435956.000247");
		time.timestamp().secs().xpect_eq(1_503_435_956);
		(time < SlackTime::parse("1503435956.000248").unwrap()).xpect_true();
		SlackTime::parse("1503435956.5")
			.unwrap()
			.to_string()
			.xpect_eq("1503435956.500000");
		for ts in ["", "now", "99999999999999999999.0", "1.x"] {
			SlackTime::parse(ts).xpect_none();
		}
	}

	#[beet::test]
	fn a_thread_is_a_message_of_a_channel() {
		let id = SlackIds::thread("C1", Some("1503435956.000247")).unwrap();
		id.as_str().xpect_eq("C1:1503435956.000247");
		SlackIds::place(&id)
			.unwrap()
			.xpect_eq(("C1".into(), Some("1503435956.000247".into())));
		SlackIds::place(&SlackIds::thread("C1", None).unwrap())
			.unwrap()
			.xpect_eq(("C1".into(), None));
		SlackIds::place(&VendorThreadId::parse("a:b:c").unwrap()).unwrap_err();
	}
}
