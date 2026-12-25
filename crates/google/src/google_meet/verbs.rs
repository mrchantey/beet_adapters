//! What Google Meet does, no contract being about calls.
use super::client::*;
use super::product::*;
use super::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// A meeting's space: how it is joined, to its owner whom it lets in, and to
/// its owner and those in it which call is on
/// ([Meeting spaces](https://developers.google.com/workspace/meet/api/guides/meeting-spaces-overview)).
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleMeetSpace(
	/// Its id, its code as `abc-mnop-xyz`, or its whole address.
	#[param(path)]
	space: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let space = MeetSpaceName::parse(&space)?;
	let space = ProductMount::own_of::<GoogleMeetClient>(&cx.caller)
		.await?
		.space(&space)
		.await?;
	MediaBytes::serialize(MediaType::Json, &space)
}

/// The calls the account organized, the latest first, one that is on among
/// them. Google forgets each thirty days after it ends.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleMeetConferences(
	/// Begun at or after this, ie `2026-12-24` or
	/// `2026-12-24T09:00:00+11:00`.
	#[param]
	since: Option<PrecisionDate>,
	/// Begun before this.
	#[param]
	until: Option<PrecisionDate>,
	/// Only those held here, named as for `google_meet/space`.
	#[param]
	space: Option<SmolStr>,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let query = ConferenceQuery {
		since: since.map(|since| since.timestamp()).transpose()?,
		until: until.map(|until| until.timestamp()).transpose()?,
		space: space
			.map(|space| MeetSpaceName::parse(&space))
			.transpose()?,
	};
	let conferences = ProductMount::own_of::<GoogleMeetClient>(&cx.caller)
		.await?
		.conferences(query, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &conferences)
}

/// Who was in a call, under the names it showed, the last to come in first.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleMeetParticipants(
	/// The call's id, as `google_meet/conferences` lists it.
	#[param(path)]
	conference: SmolStr,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let page = page.map(PageCursor::new);
	let found = ProductMount::own_of::<GoogleMeetClient>(&cx.caller)
		.await?
		.participants(&conference, page)
		.await?;
	MediaBytes::serialize(MediaType::Json, &found)
}

/// Each time somebody was in a call, which shows when they were away.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleMeetSessions(
	/// The call's id, as `google_meet/conferences` lists it.
	#[param(path)]
	conference: SmolStr,
	/// Their id, as `google_meet/participants` lists it.
	#[param(path)]
	participant: SmolStr,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let page = page.map(PageCursor::new);
	let found = ProductMount::own_of::<GoogleMeetClient>(&cx.caller)
		.await?
		.sessions(&conference, &participant, page)
		.await?;
	MediaBytes::serialize(MediaType::Json, &found)
}

/// What was recorded of a call, and where its file is once it is ready.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleMeetRecordings(
	/// The call's id, as `google_meet/conferences` lists it.
	#[param(path)]
	conference: SmolStr,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let page = page.map(PageCursor::new);
	let found = ProductMount::own_of::<GoogleMeetClient>(&cx.caller)
		.await?
		.files(MeetFileKind::Recording, &conference, page)
		.await?;
	MediaBytes::serialize(MediaType::Json, &found)
}

/// The transcripts of a call, each a document once it is ready.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleMeetTranscripts(
	/// The call's id, as `google_meet/conferences` lists it.
	#[param(path)]
	conference: SmolStr,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let page = page.map(PageCursor::new);
	let found = ProductMount::own_of::<GoogleMeetClient>(&cx.caller)
		.await?
		.files(MeetFileKind::Transcript, &conference, page)
		.await?;
	MediaBytes::serialize(MediaType::Json, &found)
}

