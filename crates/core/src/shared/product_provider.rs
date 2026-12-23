//! [`ProductProvider`], which every contract's provider extends.

/// What every provider says of itself, as Beet's `StoreBackend` does for a
/// store.
pub trait ProductProvider: 'static + Send + Sync {
	/// The product, ie `gmail`.
	fn id(&self) -> &'static str;
	/// The product and account for a log, never a credential.
	fn describe(&self) -> String;
}
