//! What Zoom does beside its calendars: the meetings held, what was recorded of
//! them, and a meeting to come.
use crate::client::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// The meetings the user hosts within a time, those that repeat at no fixed
/// time left out.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn ZoomMeetings(
	/// Held after this, ie `2026-12-24` or `2026-12-24T09:00:00+11:00`.
	#[param]
	since: PrecisionDate,
	/// Begun before this.
	#[param]
	until: PrecisionDate,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let during = TimeRange::new(since.timestamp()?, until.timestamp()?)?;
	let meetings = ProductMount::own_of::<ZoomClient>(&cx.caller)
		.await?
		.meetings(during, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &meetings)
}

/// The meetings within a time that were recorded to Zoom's cloud, each with
/// where its recording is seen.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn ZoomRecordings(
	/// Held after this, ie `2026-12-24` or `2026-12-24T09:00:00+11:00`.
	#[param]
	since: PrecisionDate,
	/// Begun before this.
	#[param]
	until: PrecisionDate,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let during = TimeRange::new(since.timestamp()?, until.timestamp()?)?;
	let recordings = ProductMount::own_of::<ZoomClient>(&cx.caller)
		.await?
		.recordings(during, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &recordings)
}

/// Schedule a meeting for the user to host at a time to come, answering how to
/// join it. Nobody is told of it.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn ZoomCreateMeeting(
	cx: ActionContext<ZoomCreateMeetingInput>,
) -> Result<MediaBytes> {
	let client = ProductMount::own_of::<ZoomClient>(&cx.caller).await?;
	let receipts = CallReceipts::nearest(
		cx.caller.clone(),
		Zoom::ID,
		client.account.name(),
	);
	let ZoomCreateMeetingInput { title, span, token } = cx.input;
	let meeting = client
		.create_meeting(
			&receipts,
			title,
			span,
			token.map_or_else(CallToken::mint, CallToken::new),
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &meeting)
}

/// What [`ZoomCreateMeeting`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ZoomCreateMeetingInput {
	pub title: String,
	/// Whole minutes, a day at most, beginning after now.
	pub span: TimeSpan,
	/// Names this act, so asking again schedules one meeting. Minted where left
	/// out.
	#[serde(default)]
	pub token: Option<SmolStr>,
}

/// A meeting, or what was recorded of one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ZoomMeeting {
	/// The meeting's number, or the `uuid` of the one time it was held where it
	/// is of a recording.
	pub id: SmolStr,
	pub title: String,
	pub during: TimeRange,
	/// Where to join it, or see its recording.
	pub url: Option<Url>,
}

impl ZoomCreateMeeting {
	/// What a call would schedule, for whoever is asked to consent to it.
	pub(crate) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let ZoomCreateMeetingInput { title, span, .. } =
			cx.input.body.into_json().await?;
		let client = ProductMount::own_of::<ZoomClient>(&cx.caller).await?;
		format!(
			"the meeting `{title}` from {} to {}, hosted by {}",
			span.start.format_rfc3339()?,
			span.end.format_rfc3339()?,
			client.account.name()
		)
		.xok()
	}
}

impl WireMeeting {
	/// `None` for one at no fixed time.
	fn during(&self) -> Result<Option<TimeRange>> {
		let Some(start) =
			self.start_time.as_deref().filter(|start| !start.is_empty())
		else {
			return None.xok();
		};
		let since = Timestamp::parse_rfc3339(start)
			.ok_or_else(|| bevyhow!("Zoom gives a time that is not one"))?;
		let until = since + Duration::from_secs(u64::from(self.duration) * 60);
		TimeRange { since, until }.xsome().xok()
	}

	fn parse_url(url: Option<&SmolStr>) -> Option<Url> {
		Url::parse(url?.as_str()).ok()
	}
}

impl ZoomClient {
	/// The most a page may hold.
	const MOST: &'static str = "300";
	/// The longest a meeting may be, so one that has begun is listed too.
	const LONGEST_DAYS: i64 = 1;
	/// The days of recordings asked for at once, "the maximum range can be a
	/// month".
	const WINDOW: i64 = 28;

