//! [`StripePlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers Stripe's tags and its own verb.
#[derive(Debug, Default, Clone)]
pub struct StripePlugin;

impl Plugin for StripePlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<StripeAccount>()
			.register_type::<Stripe>()
			.register_type::<StripePayment>();
	}
}

#[cfg(test)]
mod test {
	use crate::prelude::*;
	use beet::prelude::*;

	/// Load `markup` as an entry does, under this crate's plugin,
	/// failing on any tag or spread nothing registers.
	fn load(markup: &str) {
		let mut app = App::new();
		app.add_plugins((BeetPlugins, StripePlugin));
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}

	#[beet::test]
	fn payments_loads() { load(include_str!("../examples/payments.bsx")); }

	#[beet::test]
	fn catalog_loads() { load(include_str!("../examples/catalog.bsx")); }

	#[beet::test]
	fn contacts_loads() { load(include_str!("../examples/contacts.bsx")); }
}
