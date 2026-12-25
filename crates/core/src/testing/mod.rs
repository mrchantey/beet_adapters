//! A vendor answered in memory, and the suite of each contract.
//!
//! An adapter writes a [`VendorMock`] from its vendor's documentation, spawns
//! the very scene a user would write over it, and runs the suite of each
//! contract it lands.
//!
//! 1. [`MockTransport::run`] runs a test with a [`MockScene`]
//! 2. [`MockScene::handle`] answers the handle a product in it landed
//! 3. [`ContractSuite::run`] checks it, given the ids of what the mock holds
//!
//! The test beneath [`TaskMockIds`] is the model, its vendor, adapter and mock
//! written whole.
//!
//! A suite waits out a throttle of two seconds, so its test is given longer
//! than most, ie `#[beet::test(timeout_ms = 30_000)]`.
//!
//! **A suite passing says the adapter agrees with its mock**, not with the
//! vendor.
//!
//! - [`MockTransport`]: stands in for the network, meeting a request with a
//!   [`MockFault`] on demand.
//! - [`MockScene`]: a scene running over it, every account signed in.
//! - [`MockFiles`]: a file at a public url, for a vendor that fetches it.
//! - [`LettingMock`]: a letting site's invented pages, worked in a real browser
//!   by the names its adapter knows it by, which [`MockHtml`] writes, and
//!   [`LettingChecks`] what every adapter of one is checked for.
//! - [`ContractSuite`]: a contract's suite, written with [`ContractChecks`].
//! - [`ChangeChecks`]: the same for a feed and a hook.
mod accounting_suite;
mod appointments_suite;
mod articles_suite;
mod bookings_suite;
mod calendar_suite;
mod catalog_suite;
mod change_checks;
mod contacts_suite;
mod contract_checks;
mod contract_suite;
mod file_suite;
mod form_suite;
// a real browser over a server of its own, neither of which wasm starts
#[cfg(not(target_arch = "wasm32"))]
mod letting_checks;
#[cfg(not(target_arch = "wasm32"))]
mod letting_mock;
mod mail_suite;
mod mock_files;
mod mock_html;
mod mock_scene;
mod mock_secrets;
mod mock_transport;
mod newsletter_suite;
mod orders_suite;
mod payments_suite;
mod shared_tables_suite;
mod social_suite;
mod staff_suite;
mod stays_suite;
mod task_suite;
mod ticketing_suite;
mod vendor_mock;
mod vendor_threads_suite;

pub use accounting_suite::*;
pub use appointments_suite::*;
pub use articles_suite::*;
pub use bookings_suite::*;
pub use calendar_suite::*;
pub use catalog_suite::*;
pub use change_checks::*;
pub use contacts_suite::*;
pub use contract_checks::*;
pub use contract_suite::*;
pub use file_suite::*;
pub use form_suite::*;
#[cfg(not(target_arch = "wasm32"))]
pub use letting_checks::*;
#[cfg(not(target_arch = "wasm32"))]
pub use letting_mock::*;
pub use mail_suite::*;
pub use mock_files::*;
pub use mock_html::*;
pub use mock_scene::*;
use mock_secrets::*;
pub use mock_transport::*;
pub use newsletter_suite::*;
pub use orders_suite::*;
pub use payments_suite::*;
pub use shared_tables_suite::*;
pub use social_suite::*;
pub use staff_suite::*;
pub use stays_suite::*;
pub use task_suite::*;
pub use ticketing_suite::*;
pub use vendor_mock::*;
pub use vendor_threads_suite::*;