	/// The meetings the user hosts that touch `during`
	/// ([List meetings](https://developers.zoom.us/docs/api/meetings/#tag/meetings/GET/users/{userId}/meetings)).
	pub async fn meetings(
		&self,
		during: TimeRange,
		page: Option<PageCursor>,
	) -> Result<Paged<ZoomMeeting>> {
		let first = Date::from(during.since)
			.add_days(-Self::LONGEST_DAYS)
			.to_string();
		let mut request = Request::get("users/me/meetings")
			.with_param("type", "scheduled")
			.with_param("from", &first)
			.with_param("to", &Date::from(during.until).to_string())
			.with_param("timezone", "UTC")
			.with_param("page_size", Self::MOST);
		if let Some(page) = &page {
			request = request.with_param("next_page_token", page.as_str());
		}
		let found = self
			.send::<WireMeetings>("list meetings", request, Resend::Safe)
			.await?;
		let next = found.next().map(PageCursor::new);
		let read = |meeting: &WireMeeting| {
			let url = WireMeeting::parse_url(meeting.join_url.as_ref());
			(meeting.id.to_string().into(), url)
		};
		Paged {
			items: Self::within(during, found.meetings, read)?,
			next,
		}
		.xok()
	}

	/// The meetings that touch `during` and were recorded to the cloud
	/// ([List all recordings](https://developers.zoom.us/docs/api/meetings/#tag/cloud-recording/GET/users/{userId}/recordings)).
	///
	/// Zoom gives a month of them at a time, so a page names the day it asks
	/// from beside Zoom's own token, and one may be empty with more to come.
	pub async fn recordings(
		&self,
		during: TimeRange,
		page: Option<PageCursor>,
	) -> Result<Paged<ZoomMeeting>> {
		// 1. the days asked for
		let end = Date::from(during.until);
		let (first, token) = match page.as_ref().map(PageCursor::as_str) {
			Some(page) => {
				let (first, token) = page.split_once('/').unwrap_or((page, ""));
				(Date::parse(first)?, token)
			}
			None => {
				(Date::from(during.since).add_days(-Self::LONGEST_DAYS), "")
			}
		};
		let last = first.add_days(Self::WINDOW - 1).min(end);
		// 2. a page of them
		let mut request = Request::get("users/me/recordings")
			.with_param("from", &first.to_string())
			.with_param("to", &last.to_string())
			// else the notes of My Notes are listed among them
			.with_param("recording_source_type", "cloud_recording_only")
			.with_param("page_size", Self::MOST);
		if !token.is_empty() {
			request = request.with_param("next_page_token", token);
		}
		let found = self
			.send::<WireMeetings>("list recordings", request, Resend::Safe)
			.await?;
		// 3. then the rest of these days, else the days after them
		let next = match found.next() {
			Some(token) => Some(format!("{first}/{token}")),
			None if last < end => Some(last.add_days(1).to_string()),
			None => None,
		};
		let read = |meeting: &WireMeeting| {
			let id = meeting
				.uuid
				.clone()
				.unwrap_or_else(|| meeting.id.to_string().into());
			(id, WireMeeting::parse_url(meeting.share_url.as_ref()))
		};
		Paged {
			items: Self::within(during, found.meetings, read)?,
			next: next.map(PageCursor::new),
		}
		.xok()
	}

	/// Those of `meetings` that touch `during`, `read` giving the id and
	/// address of each.
	fn within(
		during: TimeRange,
		meetings: Vec<WireMeeting>,
		read: impl Fn(&WireMeeting) -> (SmolStr, Option<Url>),
	) -> Result<Vec<ZoomMeeting>> {
		let mut found = Vec::new();
		for meeting in meetings {
			let Some(held) = meeting.during()? else {
				continue;
			};
			let touches = held.since < during.until
				&& (held.until > during.since || held.since >= during.since);
			if touches {
				let (id, url) = read(&meeting);
				found.push(ZoomMeeting {
					id,
					title: meeting.topic,
					during: held,
					url,
				});
			}
		}
		found.xok()
	}

