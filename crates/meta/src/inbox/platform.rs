//! [`InboxPlatform`], where one inbox is unlike another.
use beet::prelude::*;

/// Whose inbox it is, and what that has rules of its own for.
pub(crate) struct InboxPlatform {
	/// The product's id, which is what the `platform` of a request names it by
	/// too.
	pub product: &'static str,
	/// As a person says it.
	pub name: &'static str,
	/// What an app hears of it by, ie `page`.
	pub object: &'static str,
	/// Where in the app's dashboard the address it is told at is given, `None`
	/// where a call gives it.
	pub dashboard: Option<&'static str>,
	pub text_limit: TextLimit,
	/// The largest file sent as bytes, `None` where none may be.
	pub largest_file: Option<usize>,
	/// What every message is said to be, where it must be said.
	pub messaging_type: Option<&'static str>,
	/// How often the conversations are asked for.
	pub interval: Duration,
}
