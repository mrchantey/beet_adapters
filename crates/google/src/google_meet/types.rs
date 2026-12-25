//! What the verbs answer, and the wire types they are read from, each the
//! fields read of a resource of the
//! [reference](https://developers.google.com/workspace/meet/api/reference/rest/v2).
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Who comes in without a person in the call letting them.
#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect,
)]
#[serde(rename_all = "snake_case")]
pub enum MeetAccess {
	/// Anybody with its link, code or number.
	Open,
	/// The host's organization, those invited, and whoever dials in.
	Trusted,
	/// Those invited.
	Restricted,
}

impl MeetAccess {
	pub(super) fn as_wire(self) -> &'static str {
		match self {
			Self::Open => "OPEN",
			Self::Trusted => "TRUSTED",
			Self::Restricted => "RESTRICTED",
		}
	}

	/// `None` for a word this does not know.
	fn from_wire(word: &str) -> Option<Self> {
		[Self::Open, Self::Trusted, Self::Restricted]
			.into_iter()
			.find(|access| access.as_wire() == word)
	}
}

/// A place calls are held in, one at a time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeetSpace {
	/// Its own for good, which its `code` is not.
	pub id: SmolStr,
	/// What a person types to join, ie `abc-mnop-xyz`. Google may give an
	/// unused one to another space, so keep the `id`.
	pub code: Option<SmolStr>,
	/// Where to join it.
	pub url: Option<Url>,
	/// Told to its owner alone, else `None`.
	pub access: Option<MeetAccess>,
	/// The call that is on, told to its owner and those in it, else `None`.
	pub conference: Option<SmolStr>,
	/// The numbers it is joined by from a phone, where it has any.
	pub phones: Vec<MeetPhone>,
}

/// A number to join a [`MeetSpace`] by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeetPhone {
	/// Ie `+61255501234`.
	pub number: SmolStr,
	/// What to key in once through.
	pub pin: Option<SmolStr>,
	/// The country it is of, ie `AU`.
	pub region: Option<SmolStr>,
	/// What it speaks, ie `en-AU`.
	pub language: Option<SmolStr>,
}

/// One call held in a [`MeetSpace`]. Google forgets it thirty days after.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeetConference {
	pub id: SmolStr,
	/// The id of the space it was in.
	pub space: Option<SmolStr>,
	pub since: Timestamp,
	/// `None` while it is on.
	pub until: Option<Timestamp>,
	/// When Google forgets it.
	pub expiry: Option<Timestamp>,
}

/// How a [`MeetParticipant`] came in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MeetParticipantKind {
	/// With a Google account.
	SignedIn,
	/// With none, under a name of their choosing.
	Anonymous,
	/// By phone.
	Phone,
	/// In a way this does not know.
	Unknown,
}

/// Somebody who was in a call, however often they left and came back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeetParticipant {
	pub id: SmolStr,
	pub kind: MeetParticipantKind,
	/// As the call showed it, a phone's being its number partly hidden.
	pub name: Option<SmolStr>,
	/// Google's id for them, where they signed in.
	pub user: Option<SmolStr>,
	/// When they first came in.
	pub since: Option<Timestamp>,
	/// When they last left, `None` while they are in it.
	pub until: Option<Timestamp>,
}

/// One stay of a [`MeetParticipant`] on one device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeetSession {
	pub id: SmolStr,
	pub since: Option<Timestamp>,
	/// `None` while they are in it.
	pub until: Option<Timestamp>,
}

/// How far along a [`MeetFile`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MeetFileState {
	/// Being made as the call goes on.
	Started,
	/// Over, and its file not ready.
	Ended,
	/// Its file is in the organizer's Drive.
	Ready,
	/// A state this does not know.
	Unknown,
}