	/// Schedule a meeting, once for each `token`
	/// ([Create a meeting](https://developers.zoom.us/docs/api/meetings/#tag/meetings/POST/users/{userId}/meetings)).
	///
	/// Zoom names no key a request may carry. The meetings alike there were
	/// before are known, so where a reply is lost the only new one is it.
	///
	/// # Errors
	/// Errors where `span` has begun or is not of whole minutes up to a day,
	/// and with [`ApiFailureKind::OutcomeUnknown`] where no reply came and the
	/// meetings do not tell.
	pub fn create_meeting(
		&self,
		receipts: &CallReceipts,
		title: String,
		span: TimeSpan,
		token: CallToken,
	) -> Reply<ZoomMeeting> {
		let client = self.clone();
		// Zoom counts in whole seconds
		let secs = |time: ZonedTime| {
			ZonedTime::new(Timestamp::from_secs(time.at.secs()), time.zone)
		};
		let span = TimeSpan {
			start: secs(span.start),
			end: secs(span.end),
		};
		let during = span.range();
		let arguments = (title.clone(), span.clone());
		let known = title.clone();
		CallReceipts::once(
			Some(receipts),
			"zoom/create-meeting",
			token,
			arguments,
			move |_| {
				Box::pin(async move { client.schedule(title, span).await })
			},
			|made| {
				let url = made.url.as_ref().map(Url::to_string);
				vec![made.id.clone(), url.unwrap_or_default().into()]
			},
			move |made| {
				Box::pin(async move {
					let [id, url] = made.as_slice() else {
						bevybail!("its receipt names no meeting");
					};
					ZoomMeeting {
						id: id.clone(),
						title: known,
						during,
						url: WireMeeting::parse_url(Some(url)),
					}
					.xok()
				})
			},
		)
	}

	async fn schedule(
		&self,
		title: String,
		span: TimeSpan,
	) -> Result<ZoomMeeting> {
		// 1. a time and a length Zoom takes
		let during = span.range();
		let millis = during.until.millis() - during.since.millis();
		let minutes = millis / 60_000;
		if millis % 60_000 != 0 || !(1..=24 * 60).contains(&minutes) {
			bevybail!(
				"a meeting lasts whole minutes, one at least and a day at most"
			);
		}
		// one said to start in the past is made to start now instead
		if during.since < Timestamp::now() {
			bevybail!("a meeting is scheduled for a time to come");
		}
		// 2. those there are already
		let before = self.alike(&title, during).await?;
		// 3. one more
		let request =
			Request::post("users/me/meetings").with_json_body(&json!({
				"topic": title,
				"type": 2,
				"start_time": during.since.format_iso8601_secs(),
				"duration": minutes,
				"timezone": span.start.zone.to_string(),
				// else those who may schedule for the user are emailed
				"settings": { "email_notification": false },
			}))?;
		let created = self
			.send::<WireMeeting>("create meeting", request, Resend::Once {
				look: "look in `zoom/meetings` at its time",
			})
			.await;
		match created {
			Ok(created) => ZoomMeeting {
				id: created.id.to_string().into(),
				title,
				during,
				url: WireMeeting::parse_url(created.join_url.as_ref()),
			}
			.xok(),
			// 4. or found where its reply was lost, the error standing where
			// that tells nothing
			Err(err) if Self::is(&err, ApiFailureKind::OutcomeUnknown) => {
				let mut new = self
					.alike(&title, during)
					.await
					.unwrap_or_default()
					.into_iter()
					.filter(|one| before.iter().all(|old| old.id != one.id));
				match (new.next(), new.next()) {
					(Some(found), None) => found.xok(),
					_ => Err(err),
				}
			}
			Err(err) => Err(err),
		}
	}

	/// The user's meetings of that title and time.
	async fn alike(
		&self,
		title: &str,
		during: TimeRange,
	) -> Result<Vec<ZoomMeeting>> {
		let mut alike = Vec::new();
		let mut page = None;
		loop {
			let found = self.meetings(during, page).await?;
			alike.extend(
				found
					.items
					.into_iter()
					.filter(|one| one.title == title && one.during == during),
			);
			page = found.next;
			if page.is_none() {
				return alike.xok();
			}
		}
	}
}
