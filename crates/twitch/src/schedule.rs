//! The streams a channel has to come.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// The streams a channel has to come, the first first. One that recurs is in it
/// every week, for years.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TwitchGetSchedule(
	/// What its address ends with, ie `beetmania`, the account's own by
	/// default.
	#[param]
	channel: Option<SmolStr>,
	/// Those that end after this, ie `2027-01-09` or
	/// `2027-01-09T19:00:00+11:00`, now by default.
	#[param]
	since: Option<PrecisionDate>,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let channel = channel.as_deref().map(TwitchLogin::parse).transpose()?;
	let since = since.map(|since| since.timestamp()).transpose()?;
	let schedule = ProductMount::own_of::<TwitchClient>(&cx.caller)
		.await?
		.schedule(channel.as_ref(), since, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &schedule)
}

/// Say on the user's own channel that there will be a stream.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TwitchScheduleStream(
	#[param] title: String,
	/// When it starts, ie `2027-01-09T19:00:00+11:00`. Of one every week only
	/// the weekday and time count: Twitch starts it the next time they come.
	#[param]
	start: SmolStr,
	/// Where that time is kept through summer and winter, ie
	/// `Australia/Sydney`.
	#[param]
	zone: SmolStr,
	/// How long it is, ie `2h`, from thirty minutes to twenty three hours.
	#[param]
	length: Duration,
	/// Have only this one, which Twitch lets partners and affiliates alone. It
	/// is every week by default.
	#[param]
	once: bool,
	/// Its category, by its whole name.
	#[param]
	category: Option<SmolStr>,
	/// Names this act, so asking again adds it once. Minted where left out.
	#[param]
	token: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let client = ProductMount::own_of::<TwitchClient>(&cx.caller).await?;
	let scheduled = client
		.schedule_stream(
			&client.receipts(&cx.caller),
			TwitchNewSegment {
				title,
				start: TwitchSegment::start(&start)?,
				zone: TimeZoneId::parse(&zone)?,
				length,
				is_weekly: !once,
				category,
			},
			token.map_or_else(CallToken::mint, CallToken::new),
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &scheduled)
}

/// Change a stream to come. A change to one that recurs is to every week of it.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TwitchRescheduleStream(
	/// Its `id`, as `twitch/schedule` has it.
	#[param]
	stream: SmolStr,
	#[param] title: Option<String>,
	/// When it starts, which only that of one by itself can change, by a partner
	/// or an affiliate.
	#[param]
	start: Option<SmolStr>,
	/// Where its time is kept through summer and winter, ie `Australia/Sydney`.
	#[param]
	zone: Option<SmolStr>,
	/// How long it is, ie `2h`.
	#[param]
	length: Option<Duration>,
	/// Its category, by its whole name, or empty for none.
	#[param]
	category: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let update = TwitchSegmentUpdate {
		title,
		start: start.as_deref().map(TwitchSegment::start).transpose()?,
		zone: zone.as_deref().map(TimeZoneId::parse).transpose()?,
		length,
		category,
	};
	let changed = ProductMount::own_of::<TwitchClient>(&cx.caller)
		.await?
		.reschedule_stream(&stream, update)
		.await?;
	MediaBytes::serialize(MediaType::Json, &changed)
}

/// Say that one stream to come will not be, any other week of it staying.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TwitchCancelStream(
	/// Its `id`, as `twitch/schedule` has it. Of one that recurs, the next there
	/// is.
	#[param]
	stream: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let canceled = ProductMount::own_of::<TwitchClient>(&cx.caller)
		.await?
		.cancel_stream(&stream)
		.await?;
	MediaBytes::serialize(MediaType::Json, &canceled)
}

/// Take a stream off the schedule for good, every week of one that recurs.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TwitchUnscheduleStream(
	/// Its `id`, as `twitch/schedule` has it.
	#[param]
	stream: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	ProductMount::own_of::<TwitchClient>(&cx.caller)
		.await?
		.unschedule_stream(&stream)
		.await?;
	MediaBytes::serialize(MediaType::Json, &())
}

