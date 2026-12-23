//! [`Shopify`], one shop.
use crate::hook::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// The catalog, orders, payments, customers and newsletter of one shop, ie
/// `<Shopify account=$entity:shop verbs=["orders"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Shopify>)]
pub struct Shopify {
	/// The [`ShopifyAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `catalog`, `orders`, `payments`, `contacts` and `subscriptions`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, five minutes by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

/// One shop's part of the API, which [`Shopify`] lands for its own verb. The
/// contracts are reached by their handles.
#[derive(Clone, Component)]
pub struct ShopifyClient {
	pub(crate) graph: ShopifyGraph,
	pub(crate) account: VendorAccount,
}

impl Shopify {
	/// Each way to be granted `scopes`, one that writes granting the reading
	/// too, which is how Shopify
	/// [says](https://shopify.dev/docs/api/usage/access-scopes) what it
	/// granted.
	fn granted_by(scopes: &str) -> Vec<ScopeSet> {
		scopes.split(' ').fold(vec![default()], |ways, scope| {
			let writes = scope
				.strip_prefix("read_")
				.map(|what| format!("write_{what}"));
			[Some(scope.to_string()), writes]
				.into_iter()
				.flatten()
				.flat_map(|scope| {
					ways.iter()
						.map(|way: &ScopeSet| {
							way.union(&ScopeSet::parse(&scope))
						})
						.collect::<Vec<_>>()
				})
				.collect()
		})
	}
}

impl ProductTag for Shopify {
	const ID: &'static str = "shopify";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }

	fn scopes() -> Vec<ScopeNeed> {
		const STOCK: &str = "read_products read_inventory read_locations";
		[
			("catalog/list", "read_products"),
			("catalog/get", "read_products"),
			("shopify/stock", STOCK),
			("orders/list", "read_orders"),
			("orders/get", "read_orders"),
			("payments/list", "read_orders"),
			("payments/get", "read_orders"),
			("payments/refund", "write_orders"),
			("contacts/list", "read_customers"),
			("contacts/updated", "read_customers"),
			("contacts/get", "read_customers"),
			("contacts/find", "read_customers"),
			("contacts/create", "write_customers"),
			("contacts/update", "write_customers"),
			("newsletter/subscription", "read_customers"),
			("newsletter/subscriptions", "read_customers"),
			("newsletter/subscribe", "write_customers"),
			("newsletter/unsubscribe", "write_customers"),
			("watch/catalog", "read_products"),
			("watch/orders", "read_orders"),
			("watch/payments", "read_orders"),
			("watch/contacts", "read_customers"),
			("watch/subscriptions", "read_customers"),
		]
		.into_iter()
		.map(|(used_by, scopes)| ScopeNeed {
			used_by,
			any_of: Self::granted_by(scopes),
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		// 1. the one client everything here is asked through, unpaced since
		// what Shopify counts is what a query asks and not how many there are
		let shop = mount.vendor::<ShopifyAccount>()?;
		let api = mount.api(shop.base()?, Audience::Account, ShopifyReader)?;
		let client = ShopifyClient {
			graph: ShopifyGraph::new(api),
			account: mount.account()?.clone(),
		};

		// 2. its contracts, and what Shopify has beside them
		mount.contract(Catalog::new(client.clone()))?;
		mount.contract(Orders::new(client.clone()))?;
		mount.contract(Payments::new(client.clone()))?;
		mount.contract(ContactBook::new(client.clone()))?;
		mount.contract(NewsletterClient::new(client.clone()))?;
		mount.own(client.clone());
		mount.verb(Verb::read::<ShopifyStock>("shopify/stock/:variant"));

		// 3. what brings its changes
		mount.feed(client.changed_products());
		mount.feed(client.changed_orders());
		mount.feed(client.changed_payments());
		mount.feed(client.changed_contacts());
		mount.feed(client.changed_subscriptions());
		mount.hook(ShopifyHook {
			client,
			host: shop.host()?,
			watched: self.watch.clone(),
		});
		OK
	}
}

impl ProductProvider for ShopifyClient {
	fn id(&self) -> &'static str { Shopify::ID }
	fn describe(&self) -> String { "shopify".into() }
}

impl ShopifyClient {
	/// Shared with a feed, which answers as its product does.
	pub(crate) fn shared(&self) -> Arc<dyn ProductProvider> {
		Arc::new(self.clone())
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// A token that may write says nothing of reading.
	#[beet::test]
	fn takes_writing_for_reading() {
		let is_met = |needs: &str, granted: &str| {
			ScopeNeed {
				used_by: "orders/list",
				any_of: Shopify::granted_by(needs),
			}
			.is_met(&ScopeSet::parse(granted))
		};
		is_met("read_orders", "read_products,write_orders").xpect_true();
		is_met("read_orders", "read_orders").xpect_true();
		is_met("write_orders", "read_orders").xpect_false();
		is_met(
			"read_products read_inventory",
			"write_products,read_inventory",
		)
		.xpect_true();
		is_met("read_products read_inventory", "write_products").xpect_false();
	}
}
