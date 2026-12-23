//! The products of a [`ShopifyClient`], by
//! [`products`](https://shopify.dev/docs/api/admin-graphql/2026-10/queries/products).
use crate::documents;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireShopCurrency {
	currency_code: SmolStr,
}

#[derive(Deserialize)]
struct WireProducts {
	shop: WireShopCurrency,
	products: Connection<WireProduct>,
}

#[derive(Deserialize)]
struct WireOneProduct {
	shop: WireShopCurrency,
	product: Option<WireProduct>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireProduct {
	id: SmolStr,
	title: SmolStr,
	status: SmolStr,
	#[serde(with = "beet::prelude::timestamp_iso8601")]
	updated_at: Timestamp,
	/// Whether its one variant is the product itself, titled `Default Title`.
	has_only_default_variant: bool,
	variants: Connection<WireVariant>,
}

#[derive(Deserialize)]
struct WireVariant {
	id: SmolStr,
	title: SmolStr,
	sku: Option<SmolStr>,
	price: SmolStr,
}

#[derive(Deserialize)]
struct WireVariants {
	product: Option<WireProductVariants>,
}

#[derive(Deserialize)]
struct WireProductVariants {
	variants: Connection<WireVariant>,
}

impl ShopifyClient {
	/// The status of every product there is, since a list left to itself may
	/// leave some out.
	pub(crate) const EVERY_STATUS: &'static str =
		"status:active,archived,draft,unlisted";

	/// `product` with every variant it has.
	async fn read_product(
		&self,
		product: WireProduct,
		currency: &str,
	) -> Result<CatalogProduct> {
		// 1. those the product itself had no room for
		let Connection {
			nodes: mut variants,
			page_info,
		} = product.variants;
		let mut page = page_info.next();
		while let Some(after) = page {
			let answer = self
				.graph
				.read::<WireVariants>(
					documents::LIST_VARIANTS,
					value!({
						"id": product.id.as_str(),
						"after": after.as_str(),
					}),
				)
				.await?;
			// removed since its page was read
			let Some(more) = answer.product else {
				break;
			};
			variants.extend(more.variants.nodes);
			page = more.variants.page_info.next();
		}
		// 2. each at the shop's own price
		let currency = Currency::parse(currency)?;
		CatalogProduct {
			id: CatalogProductId::parse(&Gid::read(&product.id)?)?,
			// reached by its link alone, an unlisted one is sold all the same
			is_offered: matches!(
				product.status.as_str(),
				"ACTIVE" | "UNLISTED"
			),
			variants: variants
				.into_iter()
				.map(|variant| {
					ProductVariant {
						id: VariantId::parse(&Gid::read(&variant.id)?)?,
						name: match product.has_only_default_variant {
							true => product.title.clone(),
							false => variant.title,
						},
						sku: variant.sku.filter(|sku| !sku.is_empty()),
						price: Price::Fixed(
							Decimal::parse(&variant.price)?
								.to_money(currency)?,
						),
					}
					.xok()
				})
				.collect::<Result<_>>()?,
			name: product.title,
		}
		.xok()
	}
}

impl CatalogProvider for ShopifyClient {
	fn lacks(&self, _: CatalogAbility) -> Option<&'static str> { None }

	fn list(
		&self,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Reply<Paged<CatalogProduct>> {
		let this = self.clone();
		Box::pin(async move {
			let mut query = Self::EVERY_STATUS.to_string();
			if let Some(since) = since {
				query = format!("{query} {}", ShopifyQuery::since(since));
			}
			let WireProducts { shop, products } = this
				.graph
				.read::<WireProducts>(
					documents::LIST_PRODUCTS,
					value!({
						"query": query,
						"after": PageInfo::after(page.as_ref()),
					}),
				)
				.await?;
			let next = products.page_info.next();
			let read = products
				.nodes
				.into_iter()
				.filter(|product| {
					since.is_none_or(|since| product.updated_at >= since)
				})
				.map(|product| this.read_product(product, &shop.currency_code));
			Paged {
				items: async_ext::try_join_all_bounded(3, read).await?,
				next,
			}
			.xok()
		})
	}

	fn get(&self, product: CatalogProductId) -> Reply<Option<CatalogProduct>> {
		let this = self.clone();
		Box::pin(async move {
			let WireOneProduct { shop, product } = this
				.graph
				.read(
					documents::GET_PRODUCT,
					value!({ "id": Gid::write("Product", product) }),
				)
				.await?;
			match product {
				Some(product) => this
					.read_product(product, &shop.currency_code)
					.await?
					.xsome()
					.xok(),
				None => None.xok(),
			}
		})
	}
}
