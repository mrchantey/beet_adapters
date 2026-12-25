//! [`GoogleMeetMock`], answering as the
//! [reference](https://developers.google.com/workspace/meet/api/reference/rest/v2)
//! has each method. No page lists its refusals: they are of the form
//! AIP-193 gives, which the
//! [release notes](https://developers.google.com/workspace/release-notes) of
//! 2026-11-30 say they have, and each one's status is `assumed`.
use super::client::*;
use super::verbs::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;

/// The spaces and calls a pottery's owner may see.
#[derive(Clone)]
struct GoogleMeetMock(Arc<Mutex<MeetState>>);

struct MeetState {
	spaces: Vec<Json>,
	/// Those the owner organized, and no others.
	conferences: Vec<Json>,
	/// Calls ended by whoever may.
	ended: Vec<String>,
}

/// A status, its name, its message, and the field to blame.
#[derive(Clone, Copy)]
struct MeetRefusal(u16, &'static str, &'static str, Option<&'static str>);

impl MeetRefusal {
	const NOT_FOUND: Self =
		Self(404, "NOT_FOUND", "Requested entity was not found.", None);
	const FORBIDDEN: Self = Self(
		403,
		"PERMISSION_DENIED",
		"The caller does not have permission",
		None,
	);

	const fn invalid(field: &'static str) -> Self {
		Self(
			400,
			"INVALID_ARGUMENT",
			"Request contains an invalid argument.",
			Some(field),
		)
	}

	fn respond(&self) -> Response {
		let Self(code, status, message, field) = self;
		let mut error =
			json!({ "code": code, "message": message, "status": status });
		if let Some(field) = field {
			error["details"] = json!([{
				"@type": "type.googleapis.com/google.rpc.BadRequest",
				"fieldViolations": [{
					"field": field, "description": "Not as documented.",
				}],
			}]);
		}
		Self::with_body(*code, error)
	}

	fn with_body(code: u16, error: Json) -> Response {
		Response::with_json(&json!({ "error": error }))
			.unwrap()
			.with_status(StatusCode::new(code))
	}
}

type Answered = Result<Json, MeetRefusal>;

impl GoogleMeetMock {
	/// Whose call is on.
	const OPEN: &'static str = "jQCFfuBOdN5z";
	const OPEN_CODE: &'static str = "abc-mnop-xyz";
	/// Another person's, which the owner of the account has only the link of.
	const OTHERS: &'static str = "kRDGgvCPeO6a";
	/// The call that is on.
	const NOW: &'static str = "conf-now";
	/// The one with files, and somebody of every kind.
	const HELD: &'static str = "conf-held";
	/// The most on a page, the service being free to give fewer than asked for.
	const PAGE: usize = 2;
	const TAG: &'static str = r#"verbs=[
		"google_meet/space", "google_meet/conferences",
		"google_meet/participants", "google_meet/sessions",
		"google_meet/recordings", "google_meet/transcripts",
		"google_meet/transcript", "google_meet/notes",
		"google_meet/create-space", "google_meet/end-conference"
	]"#;

	fn new() -> Self {
		let conference = |id: &str, start: &str, end: Option<&str>| {
			let mut conference = json!({
				"name": format!("conferenceRecords/{id}"),
				"startTime": start,
				"expireTime": "2026-04-05T00:00:00Z",
				"space": format!("spaces/{}", Self::OPEN),
			});
			if let Some(end) = end {
				conference["endTime"] = end.into();
			}
			conference
		};
		Self(Arc::new(Mutex::new(MeetState {
			spaces: vec![
				// v2/spaces, as its owner sees it
				json!({
					"name": format!("spaces/{}", Self::OPEN),
					"meetingUri":
						format!("https://meet.google.com/{}", Self::OPEN_CODE),
					"meetingCode": Self::OPEN_CODE,
					"config": {
						"accessType": "TRUSTED", "entryPointAccess": "ALL",
					},
					"activeConference": {
						"conferenceRecord":
							format!("conferenceRecords/{}", Self::NOW),
					},
					"phoneAccess": [{
						"phoneNumber": "+61255501234", "pin": "19707127300",
						"regionCode": "AU", "languageCode": "en-AU",
					}],
				}),
				// and as somebody who is neither its owner nor in it does
				json!({
					"name": format!("spaces/{}", Self::OTHERS),
					"meetingUri": "https://meet.google.com/qrs-tuvw-abc",
					"meetingCode": "qrs-tuvw-abc",
				}),
			],
			// the latest first
			conferences: vec![
				conference(Self::NOW, "2026-03-05T09:00:00Z", None),
				conference(
					"conf-third",
					"2026-03-04T09:00:00Z",
					Some("2026-03-04T10:00:00Z"),
				),
				// to the nanosecond, as a `Timestamp` may be
				conference(
					Self::HELD,
					"2026-03-03T09:00:00.123456789Z",
					Some("2026-03-03T10:00:00.5Z"),
				),
				conference(
					"conf-second",
					"2026-03-02T09:00:00Z",
					Some("2026-03-02T10:00:00Z"),
				),
				conference(
					"conf-first",
					"2026-03-01T09:00:00Z",
					Some("2026-03-01T10:00:00Z"),
				),
			],
			ended: Vec::new(),
		})))
	}

	fn state(&self) -> MutexGuard<'_, MeetState> { self.0.lock().unwrap() }

	/// The lists beneath one call, by
	/// <https://developers.google.com/workspace/meet/api/reference/rest/v2/conferenceRecords.participants>
	/// and those beside it.
	fn beneath(path: &[&str]) -> Vec<Json> {
		let name = |id: &str| format!("conferenceRecords/{}/{id}", Self::HELD);
		let participant = |id: &str, user: &str, about: Json| {
			json!({
				"name": name(&format!("participants/{id}")),
				user: about,
				"earliestStartTime": "2026-03-03T09:01:00Z",
				"latestEndTime": "2026-03-03T09:59:00Z",
			})
		};
		let docs = |id: &str| {
			json!({
				"document": id,
				"exportUri":
					format!("https://docs.google.com/document/d/{id}/view"),
			})
		};
		match path {
			[Self::HELD, "participants"] => {
				let mut there = participant(
					"p-ann",
					"signedinUser",
					json!({"user": "users/1100", "displayName": "Ann Ash"}),
				);
				// still in it, so far as was told
				there.as_object_mut().unwrap().remove("latestEndTime");
				vec![
					there,
					participant(
						"p-robin",
						"anonymousUser",
						json!({"displayName": "Robin Reed"}),
					),
					participant(
						"p-phone",
						"phoneUser",
						json!({"displayName": "+61 2 ••••• 34"}),
					),
					participant("p-new", "agentUser", json!({})),
					// with every optional field missing
					json!({"name": name("participants/p-bare")}),
				]
			}
			[Self::HELD, "participants", "p-robin", "participantSessions"] => {
				["s-3", "s-2", "s-1"]
					.map(|id| {
						json!({
							"name": name(&format!(
								"participants/p-robin/participantSessions/{id}"
							)),
							"startTime": "2026-03-03T09:01:00Z",
							"endTime": "2026-03-03T09:30:00Z",
						})
					})
					.to_vec()
			}
			[Self::HELD, "recordings"] => vec![
				json!({
					"name": name("recordings/r-1"),
					"state": "FILE_GENERATED",
					"startTime": "2026-03-03T09:05:00Z",
					"endTime": "2026-03-03T09:55:00Z",
					"driveDestination": {
						"file": "1RecordingOfTheCall",
						"exportUri":
							"https://drive.google.com/file/d/1RecordingOfTheCall/view",
					},
				}),
				json!({
					"name": name("recordings/r-2"),
					"state": "ENDED",
					"startTime": "2026-03-03T09:56:00Z",
					"endTime": "2026-03-03T09:58:00Z",
				}),
				json!({
					"name": name("recordings/r-3"),
					"state": "STARTED",
					"startTime": "2026-03-03T09:59:00Z",
				}),
				json!({
					"name": name("recordings/r-4"), "state": "ARCHIVED",
				}),
			],
			[Self::HELD, "transcripts"] => vec![json!({
				"name": name("transcripts/t-1"),
				"state": "FILE_GENERATED",
				"startTime": "2026-03-03T09:05:00Z",
				"endTime": "2026-03-03T09:55:00Z",
				"docsDestination": docs("1WhatWasSaid"),
			})],
			[Self::HELD, "smartNotes"] => vec![json!({
				"name": name("smartNotes/n-1"),
				"state": "FILE_GENERATED",
				"startTime": "2026-03-03T09:05:00Z",
				"endTime": "2026-03-03T09:55:00Z",
				"docsDestination": docs("1NotesOfTheCall"),
			})],
			[Self::HELD, "transcripts", "t-1", "entries"] => (1..=5)
				.map(|index| {
					json!({
						"name": name(&format!(
							"transcripts/t-1/entries/e-{index}"
						)),
						"participant": name("participants/p-robin"),
						"text": format!("Line {index}."),
						"languageCode": "en-AU",
						"startTime":
							format!("2026-03-03T09:05:0{index}Z"),
						"endTime":
							format!("2026-03-03T09:05:0{index}.900Z"),
					})
				})
				.collect(),
			_ => Vec::new(),
		}
	}

	/// Refuse a parameter the method does not name.
	fn only(parts: &RequestParts, names: &[&str]) -> Result<(), MeetRefusal> {
		let is_known = parts
			.url()
			.params()
			.iter()
			.all(|param| names.contains(&param.key.as_str()));
		match is_known {
			true => Ok(()),
			false => Err(MeetRefusal::invalid("query")),
		}
	}

	/// A page of `items` from the one `pageToken` names, an empty one coming
	/// after the first, since "the service might return fewer than this value".
	fn page(name: &str, items: Vec<Json>, parts: &RequestParts) -> Answered {
		// each list has a default of its own, so one is always asked for
		parts
			.get_param("pageSize")
			.and_then(|size| size.parse::<usize>().ok())
			.filter(|size| *size > 0)
			.ok_or(MeetRefusal::invalid("page_size"))?;
		let start = match parts.get_param("pageToken") {
			Some(token) => {
				if let Some(next) = token.strip_prefix("empty-") {
					return Ok(
						json!({"nextPageToken": format!("page-{next}")}),
					);
				}
				token
					.strip_prefix("page-")
					.and_then(|token| token.parse::<usize>().ok())
					.ok_or(MeetRefusal::invalid("page_token"))?
			}
			None => 0,
		};
		let page = items
			.iter()
			.skip(start)
			.take(Self::PAGE)
			.cloned()
			.collect::<Vec<_>>();
		let end = start + page.len();
		// an empty list is left out, as the api leaves out every default
		let mut answer = json!({});
		if !page.is_empty() {
			answer[name] = page.into();
		}
		if end < items.len() {
			let kind = if start == 0 { "empty" } else { "page" };
			answer["nextPageToken"] = format!("{kind}-{end}").into();
		}
		Ok(answer)
	}

	/// Whether `conference` meets `filter`, in the words of
	/// <https://developers.google.com/workspace/meet/api/reference/rest/v2/conferenceRecords/list>
	/// alone, though a guide writes others.
	fn meets(
		state: &MeetState,
		conference: &Json,
		filter: &str,
	) -> Result<bool, MeetRefusal> {
		let refusal = MeetRefusal::invalid("filter");
		for term in filter.split(" AND ") {
			let term = term.strip_suffix('"').ok_or(refusal)?;
			let (field, value) = term.split_once('"').ok_or(refusal)?;
			let space = conference["space"].as_str().unwrap();
			let millis = |value: &str| {
				Timestamp::parse_iso8601(value).map(|time| time.millis())
			};
			let is_met = match field {
				"space.name = " => space == value,
				"space.meeting_code = " => state.spaces.iter().any(|one| {
					one["name"] == space && one["meetingCode"] == value
				}),
				_ => {
					let (field, is_from) = match field {
						"start_time>=" => ("startTime", true),
						"start_time<=" => ("startTime", false),
						"end_time>=" => ("endTime", true),
						"end_time<=" => ("endTime", false),
						_ => return Err(refusal),
					};
					let bound = millis(value).ok_or(refusal)?;
					match conference[field].as_str().and_then(millis) {
						Some(time) if is_from => time >= bound,
						Some(time) => time <= bound,
						None => false,
					}
				}
			};
			if !is_met {
				return Ok(false);
			}
		}
		Ok(true)
	}

	fn reply(&self, parts: &RequestParts, body: &[u8]) -> Answered {
		let mut state = self.state();
		let path = parts
			.url()
			.path()
			.iter()
			.map(SmolStr::as_str)
			.collect::<Vec<_>>();
		match (*parts.method(), path.as_slice()) {
			(HttpMethod::Get, ["oauth2", "v2", "userinfo"]) => {
				Ok(json!({"id": "1100", "email": "ann@example.com"}))
			}
			(HttpMethod::Post, ["v2", "spaces"]) => state.create(body),
			// by its id, "case sensitive", or by its code, which is not
			(HttpMethod::Get, ["v2", "spaces", id]) => {
				Self::only(parts, &[])?;
				state
					.spaces
					.iter()
					.find(|space| {
						space["name"] == format!("spaces/{id}")
							|| space["meetingCode"] == id.to_lowercase()
					})
					.cloned()
					.ok_or(MeetRefusal::NOT_FOUND)
			}
			(HttpMethod::Post, ["v2", "spaces", act]) => {
				let id = act
					.strip_suffix(":endActiveConference")
					.ok_or(MeetRefusal::NOT_FOUND)?;
				// "must be empty", or as the guide's own `curl` has it
				if !matches!(body, b"" | b"{}") {
					return Err(MeetRefusal::invalid("body"));
				}
				state.end(id)
			}
			(HttpMethod::Get, ["v2", "conferenceRecords"]) => {
				Self::only(parts, &["pageSize", "pageToken", "filter"])?;
				let mut found = Vec::new();
				for conference in &state.conferences {
					let is_met = match parts.get_param("filter") {
						Some(filter) => {
							Self::meets(&state, conference, filter)?
						}
						None => true,
					};
					if is_met {
						found.push(conference.clone());
					}
				}
				Self::page("conferenceRecords", found, parts)
			}
			(HttpMethod::Get, ["v2", "conferenceRecords", id]) => state
				.conferences
				.iter()
				.find(|one| one["name"] == format!("conferenceRecords/{id}"))
				.cloned()
				.ok_or(MeetRefusal::NOT_FOUND),
			(HttpMethod::Get, ["v2", "conferenceRecords", rest @ ..]) => {
				// one of a list, else a list, which is empty where there is no
				// such call, no page saying it is refused
				let found = Self::beneath(rest);
				let name = match rest.last().copied() {
					Some("entries") => "transcriptEntries",
					Some(
						name @ ("participants"
						| "participantSessions"
						| "recordings"
						| "transcripts"
						| "smartNotes"),
					) => name,
					_ => {
						let (_, above) = rest.split_last().unwrap();
						let name =
							format!("conferenceRecords/{}", rest.join("/"));
						return Self::beneath(above)
							.into_iter()
							.find(|one| one["name"] == name)
							.ok_or(MeetRefusal::NOT_FOUND);
					}
				};
				Self::only(parts, &["pageSize", "pageToken"])?;
				Self::page(name, found, parts)
			}
			_ => Err(MeetRefusal::NOT_FOUND),
		}
	}
}