/// A recording, a transcript or the notes of a call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeetFile {
	pub id: SmolStr,
	pub state: MeetFileState,
	pub since: Option<Timestamp>,
	pub until: Option<Timestamp>,
	/// Its id in Google Drive, a transcript and notes being a document. Google
	/// still lists a recording or transcript whose file was since removed
	/// ([Artifacts](https://developers.google.com/workspace/meet/api/guides/artifacts)).
	pub file: Option<SmolStr>,
	/// Where a person opens it.
	pub url: Option<Url>,
}

/// Something said in a call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeetSpeech {
	pub id: SmolStr,
	/// The id of the [`MeetParticipant`] who said it.
	pub participant: Option<SmolStr>,
	pub text: String,
	/// What it was said in, ie `en-AU`.
	pub language: Option<SmolStr>,
	pub since: Option<Timestamp>,
	pub until: Option<Timestamp>,
}

/// What became of a request to end the call in a space.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeetEnded {
	/// The id of the space.
	pub space: SmolStr,
	/// The call that was ended, `None` where none was on.
	pub conference: Option<SmolStr>,
}

/// Things are named by their whole path, ie
/// `conferenceRecords/1/participants/2`, and told by its last segment, the
/// rest being what the caller asked beneath.
#[derive(Clone, Deserialize)]
#[serde(from = "SmolStr")]
pub(super) struct WireName(pub SmolStr);

impl From<SmolStr> for WireName {
	fn from(name: SmolStr) -> Self {
		match name.rsplit_once('/') {
			Some((_, id)) => Self(id.into()),
			None => Self(name),
		}
	}
}

/// One page of any list, each naming its items by what they are.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WirePage<T> {
	#[serde(
		default = "Vec::new",
		alias = "conferenceRecords",
		alias = "participants",
		alias = "participantSessions",
		alias = "recordings",
		alias = "transcripts",
		alias = "transcriptEntries",
		alias = "smartNotes"
	)]
	pub items: Vec<T>,
	next_page_token: Option<SmolStr>,
}

