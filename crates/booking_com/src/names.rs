//! [`BookingComNames`], everything the pages of Booking.com decide.
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// What the adapter knows the pages of Booking.com's extranet by, and the one
/// place it does.
///
/// **UNCONFIRMED: nothing here was read from Booking.com.** Every address,
/// attribute and word is invented, and the attributes, all
/// `data-beet-unconfirmed-*`, are such as no real page holds, so against
/// Booking.com each is a [`BrowserError::SiteChanged`] naming it and nothing is
/// ever pressed. Reading the real pages changes this file alone, the mock being
/// made of what is here.
pub struct BookingComNames;

impl BookingComNames {
	/// The extranet, assumed: only its terms were met there.
	const HOME: &'static str = "https://admin.booking.com";

	pub fn pages() -> LettingPages {
		LettingPages {
			home: Self::HOME,
			gates: vec![
				(
					SiteName::new("sign in form", [Locator::css(
						"form[data-beet-unconfirmed-gate=sign-in]",
					)]),
					"sign in to Booking.com",
				),
				(
					SiteName::new("security check", [Locator::css(
						"div[data-beet-unconfirmed-gate=security]",
					)]),
					"answer Booking.com's security check",
				),
			],
			absent: SiteName::new("page for what is not there", [
				Locator::css("div[data-beet-unconfirmed-absent]"),
			]),
			inbox: Self::inbox(),
			thread: Self::thread(),
			reservations: Self::reservations(),
			reservation: Self::reservation(),
		}
	}

	fn inbox() -> InboxPage {
		InboxPage {
			path: SitePath::new("/beet-unconfirmed/messages"),
			threads: SiteRows::new(
				"thread in the inbox",
				["div[data-beet-unconfirmed-thread]"],
				[
					SiteField::new("link", [SiteSpot::attribute("a", "href")]),
					SiteField::new("guest", [SiteSpot::text(
						"[data-beet-unconfirmed-guest]",
					)]),
					SiteField::new("preview", [SiteSpot::text(
						"[data-beet-unconfirmed-preview]",
					)]),
					SiteField::new("time", [SiteSpot::attribute(
						"time", "datetime",
					)])
					.optional(),
				],
			),
			none: SiteName::new("inbox with nothing in it", [Locator::css(
				"div[data-beet-unconfirmed-empty=inbox]",
			)]),
			more: SiteMore::Scroll,
		}
	}

	fn thread() -> ThreadPage {
		ThreadPage {
			path: SitePath::new("/beet-unconfirmed/messages/{id}"),
			messages: SiteRows::new(
				"message of a thread",
				["div[data-beet-unconfirmed-message]"],
				[
					SiteField::new("id", [SiteSpot::attribute(
						"&[data-beet-unconfirmed-id]",
						"data-beet-unconfirmed-id",
					)])
					.optional(),
					SiteField::new("notice", [SiteSpot::attribute(
						"&[data-beet-unconfirmed-notice]",
						"data-beet-unconfirmed-notice",
					)])
					.optional(),
					SiteField::new("sent", [SiteSpot::attribute(
						"&[data-beet-unconfirmed-sent]",
						"data-beet-unconfirmed-sent",
					)])
					.optional(),
					SiteField::new("received", [SiteSpot::attribute(
						"&[data-beet-unconfirmed-received]",
						"data-beet-unconfirmed-received",
					)])
					.optional(),
					SiteField::new("unsent", [SiteSpot::attribute(
						"&[data-beet-unconfirmed-unsent]",
						"data-beet-unconfirmed-unsent",
					)])
					.optional(),
					SiteField::new("author", [SiteSpot::text(
						"[data-beet-unconfirmed-author]",
					)])
					.optional(),
					SiteField::new("text", [SiteSpot::text(
						"[data-beet-unconfirmed-text]",
					)])
					.optional(),
					SiteField::new("time", [SiteSpot::attribute(
						"time", "datetime",
					)]),
					SiteField::new("file", [SiteSpot::attribute(
						"img[data-beet-unconfirmed-photo]",
						"src",
					)])
					.optional(),
				],
			),
			more: SiteMore::Scroll,
			time: LettingText::time,
			composer: SiteName::new("message box", [Locator::css(
				"div[data-beet-unconfirmed-composer]",
			)]),
			send: SiteName::new("send button", [Locator::css(
				"button[data-beet-unconfirmed-send]",
			)]),
			refusal: SiteName::new("message it would not send", [
				Locator::css("div[data-beet-unconfirmed-refusal]"),
			]),
			// invented like the rest, and what a longer text is split by
			limit: TextLimit {
				utf16: 2_000,
				..TextLimit::UNLIMITED
			},
			file_hosts: &[],
		}
	}

