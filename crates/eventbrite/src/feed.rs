//! What has changed among an [`EventbriteClient`]'s orders and attendees.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// What a tag watches.
pub(crate) const ATTENDEES: &str = "attendees";
pub(crate) const ORDERS: &str = "orders";

impl EventbriteClient {
	const INTERVAL: Duration = Duration::from_secs(5 * 60);
	/// What is written may take five minutes to be answered, so twice that is
	/// asked for again.
	const OVERLAP: Duration = Duration::from_secs(10 * 60);

	/// Each ticket bought, called off, refunded or scanned.
	pub(crate) fn changed_attendees(&self) -> impl ChangeFeedProvider + use<> {
		let this = self.clone();
		self.changed(ATTENDEES, move |since, page| {
			let this = this.clone();
			Box::pin(async move {
				let request = Request::get(this.path("attendees").await?)
					.xmap(|request| WireTime::since(request, since));
				this.page::<WireAttendee>(
					"list changed attendees",
					"attendees",
					request,
					page,
				)
				.await?
				.try_map(|attendee| {
					ModifiedItem {
						id: attendee.id()?.as_str().into(),
						modified: attendee.changed()?,
					}
					.xok()
				})
			})
		})
	}

	/// Each order begun, placed or refunded.
	pub(crate) fn changed_orders(&self) -> impl ChangeFeedProvider + use<> {
		let this = self.clone();
		self.changed(ORDERS, move |since, page| {
			let this = this.clone();
			Box::pin(async move {
				this.all_orders(since, page).await?.try_map(|order| {
					ModifiedItem {
						id: order.id()?.as_str().into(),
						modified: order.changed()?,
					}
					.xok()
				})
			})
		})
	}

	fn changed<F>(&self, resource: &'static str, ask: F) -> ModifiedFeed<F>
	where
		F: 'static
			+ Send
			+ Sync
			+ Fn(
				Option<Timestamp>,
				Option<PageCursor>,
			) -> Reply<Paged<ModifiedItem>>,
	{
		ModifiedFeed {
			product: self.shared(),
			resource: resource.into(),
			scope: FeedScope::Tenant(self.organization.clone()),
			interval: Self::INTERVAL,
			overlap: Self::OVERLAP,
			ask,
			lists_all: true,
		}
	}
}