impl<T> WirePage<T> {
	/// The page after this one, an empty token being none.
	pub fn next(&self) -> Option<PageCursor> {
		self.next_page_token
			.clone()
			.filter(|token| !token.is_empty())
			.map(PageCursor::new)
	}
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WireSpace {
	name: WireName,
	meeting_uri: Option<SmolStr>,
	meeting_code: Option<SmolStr>,
	config: Option<WireConfig>,
	active_conference: Option<WireActive>,
	#[serde(default)]
	phone_access: Vec<WirePhone>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireConfig {
	access_type: Option<SmolStr>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireActive {
	conference_record: Option<WireName>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WirePhone {
	phone_number: SmolStr,
	pin: Option<SmolStr>,
	region_code: Option<SmolStr>,
	language_code: Option<SmolStr>,
}

impl From<WireSpace> for MeetSpace {
	fn from(space: WireSpace) -> Self {
		Self {
			id: space.name.0,
			code: space.meeting_code,
			url: space.meeting_uri.and_then(|url| Url::parse(url).ok()),
			access: space
				.config
				.and_then(|config| config.access_type)
				.and_then(|access| MeetAccess::from_wire(&access)),
			conference: space
				.active_conference
				.and_then(|active| active.conference_record)
				.map(|name| name.0),
			phones: space
				.phone_access
				.into_iter()
				.map(|phone| MeetPhone {
					number: phone.phone_number,
					pin: phone.pin,
					region: phone.region_code,
					language: phone.language_code,
				})
				.collect(),
		}
	}
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WireConference {
	name: WireName,
	#[serde(with = "timestamp_iso8601")]
	start_time: Timestamp,
	#[serde(default, with = "timestamp_iso8601::option")]
	end_time: Option<Timestamp>,
	#[serde(default, with = "timestamp_iso8601::option")]
	expire_time: Option<Timestamp>,
	space: Option<WireName>,
}

impl From<WireConference> for MeetConference {
	fn from(conference: WireConference) -> Self {
		Self {
			id: conference.name.0,
			space: conference.space.map(|name| name.0),
			since: conference.start_time,
			until: conference.end_time,
			expiry: conference.expire_time,
		}
	}
}

/// Exactly one of the three users is set, or one this does not know.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WireParticipant {
	name: WireName,
	signedin_user: Option<WireUser>,
	anonymous_user: Option<WireUser>,
	phone_user: Option<WireUser>,
	#[serde(default, with = "timestamp_iso8601::option")]
	earliest_start_time: Option<Timestamp>,
	#[serde(default, with = "timestamp_iso8601::option")]
	latest_end_time: Option<Timestamp>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireUser {
	/// Only of one signed in.
	user: Option<WireName>,
	display_name: Option<SmolStr>,
}

impl From<WireParticipant> for MeetParticipant {
	fn from(participant: WireParticipant) -> Self {
		let (kind, user) = [
			(MeetParticipantKind::SignedIn, participant.signedin_user),
			(MeetParticipantKind::Anonymous, participant.anonymous_user),
			(MeetParticipantKind::Phone, participant.phone_user),
		]
		.into_iter()
		.find(|(_, user)| user.is_some())
		.unwrap_or((MeetParticipantKind::Unknown, None));
		let (user, name) = match user {
			Some(user) => (user.user.map(|name| name.0), user.display_name),
			None => (None, None),
		};
		Self {
			id: participant.name.0,
			kind,
			name,
			user,
			since: participant.earliest_start_time,
			until: participant.latest_end_time,
		}
	}
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WireSession {
	name: WireName,
	#[serde(default, with = "timestamp_iso8601::option")]
	start_time: Option<Timestamp>,
	#[serde(default, with = "timestamp_iso8601::option")]
	end_time: Option<Timestamp>,
}

impl From<WireSession> for MeetSession {
	fn from(session: WireSession) -> Self {
		Self {
			id: session.name.0,
			since: session.start_time,
			until: session.end_time,
		}
	}
}

/// A recording is in a `driveDestination`, the others in a `docsDestination`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WireFile {
	name: WireName,
	state: Option<SmolStr>,
	#[serde(default, with = "timestamp_iso8601::option")]
	start_time: Option<Timestamp>,
	#[serde(default, with = "timestamp_iso8601::option")]
	end_time: Option<Timestamp>,
	#[serde(alias = "driveDestination", alias = "docsDestination")]
	destination: Option<WireDestination>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireDestination {
	#[serde(alias = "document")]
	file: Option<SmolStr>,
	export_uri: Option<SmolStr>,
}

impl From<WireFile> for MeetFile {
	fn from(file: WireFile) -> Self {
		let (id, url) = match file.destination {
			Some(place) => (place.file, place.export_uri),
			None => (None, None),
		};
		Self {
			id: file.name.0,
			state: match file.state.as_deref() {
				Some("STARTED") => MeetFileState::Started,
				Some("ENDED") => MeetFileState::Ended,
				Some("FILE_GENERATED") => MeetFileState::Ready,
				_ => MeetFileState::Unknown,
			},
			since: file.start_time,
			until: file.end_time,
			file: id,
			url: url.and_then(|url| Url::parse(url).ok()),
		}
	}
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WireSpeech {
	name: WireName,
	participant: Option<WireName>,
	#[serde(default)]
	text: String,
	language_code: Option<SmolStr>,
	#[serde(default, with = "timestamp_iso8601::option")]
	start_time: Option<Timestamp>,
	#[serde(default, with = "timestamp_iso8601::option")]
	end_time: Option<Timestamp>,
}

impl From<WireSpeech> for MeetSpeech {
	fn from(speech: WireSpeech) -> Self {
		Self {
			id: speech.name.0,
			participant: speech.participant.map(|name| name.0),
			text: speech.text,
			language: speech.language_code,
			since: speech.start_time,
			until: speech.end_time,
		}
	}
}
