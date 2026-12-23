//! [`ShopifyPlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers Shopify's tags and its own verb.
#[derive(Debug, Default, Clone)]
pub struct ShopifyPlugin;

impl Plugin for ShopifyPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<ShopifyAccount>()
			.register_type::<Shopify>()
			.register_type::<ShopifyStock>();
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
		app.add_plugins((BeetPlugins, ShopifyPlugin));
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}

	#[beet::test]
	fn catalog_loads() { load(include_str!("../examples/catalog.bsx")); }

	#[beet::test]
	fn orders_loads() { load(include_str!("../examples/orders.bsx")); }

	#[beet::test]
	fn customers_loads() { load(include_str!("../examples/customers.bsx")); }
}
