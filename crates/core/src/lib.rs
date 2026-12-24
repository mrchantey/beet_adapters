//! What every Beet adapter shares.
//!
//! An account is declared once ([`VendorAccount`](account)). A product is a tag
//! naming that account ([`ProductTag`](product)), and lands one handle for each
//! contract it offers, on its own entity. Each handle brings its verbs as
//! routes ([`verb`]), and a change at the vendor becomes a request to the
//! router the product sits in ([`change`]).
//!
//! The words are Beet's glossary's. A thread, a post, an actor, a page, an
//! account, a draft or a document written bare is Beet's own, and `Vendor`
//! before one, ie `VendorThread`, always means as the vendor holds it.
//!
//! # Errors
//!
//! Three, which a caller tells apart by `err.downcast_ref`:
//!
//! - `ApiError`, for what a product said or did not say. Its `ApiFailureKind`
//!   is what a caller goes by, and `OutcomeUnknown` among them is an act that
//!   may have happened, which nothing here asks for again.
//! - [`Unsupported`](shared::Unsupported), for what a product lacks.
//! - A contract's own, for what only that contract can mean, ie
//!   [`TaskError`](contracts::TaskError). A provider makes one from a vendor's
//!   code or by reading the state it depends on, never from a vendor's words.
//!
//! None quotes a reply's body, nor anything of a credential.
//!
//! # Modules
//!
//! - [`contracts`]: the twenty capabilities, each a provider trait, the handle
//!   over it, its types and its verbs.
//! - [`shared`]: what every contract is written in, ie [`Paged`](shared::Paged)
//!   and [`CallToken`](shared::CallToken).
//! - [`site`]: a product with no open API, worked through the user's browser.
//! - `testing`: a vendor answered in memory, and the suite of each contract.
// the harness main for `cargo test --lib`; cfg gated so a plain build does not
// need the facade's `testing` feature
#[cfg(test)]
beet::test_main!();

// first, so every module below may use its macros
#[macro_use]
pub mod shared;

pub mod account;
pub mod change;
pub mod contracts;
mod plugin;
pub mod product;
pub mod site;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod verb;

/// Exports the most commonly used items.
pub mod prelude {
	pub use crate::account::*;
	pub use crate::change::*;
	pub use crate::contracts::*;
	pub use crate::plugin::*;
	pub use crate::product::*;
	pub use crate::shared::*;
	pub use crate::site::*;
	#[cfg(any(test, feature = "testing"))]
	pub use crate::testing::*;
	pub use crate::verb::*;
}