impl MeetState {
	/// <https://developers.google.com/workspace/meet/api/reference/rest/v2/spaces/create>,
	/// the user's own settings being to let anybody in.
	fn create(&mut self, body: &[u8]) -> Answered {
		let refusal = MeetRefusal::invalid("space.config.access_type");
		let asked = serde_json::from_slice::<Json>(body)
			.ok()
			.and_then(|asked| asked.as_object().cloned())
			.ok_or(MeetRefusal::invalid("space"))?;
		let mut access = "OPEN".to_string();
		for (name, config) in &asked {
			let config = config.as_object().filter(|_| name == "config");
			for (name, value) in config.ok_or(refusal)? {
				access = value
					.as_str()
					.filter(|value| {
						name == "accessType"
							&& ["OPEN", "TRUSTED", "RESTRICTED"].contains(value)
					})
					.ok_or(refusal)?
					.into();
			}
		}
		let made = self.spaces.len();
		let code = format!("new-{}-spc", ["aaaa", "bbbb", "cccc"][made % 3]);
		let space = json!({
			"name": format!("spaces/made{made}"),
			"meetingUri": format!("https://meet.google.com/{code}"),
			"meetingCode": code,
			"config": {"accessType": access, "entryPointAccess": "ALL"},
		});
		self.spaces.push(space.clone());
		Ok(space)
	}

