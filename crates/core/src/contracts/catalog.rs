//! The catalog: what a shop sells, each product with its variants and prices.
use crate::prelude::*;
use beet::prelude::*;

vendor_ids! {
	pub struct CatalogProductId;
	pub struct VariantId;
}

/// The products one shop sells.
pub trait CatalogProvider: ProductProvider {
	/// What was tried for an ability the product has not got.
	fn lacks(&self, ability: CatalogAbility) -> Option<&'static str>;

	/// `since` needs [`CatalogAbility::ChangedSince`].
	fn list(
		&self,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Reply<Paged<CatalogProduct>>;
	fn get(&self, product: CatalogProductId) -> Reply<Option<CatalogProduct>>;
}

#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Reflect,
)]
pub enum CatalogAbility {
	ChangedSince,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct CatalogProduct {
	pub id: CatalogProductId,
	pub name: SmolStr,
	/// Offered now, not whether it is in stock.
	pub is_offered: bool,
	/// Never empty: a product without variants has itself as the one.
	pub variants: Vec<ProductVariant>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ProductVariant {
	pub id: VariantId,
	pub name: SmolStr,
	pub sku: Option<SmolStr>,
	pub price: Price,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum Price {
	Fixed(Money),
	/// Named at the sale, ie a till's open item.
	EnteredAtSale,
	/// Not one amount, ie tiered or recurring, in the vendor's words.
	Unknown(SmolStr),
}

contract_handle! {
	/// The catalog of the product it was landed by.
	pub struct Catalog(CatalogProvider, CatalogAbility);
	fn get(product: CatalogProductId) -> Option<CatalogProduct>;
}

impl Catalog {
	/// [`CatalogProvider::list`].
	pub fn list(
		&self,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Reply<Paged<CatalogProduct>> {
		if since.is_some()
			&& let Err(err) = self.require(CatalogAbility::ChangedSince)
		{
			return Box::pin(async move { Err(err.into()) });
		}
		self.provider.list(since, page)
	}
}

impl Contract for Catalog {
	const PREFIX: &'static str = "catalog";

	fn verbs() -> Vec<Verb> {
		vec![
			Verb::read::<CatalogList>("catalog/list"),
			Verb::read::<CatalogGet>("catalog/get"),
		]
	}
	fn provider(&self) -> &dyn ProductProvider { &*self.provider }
	fn with_receipts(mut self, receipts: CallReceipts) -> Self {
		self.receipts = Some(receipts);
		self
	}
}

/// What the shop sells, a page at a time.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn CatalogList(
	/// Only those changed at or after this, ie `2026-07-01`.
	#[param]
	since: Option<PrecisionDate>,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let since = since.map(|since| since.timestamp()).transpose()?;
	let products = Catalog::of(&cx.caller)
		.await?
		.list(since, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &products)
}

/// One product, `null` where there is none.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn CatalogGet(
	/// The product's id.
	#[param(path)]
	product: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let product = Catalog::of(&cx.caller)
		.await?
		.get(CatalogProductId::parse(&product)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &product)
}

#[cfg(test)]
mod test {
	use super::*;

	/// A shop that cannot say what changed.
	struct EmptyShop;

	impl ProductProvider for EmptyShop {
		fn id(&self) -> &'static str { "empty_shop" }
		fn describe(&self) -> String { "empty_shop(test)".into() }
	}

	impl CatalogProvider for EmptyShop {
		fn lacks(&self, _: CatalogAbility) -> Option<&'static str> {
			Some("a test shop")
		}
		fn list(
			&self,
			_: Option<Timestamp>,
			_: Option<PageCursor>,
		) -> Reply<Paged<CatalogProduct>> {
			Box::pin(async { Ok(Paged::whole(vec![])) })
		}
		fn get(&self, _: CatalogProductId) -> Reply<Option<CatalogProduct>> {
			Box::pin(async { Ok(None) })
		}
	}

	/// The whole list is no answer to what changed.
	#[beet::test]
	async fn refuses_since_where_lacking() {
		let catalog = Catalog::new(EmptyShop);
		catalog.supports(CatalogAbility::ChangedSince).xpect_false();
		catalog.list(None, None).await.xpect_ok();
		catalog
			.list(Some(Timestamp::from_secs(0)), None)
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("`empty_shop` has no ChangedSince: a test shop");
	}
}