	fn reservations() -> ReservationsPage {
		ReservationsPage {
			path: SitePath::new("/beet-unconfirmed/reservations"),
			bookings: SiteRows::new(
				"reservation in the list",
				["div[data-beet-unconfirmed-reservation]"],
				[SiteField::new("link", [SiteSpot::attribute("a", "href")])]
					.into_iter()
					.chain(Self::booked()),
			),
			none: SiteName::new("list with no reservation in it", [
				Locator::css("div[data-beet-unconfirmed-empty=reservations]"),
			]),
			more: SiteMore::Press {
				next: SiteName::new("next page button", [Locator::css(
					"button[data-beet-unconfirmed-next]:not([disabled])",
				)]),
				last: SiteName::new("next page button, disabled", [
					Locator::css(
						"button[data-beet-unconfirmed-next][disabled]",
					),
				]),
			},
		}
	}

	fn reservation() -> ReservationPage {
		ReservationPage {
			path: SitePath::new("/beet-unconfirmed/reservations/{id}"),
			booking: SiteRows::new(
				"reservation",
				["section[data-beet-unconfirmed-reservation]"],
				Self::booked().into_iter().chain([
					SiteField::new("phone", [SiteSpot::text(
						"[data-beet-unconfirmed-phone]",
					)])
					.optional(),
					SiteField::new("total", [SiteSpot::text(
						"[data-beet-unconfirmed-total]",
					)])
					.optional(),
					SiteField::new("until", [SiteSpot::attribute(
						"time[data-beet-unconfirmed-until]",
						"datetime",
					)])
					.optional(),
					SiteField::new("thread", [SiteSpot::attribute(
						"a[data-beet-unconfirmed-thread]",
						"href",
					)])
					.optional(),
				]),
			),
			statuses: &[
				("Waiting for your reply", LettingStatus::Requested),
				("Booked", LettingStatus::Confirmed),
				("Checked in", LettingStatus::Started),
				("Checked out", LettingStatus::Finished),
				("Turned down", LettingStatus::Declined),
				("Called off", LettingStatus::Canceled),
			],
			day: LettingText::day,
			party: LettingText::party,
			total: LettingText::total,
			accept: vec![
				SiteName::new("accept button", [Locator::css(
					"button[data-beet-unconfirmed-answer=accept]",
				)]),
				SiteName::new("button confirming it is accepted", [
					Locator::css(
						"button[data-beet-unconfirmed-confirm=accept]",
					),
				]),
			],
			decline: vec![
				SiteName::new("decline button", [Locator::css(
					"button[data-beet-unconfirmed-answer=decline]",
				)]),
				SiteName::new("button confirming it is declined", [
					Locator::css(
						"button[data-beet-unconfirmed-confirm=decline]",
					),
				]),
			],
		}
	}

	/// What the list of reservations says of each, as its own page does.
	fn booked() -> [SiteField; 6] {
		[
			SiteField::new("status", [SiteSpot::text(
				"[data-beet-unconfirmed-status]",
			)]),
			SiteField::new("guest", [SiteSpot::text(
				"[data-beet-unconfirmed-guest]",
			)]),
			SiteField::new("party", [SiteSpot::text(
				"[data-beet-unconfirmed-party]",
			)]),
			SiteField::new("arrives", [SiteSpot::text(
				"[data-beet-unconfirmed-arrives]",
			)]),
			SiteField::new("leaves", [SiteSpot::text(
				"[data-beet-unconfirmed-leaves]",
			)]),
			SiteField::new("unit", [SiteSpot::attribute(
				"[data-beet-unconfirmed-unit]",
				"data-beet-unconfirmed-unit",
			)]),
		]
	}
}
