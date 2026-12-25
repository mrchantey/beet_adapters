//! Booking.com as [`BookingComNames`] has it: an invented site in a real
//! browser, which says nothing of the real one.
use crate::prelude::*;
use beet_adapters_core::testing::*;

const CHECKS: LettingChecks = LettingChecks {
	pages: BookingComNames::pages,
	install: |app| {
		app.add_plugins(BookingComPlugin);
	},
	tag: "BookingCom",
};

#[beet::test(timeout_ms = 30_000)]
async fn help_opens_nothing() { CHECKS.help_opens_nothing().await.unwrap(); }

#[beet::test(timeout_ms = 300_000)]
#[ignore = "smoketest"]
async fn vendor_threads_conform() { CHECKS.vendor_threads().await.unwrap(); }

#[beet::test(timeout_ms = 300_000)]
#[ignore = "smoketest"]
async fn bookings_conform() { CHECKS.bookings().await.unwrap(); }

#[beet::test(timeout_ms = 120_000)]
#[ignore = "smoketest"]
async fn posts_conform() { CHECKS.posts().await.unwrap(); }

#[beet::test(timeout_ms = 120_000)]
#[ignore = "smoketest"]
async fn waits_for_what_comes() { CHECKS.waits().await.unwrap(); }

#[beet::test(timeout_ms = 120_000)]
#[ignore = "smoketest"]
async fn sends_what_was_written() { CHECKS.sends().await.unwrap(); }

#[beet::test(timeout_ms = 120_000)]
#[ignore = "smoketest"]
async fn answers_a_request() { CHECKS.answers().await.unwrap(); }

#[beet::test(timeout_ms = 60_000)]
#[ignore = "smoketest"]
async fn asks_its_user() { CHECKS.asks_its_user().await.unwrap(); }

#[beet::test(timeout_ms = 60_000)]
#[ignore = "smoketest"]
async fn keeps_what_a_guest_writes() {
	CHECKS
		.keeps(include_str!("../examples/templates/VendorThread.bsx"))
		.await
		.unwrap();
}

#[beet::test(timeout_ms = 120_000)]
#[ignore = "smoketest"]
async fn passes_over_a_thread() { CHECKS.passes_over().await.unwrap(); }

#[beet::test(timeout_ms = 60_000)]
#[ignore = "smoketest"]
async fn leaves_what_its_user_writes() {
	CHECKS.leaves_drafts().await.unwrap();
}

#[beet::test(timeout_ms = 120_000)]
#[ignore = "smoketest"]
async fn tells_one_guest_from_another() { CHECKS.drifts().await.unwrap(); }