/// One stream to come, or one week of one that recurs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TwitchSegment {
	/// Of this week alone, for one that recurs.
	pub id: SmolStr,
	#[serde(with = "beet::prelude::timestamp_iso8601")]
	pub start: Timestamp,
	/// `None` for one said to have no length.
	#[serde(default, with = "beet::prelude::timestamp_iso8601::option")]
	pub end: Option<Timestamp>,
	pub title: String,
	pub category: Option<TwitchCategory>,
	pub is_weekly: bool,
	/// Whether it was said not to be after all.
	pub is_canceled: bool,
	/// Whether it starts while the channel is on vacation, and so not
	/// streaming, which takes nothing off the schedule.
	pub in_vacation: bool,
}

/// A stream to add to a schedule.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TwitchNewSegment {
	pub title: String,
	pub start: Timestamp,
	pub zone: TimeZoneId,
	pub length: Duration,
	pub is_weekly: bool,
	/// By its whole name.
	pub category: Option<SmolStr>,
}

/// What to change of a stream to come, `None` staying as it is.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct TwitchSegmentUpdate {
	pub title: Option<String>,
	pub start: Option<Timestamp>,
	pub zone: Option<TimeZoneId>,
	pub length: Option<Duration>,
	/// Empty for none.
	pub category: Option<SmolStr>,
}

/// <https://dev.twitch.tv/docs/api/reference/schedule#get-channel-stream-schedule>
#[derive(Deserialize)]
struct WireSchedule {
	data: WireSegments,
	#[serde(default)]
	pagination: WirePagination,
}

#[derive(Deserialize)]
struct WireSegments {
	/// `null` for ids that name none, as is assumed.
	segments: Option<Vec<WireSegment>>,
	/// `null` where vacation mode is off.
	#[serde(default)]
	vacation: Option<WireVacation>,
}

#[derive(Deserialize)]
struct WireVacation {
	#[serde(with = "beet::prelude::timestamp_iso8601")]
	start_time: Timestamp,
	#[serde(with = "beet::prelude::timestamp_iso8601")]
	end_time: Timestamp,
}

#[derive(Deserialize)]
struct WireSegment {
	id: SmolStr,
	#[serde(with = "beet::prelude::timestamp_iso8601")]
	start_time: Timestamp,
	#[serde(default, deserialize_with = "wire_time")]
	end_time: Option<Timestamp>,
	title: String,
	category: Option<TwitchCategory>,
	is_recurring: bool,
	/// The time a canceled one ends.
	canceled_until: Option<SmolStr>,
}

impl From<WireSegment> for TwitchSegment {
	fn from(segment: WireSegment) -> Self {
		Self {
			id: segment.id,
			start: segment.start_time,
			end: segment.end_time,
			title: segment.title,
			category: segment.category,
			is_weekly: segment.is_recurring,
			is_canceled: segment.canceled_until.is_some(),
			// the schedule's to say, not the segment's
			in_vacation: false,
		}
	}
}

impl WireSchedule {
	fn paged(self) -> Paged<TwitchSegment> {
		let vacation = self.data.vacation;
		WireList {
			data: self.data.segments.unwrap_or_default(),
			pagination: self.pagination,
			total: None,
		}
		.paged()
		.map(|segment| {
			let mut segment = TwitchSegment::from(segment);
			segment.in_vacation = vacation.as_ref().is_some_and(|away| {
				(away.start_time..=away.end_time).contains(&segment.start)
			});
			segment
		})
	}
}

impl TwitchSegment {
	/// How long each may be, by
	/// [Create Channel Stream Schedule Segment](https://dev.twitch.tv/docs/api/reference/schedule#create-channel-stream-schedule-segment).
	const SHORTEST: Duration = Duration::from_secs(30 * 60);
	const LONGEST: Duration = Duration::from_secs(1380 * 60);

	fn start(text: &str) -> Result<Timestamp> {
		Timestamp::parse_rfc3339(text).ok_or_else(|| {
			bevyhow!(
				"`{text}` is no time with its offset, ie \
				 `2027-01-09T19:00:00+11:00`"
			)
		})
	}

