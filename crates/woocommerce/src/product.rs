//! [`WooCommerce`], one shop.
use crate::hook::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// The catalog, orders, payments and customers of one shop, ie
/// `<WooCommerce account=$entity:shop verbs=["orders"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<WooCommerce>)]
pub struct WooCommerce {
	/// The [`WooCommerceAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `catalog`, `orders`, `payments` and `contacts`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, by default five minutes, and an hour for `contacts`,
	/// every one of which is read.
	#[reflect(default)]
	pub every: Option<Duration>,
}

/// The REST API of one shop, which [`WooCommerce`] lands for its own verb. The
/// contracts are reached by their handles.
#[derive(Debug, Clone, Component)]
pub struct WooCommerceShop {
	/// Its address, ie `example.com/shop`.
	pub(crate) site: SmolStr,
	pub(crate) api: ApiClient,
}

impl ProductTag for WooCommerce {
	const ID: &'static str = "woocommerce";
	/// A year, the receipt of a refund being all that says it was sent once the
	/// shop has let go of it.
	const KEPT: Option<Duration> =
		Some(Duration::from_secs(365 * 24 * 60 * 60));
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	/// A key reads, writes or both, of everything its user may, and does not
	/// say which.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }

	fn land(&self, mount: &mut ProductMount) -> Result {
		// 1. the one client everything here is asked through
		let account = mount.vendor::<WooCommerceAccount>()?;
		let shop = WooCommerceShop {
			site: account.site_name()?,
			api: mount.api(
				account.base()?,
				Audience::Account,
				WooCommerceReader,
			)?,
		};

		// 2. its contracts, and what a shop has beside them
		mount.contract(Catalog::new(shop.clone()))?;
		mount.contract(Orders::new(shop.clone()))?;
		mount.contract(Payments::new(shop.clone()))?;
		mount.contract(ContactBook::new(shop.clone()))?;
		mount.own(shop.clone());
		mount
			.verb(Verb::read::<WooCommerceStock>("woocommerce/stock/:variant"));

		// 3. what brings its changes
		mount.feed(shop.changed_products());
		mount.feed(shop.changed_orders());
		mount.feed(shop.changed_payments());
		mount.feed(shop.changed_contacts());
		mount.hook(WooCommerceHook {
			shop,
			watched: self.watch.clone(),
		});
		OK
	}
}

impl ProductProvider for WooCommerceShop {
	fn id(&self) -> &'static str { WooCommerce::ID }
	fn describe(&self) -> String { format!("woocommerce {}", self.site) }
}

impl WooCommerceShop {
	/// Shared with a feed, which answers as its product does.
	pub(crate) fn shared(&self) -> Arc<dyn ProductProvider> {
		Arc::new(self.clone())
	}

	/// An error of this product's own kind, for what was never sent or not
	/// answered as it should be.
	pub(crate) fn failure(
		action: &str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: WooCommerce::ID.into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}

	/// What the vendor said of a call that failed, `None` where it is no
	/// failure of its.
	pub(crate) fn refusal(err: &BevyError) -> Option<&ApiFailure> {
		err.downcast_ref::<ApiError>().map(|err| &err.failure)
	}

	/// The one row `request` names, `None` where there is none.
	pub(crate) async fn find<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<Option<T>> {
		match self.api.send(action, request, Resend::Safe).await {
			Err(err)
				if Self::refusal(&err).is_some_and(|failure| {
					failure.kind == ApiFailureKind::NotFound
				}) =>
			{
				None.xok()
			}
			answer => answer?.json::<T>()?.xsome().xok(),
		}
	}

	/// The money its prices are in, by its
	/// [current currency](https://developer.woocommerce.com/docs/apis/rest-api/v3/data#retrieve-current-currency).
	pub(crate) async fn currency(&self) -> Result<Currency> {
		#[derive(Deserialize)]
		struct WireCurrency {
			code: SmolStr,
		}
		let request = Request::get("data/currencies/current")
			.with_param("_fields", "code");
		let answer = self
			.api
			.send("read currency", request, Resend::Safe)
			.await?
			.json::<WireCurrency>()?;
		Currency::parse(&answer.code)
	}
}
