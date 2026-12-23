//! What would otherwise be written out for every id and every handle.

/// An id a vendor made: opaque, never empty and one path segment, a provider
/// escaping what a segment cannot hold.
macro_rules! vendor_ids {
	($($(#[$meta:meta])* pub struct $name:ident;)*) => {$(
		$(#[$meta])*
		#[derive(
			Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash,
			beet::prelude::Reflect, beet::prelude::StringPrimitive,
			beet::prelude::Serialize, beet::prelude::Deserialize,
		)]
		#[serde(
			try_from = "beet::prelude::SmolStr",
			into = "beet::prelude::SmolStr"
		)]
		pub struct $name(beet::prelude::SmolStr);

		impl $name {
			/// Errors where `id` is empty or no path segment.
			pub fn parse(id: &str) -> beet::prelude::Result<Self> {
				if id.is_empty() || id.contains('/') {
					beet::prelude::bevybail!(
						"`{id}` is no {}: an id is one path segment",
						stringify!($name)
					);
				}
				Ok(Self(id.into()))
			}
		}
	)*};
}

/// A contract's handle: the provider behind an `Arc`, its receipts, and every
/// provider method under the same name.
///
/// A method marked `needs` answers [`Unsupported`](crate::shared::Unsupported)
/// where the provider lacks that ability, before it is asked. An act taking a
/// [`CallToken`](crate::shared::CallToken) is left out and written by hand
/// beneath, through [`CallReceipts::once`](crate::verb::CallReceipts::once).
macro_rules! contract_handle {
	(
		$(#[$meta:meta])*
		pub struct $handle:ident($provider:ident, $ability:ident);
		$(
			fn $method:ident($($arg:ident: $arg_ty:ty),* $(,)?) -> $out:ty
			$(, needs $need:ident)?;
		)*
	) => {
		contract_handle!(@handle $(#[$meta])* $handle, $provider);

		impl $handle {
			/// Whether the product has `ability`.
			pub fn supports(&self, ability: $ability) -> bool {
				self.provider.lacks(ability).is_none()
			}

			/// Refuse an ability the product lacks, saying what was tried.
			#[allow(dead_code)]
			fn require(
				&self,
				ability: $ability,
			) -> Result<(), $crate::shared::Unsupported> {
				match self.provider.lacks(ability) {
					Some(tried) => Err($crate::shared::Unsupported {
						product: self.provider.id(),
						ability: format!("{ability:?}").into(),
						tried,
					}),
					None => Ok(()),
				}
			}

			$(
				#[doc = concat!(
					"[`", stringify!($provider), "::", stringify!($method), "`]"
				)]
				pub fn $method(
					&self,
					$($arg: $arg_ty),*
				) -> $crate::shared::Reply<$out> {
					$(
						if let Err(err) = self.require($ability::$need) {
							return Box::pin(async move { Err(err.into()) });
						}
					)?
					self.provider.$method($($arg),*)
				}
			)*
		}
	};
	(@handle $(#[$meta:meta])* $handle:ident, $provider:ident) => {
		$(#[$meta])*
		#[derive(Clone, beet::prelude::Component)]
		pub struct $handle {
			provider: std::sync::Arc<dyn $provider>,
			receipts: Option<$crate::verb::CallReceipts>,
		}

		impl core::fmt::Debug for $handle {
			fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
				write!(
					f,
					"{}({})",
					stringify!($handle),
					self.provider.describe()
				)
			}
		}

		impl $handle {
			pub fn new(provider: impl $provider) -> Self {
				Self {
					provider: std::sync::Arc::new(provider),
					receipts: None,
				}
			}
		}
	};
}