	/// `length` in minutes, as Twitch takes it.
	fn minutes(length: Duration) -> Result<u64> {
		if length < Self::SHORTEST
			|| length > Self::LONGEST
			|| !length.as_secs().is_multiple_of(60)
		{
			bevybail!(
				"a stream to come is of 30 minutes to 23 hours, in whole \
				 minutes"
			);
		}
		(length.as_secs() / 60).xok()
	}

	/// Whether no week of it comes before this one, `false` where that is not
	/// sure.
	///
	/// A week is left an hour short, for one that summer time begins in.
	fn is_next(&self, now: Timestamp) -> bool {
		const WEEK: Duration = Duration::from_secs((7 * 24 - 1) * 60 * 60);
		self.start > now && self.start < now + WEEK
	}
}

/// The lines shown to whoever is asked to consent.
impl TwitchClient {
	pub(crate) async fn describe_schedule_stream(
		cx: ActionContext<Request>,
	) -> Result<String> {
		let argument = |name: &str| Verb::argument(&cx.input, name);
		let start = TwitchSegment::start(&argument("start")?)?;
		let start = start.format_iso8601_mins();
		// Twitch starts one every week the next time its weekday comes
		let when = match Self::is_asked(&cx.input, "once") {
			true => format!("at {start}"),
			false => format!(
				"every week on the weekday and time of {start}, from the next \
				 there is"
			),
		};
		format!(
			"a stream called `{}` {when}, on the schedule of `{}`",
			argument("title")?,
			ProductMount::own_of::<Self>(&cx.caller)
				.await?
				.me()
				.await?
				.login
		)
		.xok()
	}

	/// The stream to come a call would change.
	pub(crate) async fn describe_segment(
		cx: ActionContext<Request>,
	) -> Result<String> {
		let segment = ProductMount::own_of::<Self>(&cx.caller)
			.await?
			.segment(&Verb::argument(&cx.input, "stream")?)
			.await?;
		format!(
			"the stream to come `{}` of {}{}",
			segment.title,
			segment.start.format_iso8601_mins(),
			match segment.is_weekly {
				true => ", which recurs every week",
				false => "",
			}
		)
		.xok()
	}

	/// The same, of a call that is to every week.
	pub(crate) async fn describe_series(
		cx: ActionContext<Request>,
	) -> Result<String> {
		let segment = ProductMount::own_of::<Self>(&cx.caller)
			.await?
			.segment(&Verb::argument(&cx.input, "stream")?)
			.await?;
		let start = segment.start.format_iso8601_mins();
		match segment.is_weekly {
			true => format!(
				"every week of the stream to come `{}`, that of {start} among \
				 them",
				segment.title
			),
			false => {
				format!("the stream to come `{}` of {start}", segment.title)
			}
		}
		.xok()
	}

	/// Whether a call says yes to `name`.
	pub(crate) fn is_asked(call: &Request, name: &str) -> bool {
		match call.params().last(name) {
			Some(ParamInput::Bare) => true,
			Some(ParamInput::Text(text) | ParamInput::Json(text)) => {
				!["false", "null"].contains(&text.trim())
			}
			Some(ParamInput::Remove) | None => false,
		}
	}
}

