//! What has changed among a [`CalendlyDesk`]'s bookings.
use crate::product::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// What a tag watches.
pub(crate) const BOOKINGS: &str = "bookings";

impl CalendlyDesk {
	/// The changes of its bookings, one moved being two: the old canceled and
	/// a new one made.
	///
	/// Calendly lists nothing by when it changed, so every meeting starting
	/// from a day ago on is listed, and those that changed are kept. What
	/// happens to an older one, ie a guest marked as absent the next week, is
	/// heard by the hook alone.
	pub fn feed(&self) -> impl ChangeFeedProvider + use<> {
		let this = self.clone();
		ModifiedFeed {
			product: self.shared(),
			resource: BOOKINGS.into(),
			scope: FeedScope::Account(self.account.clone()),
			interval: Duration::from_secs(10 * 60),
			overlap: ModifiedFeed::<()>::OVERLAP,
			ask: move |since, page| {
				let this = this.clone();
				Box::pin(async move { this.changed(since, page).await })
					as Reply<_>
			},
			lists_all: false,
		}
	}

	async fn changed(
		&self,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Result<Paged<ModifiedItem>> {
		// a whole day, so each page of a pass asks the same
		let yesterday = Date::from(Timestamp::now()).add_days(-1);
		let request = Request::get("scheduled_events")
			.with_param("user", &self.user().await?.uri.0)
			.with_param(
				"min_start_time",
				&yesterday.timestamp().format_iso8601(),
			);
		let answer = self
			.read::<WirePage<WireEvent>>(
				"list meetings",
				WirePage::<WireEvent>::request(
					request,
					WirePage::<WireEvent>::MOST,
					page.as_ref(),
				),
			)
			.await?;
		let next = answer.next();
		let is_new = |time: Timestamp| since.is_none_or(|since| time >= since);
		let mut items = Vec::new();
		for event in answer.collection {
			// nothing says that another place taken moves the meeting's own time
			if !event.is_shared() && !is_new(event.updated()?) {
				continue;
			}
			for invitee in self.invitees(&event).await? {
				let modified = invitee.changed(&event)?;
				if is_new(modified) {
					items.push(ModifiedItem {
						id: invitee.id()?.as_str().into(),
						modified,
					});
				}
			}
		}
		Paged { items, next }.xok()
	}
}
