#![doc = include_str!("../README.md")]
// the harness main for `cargo test --lib`; cfg gated so a plain build does not
// need the facade's `testing` feature
#[cfg(test)]
beet::test_main!();

mod account;
#[cfg(feature = "excel")]
pub mod excel;
#[cfg(any(
	feature = "excel",
	feature = "microsoft_teams",
	feature = "onedrive",
	feature = "outlook",
	feature = "outlook_calendar"
))]
mod graph;
#[cfg(any(feature = "excel", feature = "onedrive"))]
mod graph_drive;
#[cfg(any(
	feature = "microsoft_teams",
	feature = "onedrive",
	feature = "outlook",
	feature = "outlook_calendar"
))]
mod graph_hook;
#[cfg(all(
	test,
	any(
		feature = "excel",
		feature = "microsoft_teams",
		feature = "onedrive",
		feature = "outlook",
		feature = "outlook_calendar"
	)
))]
mod graph_mock;
#[cfg(feature = "microsoft_teams")]
pub mod microsoft_teams;
#[cfg(feature = "onedrive")]
pub mod onedrive;
#[cfg(feature = "outlook")]
pub mod outlook;
#[cfg(feature = "outlook_calendar")]
pub mod outlook_calendar;
mod plugin;
mod reader;

/// Exports the most commonly used items.
pub mod prelude {
	pub use crate::account::*;
	#[cfg(feature = "excel")]
	pub use crate::excel::*;
	#[cfg(feature = "microsoft_teams")]
	pub use crate::microsoft_teams::*;
	#[cfg(feature = "onedrive")]
	pub use crate::onedrive::*;
	#[cfg(feature = "outlook")]
	pub use crate::outlook::*;
	#[cfg(feature = "outlook_calendar")]
	pub use crate::outlook_calendar::*;
	pub use crate::plugin::*;
	pub use crate::reader::*;
}