impl TwitchClient {
	/// A page of what a channel has to come that ends after `since`, now for
	/// `None`, and nothing of one with no schedule
	/// ([Get Channel Stream Schedule](https://dev.twitch.tv/docs/api/reference/schedule#get-channel-stream-schedule)).
	pub async fn schedule(
		&self,
		channel: Option<&TwitchLogin>,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Result<Paged<TwitchSegment>> {
		let mut request = Request::get("schedule")
			.with_param("broadcaster_id", &self.channel_id(channel).await?);
		if let Some(since) = since {
			request =
				request.with_param("start_time", &since.format_iso8601_secs());
		}
		// "The minimum page size is 1 item per page and the maximum is 25"
		let request = Self::paged(request, "25", page.as_ref());
		match self.segments(request).await {
			Ok(found) => found.xok(),
			// "The broadcaster has not created a streaming schedule", or it
			// "doesn't contain any broadcast segments"
			Err(err) if Self::kind(&err) == Some(ApiFailureKind::NotFound) => {
				Paged::whole(Vec::new()).xok()
			}
			Err(err) => Err(err),
		}
	}

	/// ([Get Channel Stream Schedule](https://dev.twitch.tv/docs/api/reference/schedule#get-channel-stream-schedule))
	async fn segments(&self, request: Request) -> Result<Paged<TwitchSegment>> {
		self.request("get schedule", request, Resend::Safe)
			.await?
			.json::<WireSchedule>()?
			.paged()
			.xok()
	}

	/// The stream to come of the user's own that `id` names.
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::NotFound`] where there is none.
	pub async fn segment(&self, id: &str) -> Result<TwitchSegment> {
		let request = Request::get("schedule")
			.with_param("broadcaster_id", &self.me().await?.id)
			.with_param("id", id);
		self.segments(request)
			.await?
			.items
			.into_iter()
			.find(|segment| segment.id == id)
			.ok_or_else(|| {
				self.error(
					"get schedule",
					ApiFailureKind::NotFound,
					"the channel has no such stream to come",
				)
			})
	}

	/// Add a stream to the user's own schedule
	/// ([Create Channel Stream Schedule Segment](https://dev.twitch.tv/docs/api/reference/schedule#create-channel-stream-schedule-segment)).
	pub fn schedule_stream(
		&self,
		receipts: &CallReceipts,
		segment: TwitchNewSegment,
		token: CallToken,
	) -> Reply<TwitchSegment> {
		let (client, again) = (self.clone(), self.clone());
		let arguments = segment.clone();
		CallReceipts::once(
			Some(receipts),
			"twitch/schedule-stream",
			token,
			arguments,
			move |_| {
				Box::pin(async move {
					Self::check_title(&segment.title)?;
					// each said, recurring being by default what partners and
					// affiliates alone may ask
					let mut body = json!({
						"title": segment.title,
						"start_time": segment.start.format_iso8601_secs(),
						"timezone": segment.zone.as_str(),
						"duration": TwitchSegment::minutes(segment.length)?,
						"is_recurring": segment.is_weekly,
					});
					if let Some(category) = &segment.category {
						let category = client.category(category).await?;
						body["category_id"] = category.id.as_str().into();
					}
					client
						.change_segment(
							"schedule stream",
							Request::post("schedule/segment"),
							Some(body),
							Resend::Once {
								look: "look for it in `twitch/schedule`",
							},
						)
						.await
				})
			},
			|made| vec![made.id.clone()],
			move |made| {
				Box::pin(async move {
					let [id] = made.as_slice() else {
						bevybail!("its receipt names no stream to come");
					};
					again.segment(id).await
				})
			},
		)
	}

	/// ([Update Channel Stream Schedule Segment](https://dev.twitch.tv/docs/api/reference/schedule#update-channel-stream-schedule-segment))
	///
	/// # Errors
	/// Errors where nothing is changed, or the time of one that recurs is.
	pub async fn reschedule_stream(
		&self,
		id: &str,
		update: TwitchSegmentUpdate,
	) -> Result<TwitchSegment> {
		// 1. what to change
		if update == TwitchSegmentUpdate::default() {
			bevybail!("say what to change of the stream to come");
		}
		let mut body = json!({});
		if let Some(title) = update.title {
			Self::check_title(&title)?;
			body["title"] = title.into();
		}
		if let Some(length) = update.length {
			body["duration"] = TwitchSegment::minutes(length)?.into();
		}
		if let Some(zone) = &update.zone {
			body["timezone"] = zone.as_str().into();
		}
		if let Some(start) = update.start {
			// "The start_time field may not be set for a recurring segment"
			if self.segment(id).await?.is_weekly {
				bevybail!(
					"Twitch moves no stream that recurs: unschedule it and \
					 schedule another"
				);
			}
			body["start_time"] = start.format_iso8601_secs().into();
		}
		if let Some(category) = &update.category {
			body["category_id"] = match category.as_str() {
				"" => "".into(),
				name => self.category(name).await?.id.as_str().into(),
			};
		}
		// 2. the change, which lands on the same however often it is made
		self.change_segment(
			"reschedule stream",
			Request::patch("schedule/segment").with_param("id", id),
			Some(body),
			Self::repeatable(),
		)
		.await
	}

	/// Say that one stream to come will not be.
	///
	/// Of one that recurs Twitch cancels "the first segment after the current
	/// UTC date and time and not the specified segment"
	/// ([Update Channel Stream Schedule Segment](https://dev.twitch.tv/docs/api/reference/schedule#update-channel-stream-schedule-segment)),
	/// so asked again once that week is past it would cancel another.
	///
	/// # Errors
	/// Errors where another week of it than the one named would be canceled.
	pub async fn cancel_stream(&self, id: &str) -> Result<TwitchSegment> {
		let segment = self.segment(id).await?;
		if segment.is_canceled {
			return segment.xok();
		}
		if segment.is_weekly && !segment.is_next(Timestamp::now()) {
			bevybail!(
				"Twitch cancels only the next week of a stream that recurs, \
				 and that of {} may not be it",
				segment.start.format_iso8601_mins()
			);
		}
		self.change_segment(
			"cancel stream",
			Request::patch("schedule/segment").with_param("id", id),
			Some(json!({ "is_canceled": true })),
			Self::repeatable(),
		)
		.await
	}

	/// ([Delete Channel Stream Schedule Segment](https://dev.twitch.tv/docs/api/reference/schedule#delete-channel-stream-schedule-segment))
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::NotFound`] where there is none.
	pub async fn unschedule_stream(&self, id: &str) -> Result {
		self.segment(id).await?;
		let request = Request::delete("schedule/segment")
			.with_param("broadcaster_id", &self.me().await?.id)
			.with_param("id", id);
		match self
			.request("unschedule stream", request, Self::repeatable())
			.await
		{
			// it was there, so it went by a request whose answer was lost
			Err(err) if Self::kind(&err) == Some(ApiFailureKind::NotFound) => {
				OK
			}
			answer => answer.map(drop),
		}
	}

