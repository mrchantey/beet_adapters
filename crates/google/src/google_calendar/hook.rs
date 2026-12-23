//! [`GoogleCalendarHook`], what Google posts when a calendar's events change.
use super::api::*;
use super::feed::*;
use crate::channel::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Wakes the feeds, a delivery saying that something changed and never what.
pub(super) struct GoogleCalendarHook {
	channel: GoogleChannel,
}

impl GoogleCalendarHook {
	/// For each of `calendars`.
	pub fn new<'a>(
		api: &GoogleCalendarApi,
		calendars: impl IntoIterator<Item = &'a CalendarId>,
	) -> Self {
		Self {
			channel: GoogleChannel {
				api: api.api.clone(),
				stop: GoogleCalendarApi::path(["channels", "stop"]),
				watch: calendars
					.into_iter()
					.map(|calendar| {
						GoogleCalendarApi::events(calendar.as_str())
							.push("watch")
					})
					.collect(),
				start: None,
			},
		}
	}
}

impl ProductProvider for GoogleCalendarHook {
	fn id(&self) -> &'static str { "google_calendar" }
	fn describe(&self) -> String { "google calendar push notifications".into() }
}

impl ChangeHook for GoogleCalendarHook {
	fn resources(&self) -> Vec<SmolStr> {
		vec![GoogleCalendarFeed::RESOURCE.into()]
	}

	fn proof(&self, minted: StoredSecret) -> HookProof {
		GoogleChannel::proof(minted)
	}

	fn read(&self, parts: RequestParts, body: Bytes) -> Reply<HookDelivery> {
		Box::pin(async move { GoogleChannel::read(&parts, &body).xok() })
	}

	fn register(
		&self,
		url: Url,
		minted: StoredSecret,
	) -> Reply<Option<Timestamp>> {
		let channel = self.channel.clone();
		Box::pin(async move { channel.open(&url, minted).await })
	}

	fn unregister(&self, url: Url) -> Reply {
		let channel = self.channel.clone();
		Box::pin(async move { channel.close(&url).await })
	}
}
