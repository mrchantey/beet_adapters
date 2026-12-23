//! The [products](https://developers.squarespace.com/commerce-apis/products-overview)
//! of a [`SquarespaceClient`].
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::collections::BTreeMap;

/// A product of any of its four kinds, a `DIGITAL` one alone being without
/// variants.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireProduct {
	pub id: SmolStr,
	name: Option<SmolStr>,
	#[serde(default)]
	is_visible: bool,
	store_page_id: SmolStr,
	pub modified_on: WireTime,
	/// The names of what its variants differ in, in the order it shows them.
	variant_attributes: Option<Vec<SmolStr>>,
	variants: Option<Vec<WireVariant>>,
	pricing: Option<WirePricing>,
}

#[derive(Deserialize)]
struct WireVariant {
	id: SmolStr,
	sku: Option<SmolStr>,
	attributes: Option<BTreeMap<SmolStr, Option<SmolStr>>>,
	pricing: Option<WirePricing>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WirePricing {
	base_price: Option<WireMoney>,
	on_sale: Option<bool>,
	sale_price: Option<WireMoney>,
}

/// A [page of products](https://developers.squarespace.com/commerce-apis/website-overview#store-pages-and-product-visibility),
/// which hides all of them where it is turned off.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireStorePage {
	id: SmolStr,
	#[serde(default)]
	is_enabled: bool,
}

impl WirePricing {
	/// What is paid now, the sale's price held even where there is no sale.
	fn read(pricing: Option<&Self>) -> Result<Price> {
		let price = pricing.and_then(|pricing| match pricing.on_sale {
			Some(true) => pricing.sale_price.as_ref(),
			_ => pricing.base_price.as_ref(),
		});
		match price {
			Some(price) => Price::Fixed(price.read()?),
			None => Price::Unknown("no price is said".into()),
		}
		.xok()
	}
}

impl WireVariant {
	/// Its attributes in the order the product shows them, or the product's own
	/// name where it has none.
	fn name(&self, order: &[SmolStr], product: &SmolStr) -> SmolStr {
		let attributes = self.attributes.as_ref();
		let values = order
			.iter()
			.filter_map(|name| attributes?.get(name)?.as_deref())
			.filter(|value| !value.is_empty())
			.collect::<Vec<_>>();
		match values.is_empty() {
			true => product.clone(),
			false => values.join(", ").into(),
		}
	}
}

impl WireProduct {
	/// As it is sold, by the store pages that are `enabled`.
	fn read(self, enabled: &HashSet<SmolStr>) -> Result<CatalogProduct> {
		let name = WireText::read(self.name).unwrap_or_else(|| self.id.clone());
		let order = self.variant_attributes.unwrap_or_default();
		let mut variants = self
			.variants
			.unwrap_or_default()
			.into_iter()
			.map(|variant| {
				ProductVariant {
					id: VariantId::parse(&variant.id)?,
					name: variant.name(&order, &name),
					price: WirePricing::read(variant.pricing.as_ref())?,
					sku: WireText::read(variant.sku),
				}
				.xok()
			})
			.collect::<Result<Vec<_>>>()?;
		if variants.is_empty() {
			variants.push(ProductVariant {
				id: VariantId::parse(&self.id)?,
				name: name.clone(),
				sku: None,
				price: WirePricing::read(self.pricing.as_ref())?,
			});
		}
		CatalogProduct {
			id: CatalogProductId::parse(&self.id)?,
			name,
			is_offered: self.is_visible
				&& enabled.contains(&self.store_page_id),
			variants,
		}
		.xok()
	}
}

impl SquarespaceClient {
	const PRODUCTS: &'static str = "v2/commerce/products";

	pub(crate) fn products() -> Listing {
		Listing::new("list products", Self::PRODUCTS)
	}

	/// The store pages that are turned on.
	async fn enabled_pages(&self) -> Result<HashSet<SmolStr>> {
		let listing =
			Listing::new("list store pages", "1.0/commerce/store_pages");
		self.all::<WireStorePage>(&listing)
			.await?
			.into_iter()
			.filter(|page| page.is_enabled)
			.map(|page| page.id)
			.collect::<HashSet<_>>()
			.xok()
	}
}

impl CatalogProvider for SquarespaceClient {
	fn lacks(&self, _: CatalogAbility) -> Option<&'static str> { None }

	fn list(
		&self,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Reply<Paged<CatalogProduct>> {
		let this = self.clone();
		Box::pin(async move {
			let Paged { items, next } = this
				.page::<WireProduct>(
					&Self::products().changed_since(since),
					page.as_ref(),
				)
				.await?;
			let enabled = this.enabled_pages().await?;
			Paged {
				items: items
					.into_iter()
					.filter(|product| {
						since.is_none_or(|since| product.modified_on.0 >= since)
					})
					.map(|product| product.read(&enabled))
					.collect::<Result<_>>()?,
				next,
			}
			.xok()
		})
	}

	fn get(&self, product: CatalogProductId) -> Reply<Option<CatalogProduct>> {
		let this = self.clone();
		Box::pin(async move {
			let found = this
				.find_row::<WireProduct>(
					"get product",
					Self::PRODUCTS,
					product.as_str(),
				)
				.await?;
			match found {
				Some(product) => {
					product.read(&this.enabled_pages().await?)?.xsome().xok()
				}
				None => None.xok(),
			}
		})
	}
}