	/// The one stream to come a change is answered with.
	async fn change_segment(
		&self,
		action: &'static str,
		request: Request,
		body: Option<serde_json::Value>,
		resend: Resend,
	) -> Result<TwitchSegment> {
		let request =
			request.with_param("broadcaster_id", &self.me().await?.id);
		let request = match &body {
			Some(body) => request.with_json_body(body)?,
			None => request,
		};
		self.request(action, request, resend)
			.await?
			.json::<WireSchedule>()?
			.paged()
			.items
			.into_iter()
			.next()
			.ok_or_else(|| {
				self.error(
					action,
					ApiFailureKind::OutcomeUnknown,
					"it was accepted, and the answer names no stream to come",
				)
			})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Another week of the same is canceled in place of one that is not next.
	#[beet::test]
	fn knows_the_next_week() {
		let now = Timestamp::from_secs(1_790_000_000);
		let hours = |hours: i64| TwitchSegment {
			id: "one".into(),
			start: Timestamp::from_secs(now.secs() + hours * 60 * 60),
			end: None,
			title: "One".into(),
			category: None,
			is_weekly: true,
			is_canceled: false,
			in_vacation: false,
		};
		for (start, is_next) in [
			(-1, false),
			(1, true),
			(166, true),
			(167, false),
			(175, false),
		] {
			hours(start).is_next(now).xpect_eq(is_next);
		}
	}

	#[beet::test]
	fn takes_whole_minutes() {
		let secs = Duration::from_secs;
		TwitchSegment::minutes(secs(30 * 60)).unwrap().xpect_eq(30);
		TwitchSegment::minutes(secs(23 * 60 * 60))
			.unwrap()
			.xpect_eq(1380);
		for refused in [29 * 60, 30 * 60 + 1, 23 * 60 * 60 + 60] {
			TwitchSegment::minutes(secs(refused)).xpect_err();
		}
	}
}
