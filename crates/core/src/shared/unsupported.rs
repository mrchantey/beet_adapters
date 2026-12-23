//! [`Unsupported`]: what a product lacks.
use crate::prelude::*;
use beet::prelude::*;

/// The product lacks this, after `tried` was tried.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("`{product}` has no {ability}: {tried}")]
pub struct Unsupported {
	pub product: &'static str,
	pub ability: SmolStr,
	pub tried: &'static str,
}

impl Unsupported {
	/// What an ability's method answers by default, for a provider that says
	/// it has the ability and wrote no method.
	pub fn reply<T: 'static>(
		provider: &(impl ProductProvider + ?Sized),
		ability: impl core::fmt::Debug,
	) -> Reply<T> {
		let err = Self {
			product: provider.id(),
			ability: format!("{ability:?}").into(),
			tried: "its adapter does not write it",
		};
		Box::pin(async move { Err(err.into()) })
	}
}
