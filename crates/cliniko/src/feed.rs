//! What has changed among a [`ClinikoDesk`]'s bookings.
use crate::product::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// What a tag watches.
const BOOKINGS: &str = "bookings";

/// Between which of the two listings a page is of, and its number.
const BETWEEN: char = '-';

impl ClinikoDesk {
	/// The changes of its bookings, one taken off the calendar being one too.
	///
	/// Nothing says that who is at a class moves the time the class changed, so
	/// two listings are asked for: what fills a time, then places at a class.
	pub fn feed(&self) -> impl ChangeFeedProvider + use<> {
		let this = self.clone();
		ModifiedFeed {
			product: self.shared(),
			resource: BOOKINGS.into(),
			scope: FeedScope::Account(self.account.clone()),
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
		// 1. which listing, and which page of it
		let (records, number) = match &page {
			None => (BOOKINGS, None),
			Some(page) => match page.as_str().split_once(BETWEEN) {
				Some((BOOKINGS, number)) => (BOOKINGS, Some(number)),
				Some(("attendees", number)) => ("attendees", Some(number)),
				_ => bevybail!("`{page:?}` is no page of this feed's"),
			},
		};
		let number = number.map(PageCursor::new);
		let mut listing = Listing::new(records).with(Listing::CANCELED);
		if let Some(since) = since {
			// one put away is told as a change, and listed no more
			listing = listing
				.with(Listing::ARCHIVED)
				.with(format!("updated_at:>={}", WireBooking::text(since)));
		}
		// 2. its page
		let (places, next) = match records {
			BOOKINGS => {
				let found = self
					.page::<WireBooking>(
						"list changed bookings",
						&listing,
						number.as_ref(),
					)
					.await?;
				let held = self.places_at(found.items).await?;
				(held, found.next)
			}
			_ => {
				let found = self
					.page::<WireAttendee>(
						"list changed attendees",
						&listing,
						number.as_ref(),
					)
					.await?;
				(self.at_classes(found.items).await?, found.next)
			}
		};
		let mut items = Vec::new();
		for (booking, attendee) in &places {
			// a class that moved moves everybody at it
			let modified = match attendee {
				Some(attendee) => booking.updated()?.max(attendee.updated()?),
				None => booking.updated()?,
			};
			if since.is_none_or(|since| modified >= since) {
				items.push(ModifiedItem {
					id: WireAttendee::booking_id(booking, attendee.as_ref())?
						.as_str()
						.into(),
					modified,
				});
			}
		}
		// 3. the page after it, or the second listing. Every place is on the
		// first where every booking is
		let next = match (next, records) {
			(Some(next), _) => {
				Some(format!("{records}{BETWEEN}{}", next.as_str()))
			}
			(None, BOOKINGS) if since.is_some() => {
				Some(format!("attendees{BETWEEN}1"))
			}
			(None, _) => None,
		};
		Paged {
			items,
			next: next.map(PageCursor::new),
		}
		.xok()
	}

	/// Those of `attendees` at a class, each with it. An appointment of
	/// somebody's own has an attendee too, and is a booking by itself.
	async fn at_classes(
		&self,
		attendees: Vec<WireAttendee>,
	) -> Result<Vec<(WireBooking, Option<WireAttendee>)>> {
		let mut ids = Vec::new();
		for attendee in &attendees {
			ids.push(SmolStr::new(attendee.booking.id()?));
		}
		let classes = self
			.all_of::<WireBooking>(
				"list classes",
				Listing::new("group_appointments").with(Listing::ARCHIVED),
				"id",
				ids,
			)
			.await?;
		let mut places = Vec::new();
		for attendee in attendees {
			let id = attendee.booking.id()?;
			if let Some(class) = classes.iter().find(|class| class.id == id) {
				places.push((class.clone(), Some(attendee)));
			}
		}
		places.xok()
	}
}