	/// <https://developers.google.com/workspace/meet/api/reference/rest/v2/spaces/endActiveConference>,
	/// by its id alone. No page says what one with nothing on answers.
	fn end(&mut self, id: &str) -> Answered {
		let space = self
			.spaces
			.iter_mut()
			.find(|space| space["name"] == format!("spaces/{id}"))
			.ok_or(MeetRefusal::NOT_FOUND)?;
		if space["config"].is_null() {
			return Err(MeetRefusal::FORBIDDEN);
		}
		let ended = space
			.as_object_mut()
			.unwrap()
			.remove("activeConference")
			.ok_or(MeetRefusal(
			400,
			"FAILED_PRECONDITION",
			"There is no active conference for the given space.",
			None,
		))?;
		let ended = ended["conferenceRecord"].as_str().unwrap().to_string();
		self.ended.push(ended);
		Ok(json!({}))
	}
}

impl VendorMock for GoogleMeetMock {
	fn install(&self, app: &mut App) { app.add_plugins(GooglePlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let mock = self.clone();
		Box::pin(async move {
			let is_known = request
				.headers
				.first_raw("authorization")
				.is_some_and(|sent| sent.contains(MockTransport::CREDENTIAL));
			if !is_known {
				return mock
					.refuse(&request, MockRefusal::LapsedToken)
					.unwrap()
					.xok();
			}
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			match mock.reply(&parts, &body) {
				Ok(reply) => Response::with_json(&reply),
				Err(refusal) => refusal.respond().xok(),
			}
		})
	}

	/// By <https://developers.google.com/workspace/meet/api/guides/limits>,
	/// which names no time to wait. A refused scope is as
	/// <https://github.com/googleapis/googleapis/blob/master/google/api/error_reason.proto>
	/// has it.
	fn refuse(
		&self,
		_request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		let reason = |code: u16, status: &str, message: &str, reason: &str| {
			MeetRefusal::with_body(
				code,
				json!({
					"code": code, "status": status, "message": message,
					"details": [{
						"@type": "type.googleapis.com/google.rpc.ErrorInfo",
						"reason": reason,
						"domain": "googleapis.com",
					}],
				}),
			)
		};
		match refusal {
			MockRefusal::LapsedToken => reason(
				401,
				"UNAUTHENTICATED",
				"Request had invalid authentication credentials.",
				"ACCESS_TOKEN_EXPIRED",
			),
			MockRefusal::RefusedScope => reason(
				403,
				"PERMISSION_DENIED",
				"Request had insufficient authentication scopes.",
				"ACCESS_TOKEN_SCOPE_INSUFFICIENT",
			),
			MockRefusal::Forbidden => MeetRefusal::FORBIDDEN.respond(),
			MockRefusal::Throttled { .. } => reason(
				429,
				"RESOURCE_EXHAUSTED",
				"Quota exceeded for quota metric 'Read requests'",
				"RATE_LIMIT_EXCEEDED",
			),
			MockRefusal::NotFound => MeetRefusal::NOT_FOUND.respond(),
			MockRefusal::Unavailable => MeetRefusal(
				503,
				"UNAVAILABLE",
				"The service is currently unavailable.",
				None,
			)
			.respond(),
			MockRefusal::QuotaSpent | MockRefusal::CursorExpired => {
				return None;
			}
		}
		.xsome()
	}

	/// A call is over, or one that was on has ended.
	fn happen(&self, event: MockEvent) {
		let mut state = self.state();
		let now = Timestamp::now().format_iso8601();
		match event {
			MockEvent::Arrives { .. } => {
				let id = state.conferences.len();
				state.conferences.insert(
					0,
					json!({
						"name": format!("conferenceRecords/conf-new{id}"),
						"startTime": now,
						"endTime": now,
						"space": format!("spaces/{}", Self::OPEN),
					}),
				);
			}
			MockEvent::Changes { .. } => {
				let conference = state
					.conferences
					.iter_mut()
					.find(|one| one["endTime"].is_null());
				if let Some(conference) = conference {
					conference["endTime"] = now.into();
				}
			}
			MockEvent::Vanishes { .. } => drop(state.conferences.pop()),
		}
	}
}

/// Run `test` with the meetings, their account and the tag declaring `tag` too.
async fn with_scene<Fut>(
	mock: &GoogleMeetMock,
	tag: &str,
	test: impl 'static + FnOnce(MockScene) -> Fut,
) where
	Fut: 'static + Future<Output = Result>,
{
	let scene = format!(
		r#"
<GoogleAccount bx:ref="office" name="office"
	client_id="1234.apps.googleusercontent.com" secret="OFFICE_GOOGLE"/>
<Router>
	<GoogleMeet account=$entity:office {tag}/>
</Router>
"#
	);
	MockTransport::new(mock.clone())
		.run(&scene, test)
		.await
		.unwrap();
}

/// Ask the scene's router, as its owner does.
async fn ask(scene: &MockScene, request: Request) -> Result<Json> {
	let router = scene
		.world()
		.with_state::<Query<Entity, With<Router>>, _>(|routers| {
			routers.iter().next()
		})
		.await
		.ok_or_else(|| bevyhow!("the scene has no router"))?;
	scene
		.world()
		.entity(router)
		.exchange(request)
		.await
		.into_result()
		.await?
		.json()
		.await
}

fn space(name: &str) -> MeetSpaceName { MeetSpaceName::parse(name).unwrap() }

/// The failure `answer` is.
fn failed<T>(answer: Result<T>) -> ApiFailure {
	let Err(err) = answer else {
		panic!("it was answered");
	};
	err.downcast_ref::<ApiError>()
		.unwrap_or_else(|| panic!("no failure of Google's: {err}"))
		.failure
		.clone()
}

#[beet::test(timeout_ms = 60_000)]
async fn reads_conform() {
	with_scene(&GoogleMeetMock::new(), "", |scene| async move {
		let meet = scene.own::<GoogleMeetClient>().await?;
		let checks = ContractChecks::new(&scene.mock);
		let held = GoogleMeetMock::HELD;
		// 1. one of each way a thing is read
		checks
			.read("google_meet/space", || {
				let meet = meet.clone();
				Box::pin(
					async move { meet.space(&space("jQCFfuBOdN5z")).await },
				)
			})
			.await?;
		checks
			.read("google_meet/participants", || {
				let meet = meet.clone();
				Box::pin(async move { meet.participants(held, None).await })
			})
			.await?;
		// 2. each listing to its end
		let calls = checks
			.pages("google_meet/conferences", |page| {
				let meet = meet.clone();
				Box::pin(async move { meet.conferences(default(), page).await })
			})
			.await?;
		calls.len().xpect_eq(5);
		let people = checks
			.pages("google_meet/participants", |page| {
				let meet = meet.clone();
				Box::pin(async move { meet.participants(held, page).await })
			})
			.await?;
		people
			.iter()
			.map(|one| (one.id.as_str(), one.kind))
			.collect::<Vec<_>>()
			.xpect_eq(vec![
				("p-ann", MeetParticipantKind::SignedIn),
				("p-robin", MeetParticipantKind::Anonymous),
				("p-phone", MeetParticipantKind::Phone),
				("p-new", MeetParticipantKind::Unknown),
				("p-bare", MeetParticipantKind::Unknown),
			]);
		people[0].user.as_deref().xpect_eq(Some("1100"));
		people[0].until.xpect_none();
		people[1].name.as_deref().xpect_eq(Some("Robin Reed"));
		let speech = checks
			.pages("google_meet/transcript", |page| {
				let meet = meet.clone();
				Box::pin(
					async move { meet.transcript(held, "t-1", page).await },
				)
			})
			.await?;
		speech
			.iter()
			.map(|one| one.text.as_str())
			.collect::<Vec<_>>()
			.xpect_eq(vec![
				"Line 1.", "Line 2.", "Line 3.", "Line 4.", "Line 5.",
			]);
		speech[0].participant.as_deref().xpect_eq(Some("p-robin"));
		let sessions = checks
			.listing("google_meet/sessions", |page| {
				let meet = meet.clone();
				Box::pin(
					async move { meet.sessions(held, "p-robin", page).await },
				)
			})
			.await?;
		sessions.len().xpect_eq(3);
		let recordings = checks
			.listing("google_meet/recordings", |page| {
				let meet = meet.clone();
				Box::pin(async move {
					meet.files(MeetFileKind::Recording, held, page).await
				})
			})
			.await?;
		recordings
			.iter()
			.map(|one| (one.state, one.file.as_deref()))
			.collect::<Vec<_>>()
			.xpect_eq(vec![
				(MeetFileState::Ready, Some("1RecordingOfTheCall")),
				(MeetFileState::Ended, None),
				(MeetFileState::Started, None),
				(MeetFileState::Unknown, None),
			]);
		OK
	})
	.await;
}

/// What is beneath a call or a person there is none of is not found, though the
/// list Google answers may only be empty.
#[beet::test]
async fn tells_nothing_from_nobody() {
	with_scene(&GoogleMeetMock::new(), "", |scene| async move {
		let meet = scene.own::<GoogleMeetClient>().await?;
		let held = GoogleMeetMock::HELD;
		// a call with none of them
		let none = meet.participants("conf-first", None).await?;
		none.items.len().xpect_eq(0);
		let none = meet.sessions(held, "p-ann", None).await?;
		none.items.len().xpect_eq(0);
		// and no such call, person, or words
		for failure in [
			failed(meet.participants("conf-nobody", None).await),
			failed(meet.sessions(held, "p-nobody", None).await),
			failed(meet.transcript(held, "t-nobody", None).await),
			failed(meet.files(MeetFileKind::Notes, "conf-nobody", None).await),
			failed(meet.space(&space("noSuchSpace")).await),
		] {
			failure.kind.xpect_eq(ApiFailureKind::NotFound);
		}
		OK
	})
	.await;
}

/// By the space's id or code and within a time, the end of which is left out.
#[beet::test]
async fn finds_calls_by_time_and_space() {
	let tag = GoogleMeetMock::TAG;
	with_scene(&GoogleMeetMock::new(), tag, |scene| async move {
		let found = |params: &'static [(&'static str, &'static str)]| {
			let scene = &scene;
			async move {
				let mut found = Vec::new();
				let mut page = None::<String>;
				loop {
					let mut request = Request::get("google_meet/conferences");
					for (name, value) in params {
						request = request.with_param(name, value);
					}
					if let Some(page) = &page {
						request = request.with_param("page", page);
					}
					let answer = ask(scene, request).await?;
					for item in answer["items"].as_array().unwrap() {
						found.push(item["id"].as_str().unwrap().to_string());
					}
					page = answer["next"].as_str().map(ToString::to_string);
					if page.is_none() {
						return found.xok::<BevyError>();
					}
				}
			}
		};
		found(&[
			("since", "2026-03-02T09:00:00Z"),
			("until", "2026-03-04T09:00:00Z"),
		])
		.await?
		.xpect_eq(vec!["conf-held", "conf-second"]);
		found(&[("space", "ABC-mnop-xyz"), ("since", "2026-03-04")])
			.await?
			.xpect_eq(vec!["conf-now", "conf-third"]);
		found(&[("space", "jQCFfuBOdN5z")]).await?.len().xpect_eq(5);
		found(&[("space", "kRDGgvCPeO6a")]).await?.len().xpect_eq(0);
		// what would end the quotes it is put in
		found(&[("space", r#"a" OR "b"#)]).await.xpect_err();
		OK
	})
	.await;
}

/// The routes, what each says of a call, and what Google tells its owner alone.
#[beet::test]
async fn answers_as_routes() {
	let tag = GoogleMeetMock::TAG;
	with_scene(&GoogleMeetMock::new(), tag, |scene| async move {
		let get = |path: &'static str| ask(&scene, Request::get(path));
		// by its code, however it is typed, the same space as by its id
		let space = get("google_meet/space/ABC-Mnop-xyz").await?;
		space["id"].xpect_eq(json!("jQCFfuBOdN5z"));
		space["access"].xpect_eq(json!("trusted"));
		space["conference"].xpect_eq(json!("conf-now"));
		space["url"].xpect_eq(json!("https://meet.google.com/abc-mnop-xyz"));
		space["phones"][0]["pin"].xpect_eq(json!("19707127300"));
		let others = get("google_meet/space/kRDGgvCPeO6a").await?;
		others["access"].xpect_eq(Json::Null);
		others["conference"].xpect_eq(Json::Null);
		for (path, id) in [
			("google_meet/participants/conf-held", "p-ann"),
			("google_meet/sessions/conf-held/p-robin", "s-3"),
			("google_meet/recordings/conf-held", "r-1"),
			("google_meet/transcripts/conf-held", "t-1"),
			("google_meet/transcript/conf-held/t-1", "e-1"),
			("google_meet/notes/conf-held", "n-1"),
		] {
			get(path).await?["items"][0]["id"].xpect_eq(json!(id));
		}
		get("google_meet/notes/conf-held").await?["items"][0]["file"]
			.xpect_eq(json!("1NotesOfTheCall"));
		OK
	})
	.await;
}

#[beet::test(timeout_ms = 60_000)]
async fn makes_a_space_once() {
	let mock = GoogleMeetMock::new();
	let google = mock.clone();
	with_scene(&mock, "", |scene| async move {
		let meet = scene.own::<GoogleMeetClient>().await?;
		let receipts =
			CallReceipts::new(scene.tables().await?, GoogleMeet::ID, "office");
		// no space has a name to tell it by, so those made since an act was
		// first asked for are counted
		let before = Mutex::new(HashMap::<usize, usize>::default());
		ContractChecks::new(&scene.mock)
			.act(
				"google_meet/create-space",
				false,
				|act, token| {
					let count = google.state().spaces.len();
					before.lock().unwrap().entry(act).or_insert(count);
					let access = Some(MeetAccess::Restricted);
					meet.create_space(&receipts, access, token)
				},
				|act| {
					let before = before.lock().unwrap()[&act];
					let made = google.state().spaces.len() - before;
					Box::pin(async move { made.xok() })
				},
			)
			.await?;
		// asked for again, it is read as it is then
		let token = || CallToken::new("the pottery's");
		let made = meet.create_space(&receipts, None, token()).await?;
		made.access.xpect_eq(Some(MeetAccess::Open));
		meet.create_space(&receipts, None, token())
			.await?
			.xpect_eq(made);
		OK
	})
	.await;
}

/// A space that lets in more than was asked for is no success, and says which
/// it is.
#[beet::test]
async fn a_space_too_open_is_told() {
	let meet = |answer: Json| {
		let api = ApiClient::new(
			"google_meet",
			Url::parse(GoogleMeetClient::BASE).unwrap(),
			Arc::new(NoAuth),
			GoogleReader,
		)
		.with_transport(Arc::new(move |_| {
			let answer = answer.clone();
			Box::pin(async move { Response::with_json(&answer) })
		}));
		async move {
			GoogleMeetClient::make_space(&api, Some(MeetAccess::Restricted))
				.await
		}
	};
	for config in [json!({"accessType": "OPEN"}), Json::Null] {
		let failure = failed(
			meet(json!({"name": "spaces/made", "config": config})).await,
		);
		failure.kind.xpect_eq(ApiFailureKind::OutcomeUnknown);
		failure.message.as_str().xpect_contains("`made`");
	}
	meet(json!({
		"name": "spaces/made", "config": {"accessType": "RESTRICTED"},
	}))
	.await
	.unwrap()
	.id
	.as_str()
	.xpect_eq("made");
}

#[beet::test(timeout_ms = 60_000)]
async fn ends_a_call() {
	let mock = GoogleMeetMock::new();
	let google = mock.clone();
	with_scene(&mock, "", |scene| async move {
		let meet = scene.own::<GoogleMeetClient>().await?;
		// 1. by its code, which Google itself takes no end by
		let ended = meet.end_conference(&space("abc-mnop-xyz")).await?;
		ended.conference.as_deref().xpect_eq(Some("conf-now"));
		ended.space.as_str().xpect_eq("jQCFfuBOdN5z");
		// 2. nothing on is no failure, and nothing is asked
		let ended = meet.end_conference(&space("jQCFfuBOdN5z")).await?;
		ended.conference.xpect_none();
		google.state().ended.len().xpect_eq(1);
		// 3. where Google does not tell whether one is on, which it tells
		// those in it as well as its owner
		let failure = failed(meet.end_conference(&space("kRDGgvCPeO6a")).await);
		failure.kind.xpect_eq(ApiFailureKind::Forbidden);
		failure
			.message
			.as_str()
			.xpect_contains("its owner and those in it");
		// 4. however its replies are spoiled
		let begin = |act: usize| {
			google.state().spaces[0]["activeConference"] = json!({
				"conferenceRecord": format!("conferenceRecords/act-{act}"),
			});
		};
		ContractChecks::new(&scene.mock)
			.settles(
				"google_meet/end-conference",
				|act| {
					begin(act);
					Box::pin(async { OK })
				},
				|_| {
					let meet = meet.clone();
					Box::pin(async move {
						meet.end_conference(&space("jQCFfuBOdN5z")).await
					})
				},
				|_| {
					let is_over = google.state().spaces[0]
						.get("activeConference")
						.is_none();
					Box::pin(async move { is_over.xok() })
				},
			)
			.await
	})
	.await;
}

/// Ending a call is a write, of which Google allows far fewer than reads
/// (<https://developers.google.com/workspace/meet/api/guides/limits>).
#[beet::test]
async fn ends_a_call_as_a_write() {
	with_scene(&GoogleMeetMock::new(), "", |scene| async move {
		let mut meet = scene.own::<GoogleMeetClient>().await?;
		let written = Arc::new(Mutex::new(0));
		let count = written.clone();
		meet.writes = meet.writes.with_transport(Arc::new(move |_| {
			*count.lock().unwrap() += 1;
			Box::pin(async { Response::with_json(&json!({})) })
		}));
		meet.end_conference(&space("jQCFfuBOdN5z")).await?;
		(*written.lock().unwrap()).xpect_eq(1);
		OK
	})
	.await;
}

/// What whoever is asked to consent is told.
#[beet::test]
async fn shows_what_it_would_do() {
	with_scene(&GoogleMeetMock::new(), "", |scene| async move {
		let tag = scene
			.world()
			.with_state::<Query<Entity, With<GoogleMeetClient>>, _>(|query| {
				query.iter().next()
			})
			.await
			.unwrap();
		let tag = scene.world().entity(tag);
		let make = |body: Json| {
			let request = Request::post("make").with_json_body(&body).unwrap();
			tag.call_detached(
				GoogleMeetCreateSpace::describe.into_action(),
				request,
			)
		};
		// an access type says who joins without knocking, anybody else with
		// the link being able to ask
		make(json!({"access": "open"})).await?.xpect_eq(
			"a meeting of `office`, which anybody with its link may join \
			 without knocking",
		);
		make(json!({"access": "restricted"})).await?.xpect_eq(
			"a meeting of `office`, which only whoever is invited may join \
			 without knocking",
		);
		make(json!({})).await?.xpect_eq(
			"a meeting of `office`, which whoever its own settings name may \
			 join without knocking",
		);
		let end = |space: &str| {
			tag.call_detached(
				GoogleMeetEndConference::describe.into_action(),
				Request::post(format!("end?space={space}")),
			)
		};
		end("jQCFfuBOdN5z").await?.xpect_eq(
			"the call now on at `abc-mnop-xyz`, begun 2026-03-05T09:00:00Z, \
			 for everybody in it",
		);
		OK
	})
	.await;
}

/// A call is told once it is over, the one that is on when it ends.
#[beet::test(timeout_ms = 30_000)]
async fn its_feed_conforms() {
	let tag = r#"watch=["conferences"]"#;
	with_scene(&GoogleMeetMock::new(), tag, |scene| async move {
		let feed = scene.feed("conferences").await?;
		ChangeChecks::new(&scene.mock).feed(&feed).await?;
		let before = feed.pass().await?.landed;
		scene.mock.happen(MockEvent::Changes {
			resource: "conferences".into(),
		});
		feed.pass().await?.landed.xpect_eq(before + 1);
		OK
	})
	.await;
}

/// A sign in that may only see what this app made would leave the rest out of
/// a list and never say so.
#[beet::test]
fn reads_need_the_scope_that_sees_all() {
	// what is asked of a grant that has only the one
	let created = ScopeSet::parse(
		"https://www.googleapis.com/auth/meetings.space.created",
	);
	for need in GoogleMeet::scopes() {
		let acts = ["google_meet/create-space", "google_meet/end-conference"];
		need.is_met(&created).xpect_eq(acts.contains(&need.used_by));
	}
}
