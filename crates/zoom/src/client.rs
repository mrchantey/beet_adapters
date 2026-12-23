//! [`ZoomClient`], the requests more than one part of the adapter makes.
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// One user of Zoom, who the verbs of [`Zoom`](crate::prelude::Zoom) act as.
#[derive(Clone, Component)]
pub struct ZoomClient {
	pub(crate) api: ApiClient,
	pub(crate) account: VendorAccount,
}

impl ZoomClient {
	/// The address of a method, each of `segments` encoded as one.
	pub(crate) fn path<'a>(segments: impl IntoIterator<Item = &'a str>) -> Url {
		segments
			.into_iter()
			.fold(Url::default().with_rooted(false), Url::push)
	}

	/// The address of a calendar's events.
	pub(crate) fn events(calendar: &CalendarId) -> Url {
		Self::path(["calendars", calendar.as_str(), "events"])
	}

	/// What `request` answers.
	pub(crate) async fn send<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
		resend: Resend,
	) -> Result<T> {
		self.api.send(action, request, resend).await?.json::<T>()
	}

	/// The zone a time is in where its event names none, the calendar's own.
	pub(crate) async fn zone(
		&self,
		calendar: &CalendarId,
	) -> Result<TimeZoneId> {
		let request =
			Request::get(Self::events(calendar)).with_param("maxResults", "1");
		let page = self
			.send::<WirePage<serde_json::Value>>(
				"get time zone",
				request,
				Resend::Safe,
			)
			.await?;
		Self::zone_of(page.time_zone.as_deref()).xok()
	}

	/// The zone Zoom names, UTC where it is one there is no more.
	pub(crate) fn zone_of(name: Option<&str>) -> TimeZoneId {
		name.and_then(|name| TimeZoneId::parse(name).ok())
			.unwrap_or_else(TimeZoneId::utc)
	}

	/// How a write that lands on the same item is sent again. It is no read,
	/// so an answer that will not read leaves its outcome unknown.
	pub(crate) fn repeatable() -> Resend {
		Resend::Keyed {
			until: Timestamp::now() + Duration::from_secs(60 * 60),
		}
	}

	pub(crate) fn is(err: &BevyError, kind: ApiFailureKind) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.kind == kind)
	}

	/// The error of a call that succeeded and did not do as asked.
	pub(crate) fn error(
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