/// What was said in a call and by whom, in order, as Google heard it. The
/// document, which a person may have edited, can differ.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleMeetTranscript(
	/// The call's id, as `google_meet/conferences` lists it.
	#[param(path)]
	conference: SmolStr,
	/// Its id, as `google_meet/transcripts` lists it.
	#[param(path)]
	transcript: SmolStr,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let page = page.map(PageCursor::new);
	let found = ProductMount::own_of::<GoogleMeetClient>(&cx.caller)
		.await?
		.transcript(&conference, &transcript, page)
		.await?;
	MediaBytes::serialize(MediaType::Json, &found)
}

/// The notes Google took of a call, each a document once it is ready.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleMeetNotes(
	/// The call's id, as `google_meet/conferences` lists it.
	#[param(path)]
	conference: SmolStr,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let page = page.map(PageCursor::new);
	let found = ProductMount::own_of::<GoogleMeetClient>(&cx.caller)
		.await?
		.files(MeetFileKind::Notes, &conference, page)
		.await?;
	MediaBytes::serialize(MediaType::Json, &found)
}

/// Make a space to meet in, answering how to join it. It has no time and no
/// title, and nobody is told of it.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleMeetCreateSpace(
	cx: ActionContext<GoogleMeetCreateSpaceInput>,
) -> Result<MediaBytes> {
	let client = ProductMount::own_of::<GoogleMeetClient>(&cx.caller).await?;
	let receipts = CallReceipts::nearest(
		cx.caller.clone(),
		GoogleMeet::ID,
		client.account.name(),
	);
	let GoogleMeetCreateSpaceInput { access, token } = cx.input;
	let space = client
		.create_space(
			&receipts,
			access,
			token.map_or_else(CallToken::mint, CallToken::new),
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &space)
}

/// What [`GoogleMeetCreateSpace`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct GoogleMeetCreateSpaceInput {
	/// Whom it lets in, by the account's own settings where left out.
	#[serde(default)]
	pub access: Option<MeetAccess>,
	/// Names this act, so asking again makes one space. Minted where left out.
	#[serde(default)]
	pub token: Option<SmolStr>,
}

impl GoogleMeetCreateSpace {
	/// What a call would make, for whoever is asked to consent to it.
	pub(crate) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let GoogleMeetCreateSpaceInput { access, .. } =
			cx.input.body.into_json().await?;
		let client =
			ProductMount::own_of::<GoogleMeetClient>(&cx.caller).await?;
		// an access type says who joins without knocking, others having to
		// ([AccessType](https://developers.google.com/workspace/meet/api/reference/rest/v2/spaces#accesstype))
		let whom = match access {
			Some(MeetAccess::Open) => "anybody with its link",
			Some(MeetAccess::Trusted) => {
				"its organization, whoever is invited and whoever dials in"
			}
			Some(MeetAccess::Restricted) => "only whoever is invited",
			None => "whoever its own settings name",
		};
		format!(
			"a meeting of `{}`, which {whom} may join without knocking",
			client.account.name()
		)
		.xok()
	}
}

/// End the call that is on in a meeting, for everybody in it. None on is a
/// success. Only a meeting this client's Google project made can be.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleMeetEndConference(
	/// The meeting, named as for `google_meet/space`.
	#[param(path)]
	space: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let space = MeetSpaceName::parse(&space)?;
	let ended = ProductMount::own_of::<GoogleMeetClient>(&cx.caller)
		.await?
		.end_conference(&space)
		.await?;
	MediaBytes::serialize(MediaType::Json, &ended)
}

impl GoogleMeetEndConference {
	/// Which call would end, for whoever is asked to consent to it.
	pub(crate) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let space = MeetSpaceName::parse(&Verb::argument(&cx.input, "space")?)?;
		let client =
			ProductMount::own_of::<GoogleMeetClient>(&cx.caller).await?;
		let space = client.space(&space).await?;
		let name = space.code.unwrap_or(space.id);
		let Some(conference) = space.conference else {
			return format!("whichever call is on at `{name}`, none being now")
				.xok();
		};
		let began = client.conference(&conference).await?.since;
		format!(
			"the call now on at `{name}`, begun {}, for everybody in it",
			began.format_iso8601_secs()
		)
		.xok()
	}
}
