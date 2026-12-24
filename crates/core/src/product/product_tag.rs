//! [`ProductTag`], what every product's tag answers.
use crate::prelude::*;
use beet::prelude::*;

/// A product's declaration, ie `<Gmail account=$entity:office/>`.
///
/// Its hook is `#[component(on_insert = ProductMount::on_insert::<Gmail>)]`.
pub trait ProductTag: Component + Clone + Reflect {
	/// The feature's name, ie `gmail`.
	const ID: &'static str;
	/// How long the rows of this product may be kept, where that is not the 30
	/// days of [`CallReceipts::KEPT`]: a receipt, a change parked or waiting,
	/// and where a feed has read to. A vendor's terms may say less.
	const KEPT: Option<Duration> = None;
	fn source(&self) -> ProductSource;
	/// The verbs to mount. Empty is every read of its contracts, `mail` is that
	/// contract's reads and `mail/send` that verb. The product's own reads are
	/// mounted by its id, and never by an empty list. A name nothing offers is
	/// an error listing those there are.
	fn verbs(&self) -> &[SmolStr];
	/// The resources to watch, ie `mail`.
	fn watch(&self) -> &[SmolStr] { &[] }
	/// How often to poll, the feed's own interval by default.
	fn every(&self) -> Option<Duration> { None }
	/// The tenant declared, by name or id.
	fn tenant(&self) -> Option<&str> { None }
	/// What each verb and watched resource needs of the grant, its own verbs
	/// included. Empty for a key whose vendor has no scopes.
	fn scopes() -> Vec<ScopeNeed>;
	/// Land each handle, feed, hook and verb. Asks the vendor nothing, so a
	/// scene loads signed out or offline.
	fn land(&self, mount: &mut ProductMount) -> Result;
}

/// Where a product's answers come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProductSource {
	Account(Entity),
	/// A signed-in browser, for a site adapter.
	Browser(Entity),
	/// An address kept as a secret, which is all it asks for, ie an
	/// [`IcsFeed`]'s.
	Address,
}
