//! [`GoogleCalendarApi`], the requests more than one part of the adapter makes.
use super::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// One person's calendars.
#[derive(Clone)]
pub(super) struct GoogleCalendarApi {
	pub api: ApiClient,
}

impl GoogleCalendarApi {
	/// The path of a method, each of `segments` encoded as one.
	pub fn path<'a>(segments: impl IntoIterator<Item = &'a str>) -> Url {
		segments
			.into_iter()
			.fold(Url::coerce("calendar/v3"), Url::push)
	}

	/// The path of a calendar's events.
	pub fn events(calendar: &str) -> Url {
		Self::path(["calendars", calendar, "events"])
	}

	/// What `request` answers.
	pub async fn send<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
		resend: Resend,
	) -> Result<T> {
		self.api.send(action, request, resend).await?.json::<T>()
	}

	/// What `request` reads, `None` where it is not found.
	pub async fn find<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<Option<T>> {
		match self.send(action, request, Resend::Safe).await {
			Ok(found) => Some(found).xok(),
			Err(err) if Self::is(&err, ApiFailureKind::NotFound) => None.xok(),
			Err(err) => Err(err),
		}
	}

	/// The zone a time is in where its event names none, the calendar's own.
	pub async fn zone(&self, calendar: &CalendarId) -> Result<TimeZoneId> {
		let request = Request::get(Self::events(calendar.as_str()))
			.with_param("maxResults", "1")
			.with_param("fields", "timeZone");
		let page = self
			.send::<GooglePage<serde_json::Value>>(
				"get time zone",
				request,
				Resend::Safe,
			)
			.await?;
		Self::zone_of(page.time_zone.as_deref()).xok()
	}

	/// The zone Google names, UTC where it is one there is no more.
	pub fn zone_of(name: Option<&str>) -> TimeZoneId {
		name.and_then(|name| TimeZoneId::parse(name).ok())
			.unwrap_or_else(TimeZoneId::utc)
	}

	pub fn is(err: &BevyError, kind: ApiFailureKind) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.kind == kind)
	}

	/// Whether Google refused with this `reason`.
	pub fn is_refused(err: &BevyError, reason: &str) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.code == reason)
	}

	/// The error of a call that succeeded and did not do as asked.
	pub fn error(
		&self,
		action: &'static str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: self.api.product().into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}
}
