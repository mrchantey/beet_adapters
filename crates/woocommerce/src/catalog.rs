//! The products of a [`WooCommerceShop`], by
//! [`products`](https://developer.woocommerce.com/docs/apis/rest-api/v3/products),
//! and the
//! [variations](https://developer.woocommerce.com/docs/apis/rest-api/v3/product-variations)
//! of each.
use crate::listing::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

#[derive(Deserialize)]
struct WireProduct {
	id: u64,
	name: String,
	r#type: SmolStr,
	status: SmolStr,
	date_modified_gmt: WireTime,
	sku: String,
	price: SmolStr,
}

#[derive(Deserialize)]
struct WireVariation {
	id: u64,
	sku: String,
	price: SmolStr,
	attributes: Vec<WireAttribute>,
}

/// One of the choices that make a variation, ie a `Size` of `M`.
#[derive(Deserialize)]
struct WireAttribute {
	name: String,
	/// Empty where any will do.
	#[serde(default)]
	option: String,
}

impl TimedRow for WireProduct {
	fn id(&self) -> u64 { self.id }
	fn time(&self, _: ListTime) -> Timestamp { self.date_modified_gmt.0 }
}

impl WireProduct {
	const FIELDS: &'static str =
		"id,name,type,status,date_modified_gmt,sku,price";

	fn has_variations(&self) -> bool { self.r#type == "variable" }

	/// The product itself, as the one way to buy it.
	fn itself(&self, currency: Currency) -> Result<ProductVariant> {
		ProductVariant {
			id: VariantId::parse(&self.id.to_string())?,
			name: WireText::read(&self.name).unwrap_or_default(),
			sku: WireText::read(&self.sku),
			price: match self.r#type.as_str() {
				// what it shows is the least of those it is made of
				"grouped" => Price::Unknown("grouped".into()),
				"variable" => Price::Unknown("variable".into()),
				_ => Self::price(&self.price, currency),
			},
		}
		.xok()
	}

	/// A price as it was typed, which may be none, or finer than its money.
	fn price(price: &str, currency: Currency) -> Price {
		match Decimal::parse(price).and_then(|amount| amount.to_money(currency))
		{
			Ok(amount) => Price::Fixed(amount),
			Err(_) if price.is_empty() => Price::Unknown("no price".into()),
			Err(_) => Price::Unknown(price.into()),
		}
	}
}

impl WireVariation {
	const FIELDS: &'static str = "id,sku,price,attributes";

	/// Its choices, ie `Blue, M`, that left open named, ie `any Size`.
	fn name(&self) -> SmolStr {
		self.attributes
			.iter()
			.filter_map(|attribute| {
				WireText::read(&attribute.option).or_else(|| {
					WireText::read(&attribute.name)
						.map(|name| format!("any {name}").into())
				})
			})
			.collect::<Vec<_>>()
			.join(", ")
			.into()
	}

	fn read(
		self,
		product: &SmolStr,
		currency: Currency,
	) -> Result<ProductVariant> {
		let name = self.name();
		ProductVariant {
			id: VariantId::parse(&self.id.to_string())?,
			name: match name.is_empty() {
				true => product.clone(),
				false => name,
			},
			sku: WireText::read(&self.sku),
			price: WireProduct::price(&self.price, currency),
		}
		.xok()
	}
}

impl WooCommerceShop {
	/// `product` with every variation it has.
	async fn read_product(
		&self,
		product: WireProduct,
		currency: Currency,
	) -> Result<CatalogProduct> {
		let name = WireText::read(&product.name).unwrap_or_default();
		let mut variants = match product.has_variations() {
			false => Vec::new(),
			true => self
				.every::<WireVariation>("list variations", || {
					Request::get(format!("products/{}/variations", product.id))
						.with_param("_fields", WireVariation::FIELDS)
				})
				.await?
				.into_iter()
				.map(|variation| variation.read(&name, currency))
				.collect::<Result<Vec<_>>>()?,
		};
		if variants.is_empty() {
			variants.push(product.itself(currency)?);
		}
		CatalogProduct {
			id: CatalogProductId::parse(&product.id.to_string())?,
			// one hidden from the shop's own lists is sold by its link
			is_offered: product.status == "publish",
			variants,
			name,
		}
		.xok()
	}
}

impl CatalogProvider for WooCommerceShop {
	fn lacks(&self, _: CatalogAbility) -> Option<&'static str> { None }

	/// Drafts and private ones too, and none in the trash.
	fn list(
		&self,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Reply<Paged<CatalogProduct>> {
		let this = self.clone();
		Box::pin(async move {
			let Paged { items, next } = this
				.by_time::<WireProduct>(
					"list products",
					Request::get("products")
						.with_param("_fields", WireProduct::FIELDS)
						.with_param("status", "any"),
					ListTime::Changed,
					since,
					None,
					page.as_ref(),
				)
				.await?;
			let currency = this.currency().await?;
			let read = items
				.into_iter()
				.map(|product| this.read_product(product, currency));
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
			let Some(id) = WireId::read(product.as_str()) else {
				return None.xok();
			};
			let request = Request::get(format!("products/{id}"))
				.with_param("_fields", WireProduct::FIELDS);
			let found =
				this.find::<WireProduct>("get product", request).await?;
			// a variation answers to its own id here, and is no product
			let Some(found) = found.filter(|found| found.r#type != "variation")
			else {
				return None.xok();
			};
			let currency = this.currency().await?;
			this.read_product(found, currency).await?.xsome().xok()
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// A price typed finer than its money is no amount, nor is none at all.
	#[beet::test]
	fn prices_what_is_one_amount() {
		let currency = Currency::parse("AUD").unwrap();
		let price = |price: &str| WireProduct::price(price, currency);
		price("19.9")
			.xpect_eq(Price::Fixed(Money::from_minor_units(1990, currency)));
		price("0.0125").xpect_eq(Price::Unknown("0.0125".into()));
		price("").xpect_eq(Price::Unknown("no price".into()));
	}
}
