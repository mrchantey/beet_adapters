//! What has changed among a [`CloudbedsProperty`]'s reservations, asked for by
//! modified time.
use crate::product::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// What a tag watches.
pub(crate) const BOOKINGS: &str = "bookings";

impl CloudbedsProperty {
	/// The changes of its reservations, one deleted being a change like any
	/// other, after which it reads as none.
	pub fn feed(&self) -> impl ChangeFeedProvider + use<> {
		let this = self.clone();
		ModifiedFeed {
			product: self.shared(),
			resource: BOOKINGS.into(),
			scope: FeedScope::Tenant(self.tenant.clone()),
			interval: Duration::from_secs(5 * 60),
			overlap: ModifiedFeed::<()>::OVERLAP,
			ask: move |since, page| {
				let this = this.clone();
				Box::pin(async move { this.changed(since, page).await })
					as Reply<_>
			},
			lists_all: true,
		}
	}

	async fn changed(
		&self,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Result<Paged<ModifiedItem>> {
		/// More than any time zone is from UTC, `modifiedFrom` being read in
		/// one that is not documented.
		const DAY: Duration = Duration::from_secs(24 * 60 * 60);
		let request = Request::get("getReservationsWithRateDetails")
			.with_param("propertyID", &self.property_id().await?);
		let request = match since {
			Some(since) => request
				.with_param(
					"modifiedFrom",
					&WireChangedReservation::write_time(since - DAY),
				)
				.with_param("includeDeleted", "true"),
			None => request,
		};
		let (request, number) =
			WireList::<WireChangedReservation>::page(request, page.as_ref())?;
		self.read::<WireList<WireChangedReservation>>(
			"list changed reservations",
			request,
		)
		.await?
		.paged(number, |held| {
			let modified = held.modified()?;
			if since.is_some_and(|since| modified < since) {
				return None.xok();
			}
			ModifiedItem {
				id: held.reservation_id.0,
				modified,
			}
			.xsome()
			.xok()
		})
	}
}
