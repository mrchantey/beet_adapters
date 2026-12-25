//! [`GoogleMeetClient`], what is asked of Google.
use super::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// The calls of one Google account, which the verbs of [`GoogleMeet`](super::GoogleMeet) act as.
#[derive(Clone, Component)]
pub struct GoogleMeetClient {
	pub(super) api: ApiClient,
	/// The same api at the pace of `spaces.create`, far the slowest there is.
	pub(super) spaces: ApiClient,
	/// The same api at the pace of every other write.
	pub(super) writes: ApiClient,
	pub(super) account: VendorAccount,
}

/// Which calls to list, every one where nothing is named.
#[derive(Debug, Default, Clone)]
pub(super) struct ConferenceQuery {
	/// Begun at or after this.
	pub since: Option<Timestamp>,
	/// Begun before this.
	pub until: Option<Timestamp>,
	/// Held in this space.
	pub space: Option<MeetSpaceName>,
}

/// A space as a person may name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum MeetSpaceName {
	Id(SmolStr),
	/// Always in lower case, as Google tells it.
	Code(SmolStr),
}

/// The three lists of files a call may leave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MeetFileKind {
	Recording,
	Transcript,
	Notes,
}

impl MeetSpaceName {
	/// An id, a meeting code, or the address a meeting is joined at.
	///
	/// # Errors
	/// Errors on anything else, since it is quoted in a filter.
	pub fn parse(text: &str) -> Result<Self> {
		let text = text.trim();
		let name = text
			.strip_prefix("https://meet.google.com/")
			.map(|rest| rest.split(['?', '#']).next().unwrap_or(rest))
			.or_else(|| text.strip_prefix("spaces/"))
			.unwrap_or(text);
		let is_named = !name.is_empty()
			&& name.chars().all(|char| {
				char.is_ascii_alphanumeric() || matches!(char, '-' | '_')
			});
		if !is_named {
			bevybail!(
				"`{text}` is no meeting: name one by its id, its code as \
				 `abc-mnop-xyz` or its whole address"
			);
		}
		// a code is `[a-z]+-[a-z]+-[a-z]+`, in either case
		let parts = name.split('-').collect::<Vec<_>>();
		let is_code = parts.len() == 3
			&& parts.iter().all(|part| {
				!part.is_empty()
					&& part.chars().all(|char| char.is_ascii_alphabetic())
			});
		match is_code {
			true => Self::Code(name.to_ascii_lowercase().into()),
			false => Self::Id(name.into()),
		}
		.xok()
	}

	fn as_str(&self) -> &str {
		match self {
			Self::Id(name) | Self::Code(name) => name,
		}
	}
}

impl MeetFileKind {
	fn as_wire(self) -> &'static str {
		match self {
			Self::Recording => "recordings",
			Self::Transcript => "transcripts",
			Self::Notes => "smartNotes",
		}
	}
}

impl ConferenceQuery {
	/// By the fields and form of
	/// [conferenceRecords.list](https://developers.google.com/workspace/meet/api/reference/rest/v2/conferenceRecords/list),
	/// `None` where nothing is named. Its examples have `<=` and no `<`, so one
	/// begun at `until` itself is among what this finds.
	fn filter(&self) -> Option<String> {
		let time = |name: &str, time: Timestamp| {
			format!("{name}\"{}\"", time.format_iso8601())
		};
		let terms = [
			self.space.as_ref().map(|space| match space {
				MeetSpaceName::Id(id) => {
					format!("space.name = \"spaces/{id}\"")
				}
				MeetSpaceName::Code(code) => {
					format!("space.meeting_code = \"{code}\"")
				}
			}),
			self.since.map(|since| time("start_time>=", since)),
			self.until.map(|until| time("start_time<=", until)),
		]
		.into_iter()
		.flatten()
		.collect::<Vec<_>>();
		(!terms.is_empty()).then(|| terms.join(" AND "))
	}
}

impl GoogleMeetClient {
	pub(super) const BASE: &'static str = "https://meet.googleapis.com/";

	/// The address of a thing, each of `segments` encoded as one.
	fn path<'a>(segments: impl IntoIterator<Item = &'a str>) -> Url {
		segments.into_iter().fold(Url::coerce("v2"), Url::push)
	}

	/// That address beneath a call.
	fn beneath(conference: &str, rest: &[&str]) -> Url {
		Self::path(
			["conferenceRecords", conference]
				.into_iter()
				.chain(rest.iter().copied()),
		)
	}

	async fn get<T: DeserializeOwned>(
		&self,
		action: &'static str,
		path: Url,
	) -> Result<T> {
		self.api
			.send(action, Request::get(path), Resend::Safe)
			.await?
			.json::<T>()
	}

	/// One page of a list, `most` being as many as Google gives, since by
	/// default some lists give ten.
	async fn page<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
		most: &str,
		page: Option<&PageCursor>,
	) -> Result<WirePage<T>> {
		let mut request = request.with_param("pageSize", most);
		if let Some(page) = page {
			request = request.with_param("pageToken", page.as_str());
		}
		self.api
			.send(action, request, Resend::Safe)
			.await?
			.json::<WirePage<T>>()
	}

	/// One page of what is beneath a call, `rest` ending in the list's name.
	///
	/// No page says that a list beneath nothing is refused, so where there is
	/// nothing in one what it is beneath is read.
	async fn list<T, O>(
		&self,
		action: &'static str,
		(conference, rest): (&str, &[&str]),
		most: &str,
		page: Option<PageCursor>,
	) -> Result<Paged<O>>
	where
		T: DeserializeOwned,
		O: From<T>,
	{
		let request = Request::get(Self::beneath(conference, rest));
		let found =
			self.page::<T>(action, request, most, page.as_ref()).await?;
		let next = found.next();
		if found.items.is_empty() && page.is_none() && next.is_none() {
			let parent = &rest[..rest.len().saturating_sub(1)];
			self.get::<serde_json::Map<String, serde_json::Value>>(
				action,
				Self::beneath(conference, parent),
			)
			.await?;
		}
		Paged {
			items: found.items.into_iter().map(O::from).collect(),
			next,
		}
		.xok()
	}

	/// ([spaces.get](https://developers.google.com/workspace/meet/api/reference/rest/v2/spaces/get)).
	pub(super) async fn space(
		&self,
		space: &MeetSpaceName,
	) -> Result<MeetSpace> {
		self.get::<WireSpace>(
			"get space",
			Self::path(["spaces", space.as_str()]),
		)
		.await
		.map(MeetSpace::from)
	}

	pub(super) async fn conference(
		&self,
		conference: &str,
	) -> Result<MeetConference> {
		self.get::<WireConference>(
			"get conference",
			Self::beneath(conference, &[]),
		)
		.await
		.map(MeetConference::from)
	}

	/// The calls the user organized, the latest first
	/// ([conferenceRecords.list](https://developers.google.com/workspace/meet/api/reference/rest/v2/conferenceRecords/list)).
	pub(super) async fn conferences(
		&self,
		query: ConferenceQuery,
		page: Option<PageCursor>,
	) -> Result<Paged<MeetConference>> {
		let mut found =
			self.conferences_by(query.filter(), page.as_ref()).await?;
		if let Some(until) = query.until {
			found.items.retain(|one| one.since < until);
		}
		found.xok()
	}

	/// Those that ended at or after `since`, one that is on having no end to
	/// be found by.
	pub(super) async fn ended_conferences(
		&self,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Result<Paged<MeetConference>> {
		let filter = since
			.map(|since| format!("end_time>=\"{}\"", since.format_iso8601()));
		self.conferences_by(filter, page.as_ref()).await
	}

	async fn conferences_by(
		&self,
		filter: Option<String>,
		page: Option<&PageCursor>,
	) -> Result<Paged<MeetConference>> {
		let mut request = Request::get(Self::path(["conferenceRecords"]));
		if let Some(filter) = filter {
			request = request.with_param("filter", &filter);
		}
		let found = self
			.page::<WireConference>("list conferences", request, "100", page)
			.await?;
		Paged {
			next: found.next(),
			items: found.items.into_iter().map(MeetConference::from).collect(),
		}
		.xok()
	}

	/// Who was in a call, the last to come in first
	/// ([participants.list](https://developers.google.com/workspace/meet/api/reference/rest/v2/conferenceRecords.participants/list)).
	pub(super) async fn participants(
		&self,
		conference: &str,
		page: Option<PageCursor>,
	) -> Result<Paged<MeetParticipant>> {
		self.list::<WireParticipant, _>(
			"list participants",
			(conference, &["participants"]),
			"250",
			page,
		)
		.await
	}

	/// Each stay of one of them, the last first
	/// ([participantSessions.list](https://developers.google.com/workspace/meet/api/reference/rest/v2/conferenceRecords.participants.participantSessions/list)).
	pub(super) async fn sessions(
		&self,
		conference: &str,
		participant: &str,
		page: Option<PageCursor>,
	) -> Result<Paged<MeetSession>> {
		self.list::<WireSession, _>(
			"list sessions",
			(conference, &[
				"participants",
				participant,
				"participantSessions",
			]),
			"250",
			page,
		)
		.await
	}

	/// The files of a call, the first first, by the lists of
	/// [recordings](https://developers.google.com/workspace/meet/api/reference/rest/v2/conferenceRecords.recordings/list),
	/// [transcripts](https://developers.google.com/workspace/meet/api/reference/rest/v2/conferenceRecords.transcripts/list)
	/// and [smartNotes](https://developers.google.com/workspace/meet/api/reference/rest/v2/conferenceRecords.smartNotes/list).
	pub(super) async fn files(
		&self,
		kind: MeetFileKind,
		conference: &str,
		page: Option<PageCursor>,
	) -> Result<Paged<MeetFile>> {
		let action = match kind {
			MeetFileKind::Recording => "list recordings",
			MeetFileKind::Transcript => "list transcripts",
			MeetFileKind::Notes => "list notes",
		};
		self.list::<WireFile, _>(
			action,
			(conference, &[kind.as_wire()]),
			"100",
			page,
		)
		.await
	}

	/// What was said, in the order it was
	/// ([entries.list](https://developers.google.com/workspace/meet/api/reference/rest/v2/conferenceRecords.transcripts.entries/list)).
	pub(super) async fn transcript(
		&self,
		conference: &str,
		transcript: &str,
		page: Option<PageCursor>,
	) -> Result<Paged<MeetSpeech>> {
		self.list::<WireSpeech, _>(
			"list transcript entries",
			(conference, &["transcripts", transcript, "entries"]),
			"100",
			page,
		)
		.await
	}

	/// Make a space, once for each `token`
	/// ([spaces.create](https://developers.google.com/workspace/meet/api/reference/rest/v2/spaces/create)).
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::OutcomeUnknown`] where no reply came, a
	/// space being in no list to look for it in, and where the one made does
	/// not say it lets in whom `access` names.
	pub(super) fn create_space(
		&self,
		receipts: &CallReceipts,
		access: Option<MeetAccess>,
		token: CallToken,
	) -> Reply<MeetSpace> {
		let (api, client) = (self.spaces.clone(), self.clone());
		CallReceipts::once(
			Some(receipts),
			"google_meet/create-space",
			token,
			access,
			move |_| {
				Box::pin(async move { Self::make_space(&api, access).await })
			},
			// a code or an address may come to be another space's
			|made| vec![made.id.clone()],
			move |made| {
				Box::pin(async move {
					let [id] = made.as_slice() else {
						bevybail!("its receipt names no space");
					};
					client.space(&MeetSpaceName::Id(id.clone())).await
				})
			},
		)
	}

	pub(super) async fn make_space(
		api: &ApiClient,
		access: Option<MeetAccess>,
	) -> Result<MeetSpace> {
		const ACTION: &str = "create space";
		let body = match access {
			Some(access) => {
				json!({ "config": { "accessType": access.as_wire() } })
			}
			None => json!({}),
		};
		let request =
			Request::post(Self::path(["spaces"])).with_json_body(&body)?;
		let made = api
			.send(ACTION, request, Resend::Once {
				look: "Google lists no spaces, and one nobody has the link of \
				       is joined by nobody, so another may be made",
			})
			.await?
			.json::<WireSpace>()
			.map(MeetSpace::from)?;
		// it is there, and may let in more than was asked for
		if access.is_some() && made.access != access {
			return Err(Self::error(
				api,
				ACTION,
				ApiFailureKind::OutcomeUnknown,
				format!(
					"the space `{}` was made, and Google does not say it lets \
					 in only whom you named: see its settings before giving \
					 anybody its link",
					made.id
				),
			));
		}
		made.xok()
	}

	/// End the call that is on in a space, for everybody in it
	/// ([spaces.endActiveConference](https://developers.google.com/workspace/meet/api/reference/rest/v2/spaces/endActiveConference)).
	/// None on is a success.
	///
	/// Google ends whichever is on as it is asked, and names none in its
	/// answer.
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::Forbidden`] where the user is not told
	/// whether one is on.
	pub(super) async fn end_conference(
		&self,
		space: &MeetSpaceName,
	) -> Result<MeetEnded> {
		const ACTION: &str = "end conference";
		// 1. its id, a code not being taken, and what there is to end
		let space = self.space(space).await?;
		let Some(conference) = space.conference else {
			// its access is told to its owner, who is told of a call too
			return match space.access {
				Some(_) => MeetEnded {
					space: space.id,
					conference: None,
				}
				.xok(),
				None => Err(Self::error(
					&self.api,
					ACTION,
					ApiFailureKind::Forbidden,
					"only a meeting's owner may end its call, and Google tells \
					 only its owner and those in it whether one is on",
				)),
			};
		};
		// 2. end it
		let path = Self::path([
			"spaces",
			&format!("{}:endActiveConference", space.id),
		]);
		let answer = self
			.writes
			.send(ACTION, Request::post(path), Resend::Once {
				look: "`google_meet/space` says whether a call is on",
			})
			.await;
		// 3. where that failed, it is over all the same if another is on or
		// none is, ie its last person left
		if let Err(err) = answer {
			let id = MeetSpaceName::Id(space.id.clone());
			match self.space(&id).await {
				Ok(after) if after.conference.as_ref() != Some(&conference) => {
				}
				_ => return Err(err),
			}
		}
		MeetEnded {
			space: space.id,
			conference: Some(conference),
		}
		.xok()
	}

	/// The error of a call that did not do as asked.
	fn error(
		api: &ApiClient,
		action: &'static str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: api.product().into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// However a person copies it.
	#[beet::test]
	fn parses_a_space() {
		let code = MeetSpaceName::Code("abc-mnop-xyz".into());
		for text in [
			"abc-mnop-xyz",
			"ABC-mnop-XYZ",
			" https://meet.google.com/abc-mnop-xyz?authuser=1 ",
		] {
			MeetSpaceName::parse(text).unwrap().xpect_eq(code.clone());
		}
		for text in ["jQCFfuBOdN5z", "spaces/jQCFfuBOdN5z"] {
			MeetSpaceName::parse(text)
				.unwrap()
				.xpect_eq(MeetSpaceName::Id("jQCFfuBOdN5z".into()));
		}
		for text in ["", "a b", "a\"", "https://example.com/a", "a/b"] {
			MeetSpaceName::parse(text).xpect_err();
		}
	}
}
