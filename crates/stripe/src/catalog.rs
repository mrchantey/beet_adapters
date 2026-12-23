//! The catalog of a [`StripeClient`], its
//! [products](https://docs.stripe.com/api/products) each with its
//! [prices](https://docs.stripe.com/api/prices) as variants.
use crate::money::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

impl WirePrice {
	/// One amount where it is one, else what it is in Stripe's words.
	fn read(&self) -> Price {
		if self.custom_unit_amount.is_some() {
			return Price::EnteredAtSale;
		}
		if self.billing_scheme != "per_unit" {
			return Price::Unknown(self.billing_scheme.clone());
		}
		// a part of a cent, or a currency whose unit Stripe does not say, is told
		// as it is written
		let amount = self
			.unit_amount
			.and_then(|amount| StripeMoney::read(amount, &self.currency).ok());
		let Some(amount) = amount else {
			let written = self.unit_amount_decimal.as_deref();
			return Price::Unknown(
				format!(
					"{} {} as Stripe writes it",
					written.unwrap_or("no amount"),
					self.currency.to_uppercase()
				)
				.into(),
			);
		};
		match (&self.recurring, &self.transform_quantity) {
			(
				Some(WireRecurring {
					interval,
					interval_count: 1,
				}),
				_,
			) => Price::Unknown(format!("{amount} each {interval}").into()),
			(
				Some(WireRecurring {
					interval,
					interval_count,
				}),
				_,
			) => Price::Unknown(
				format!("{amount} each {interval_count} {interval}s").into(),
			),
			(None, Some(_)) => {
				Price::Unknown(format!("{amount} for a package").into())
			}
			(None, None) => Price::Fixed(amount),
		}
	}
}

impl StripeClient {
	/// How many products a page holds, since each is asked for its prices.
	const PRODUCTS: &'static str = "9";

	/// `product` with every price it is offered at, its default first.
	async fn read_product(
		&self,
		product: WireProduct,
	) -> Result<CatalogProduct> {
		// 1. every page of its prices
		let mut prices = Vec::<WirePrice>::new();
		let mut page = None;
		loop {
			let request = Self::listing("prices", page.as_ref())
				.with_param("product", &product.id)
				.with_param("active", "true");
			let answer = self.list::<WirePrice>("list prices", request).await?;
			page = answer.next();
			prices.extend(answer.data);
			if page.is_none() {
				break;
			}
		}
		let default = product.default_price.map(Linked::into_id);
		prices.sort_by_key(|price| Some(&price.id) != default.as_ref());
		// 2. each a variant, and the product itself where it has none
		let mut variants = prices
			.into_iter()
			.map(|price| {
				ProductVariant {
					id: VariantId::parse(&price.id)?,
					price: price.read(),
					name: price
						.nickname
						.filter(|name| !name.is_empty())
						.unwrap_or_else(|| product.name.clone()),
					sku: None,
				}
				.xok()
			})
			.collect::<Result<Vec<_>>>()?;
		if variants.is_empty() {
			variants.push(ProductVariant {
				id: VariantId::parse(&product.id)?,
				name: product.name.clone(),
				sku: None,
				price: Price::Unknown("no active price".into()),
			});
		}
		CatalogProduct {
			id: CatalogProductId::parse(&product.id)?,
			name: product.name,
			is_offered: product.active,
			variants,
		}
		.xok()
	}
}

impl CatalogProvider for StripeClient {
	fn lacks(&self, ability: CatalogAbility) -> Option<&'static str> {
		match ability {
			CatalogAbility::ChangedSince => Some(
				"products are listed by when they were made, never by when \
				 they changed: `watch` the `catalog` to be told",
			),
		}
	}

	fn list(
		&self,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Reply<Paged<CatalogProduct>> {
		if since.is_some() {
			return Unsupported::reply(self, CatalogAbility::ChangedSince);
		}
		let this = self.clone();
		Box::pin(async move {
			let mut request =
				Request::get("products").with_param("limit", Self::PRODUCTS);
			if let Some(page) = &page {
				request = request.with_param("starting_after", page.as_str());
			}
			let answer =
				this.list::<WireProduct>("list products", request).await?;
			let next = answer.next();
			let products = answer
				.data
				.into_iter()
				.map(|product| this.read_product(product));
			Paged {
				items: async_ext::try_join_all_bounded(3, products).await?,
				next,
			}
			.xok()
		})
	}

	fn get(&self, product: CatalogProductId) -> Reply<Option<CatalogProduct>> {
		let this = self.clone();
		Box::pin(async move {
			let request = Request::get(format!("products/{product}"));
			let found = this.find::<WireProduct>("get product", request);
			match found.await? {
				Some(product) => {
					this.read_product(product).await?.xsome().xok()
				}
				None => None.xok(),
			}
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::json;

	/// By the examples of <https://docs.stripe.com/api/prices/object>.
	#[beet::test]
	fn prices_only_what_is_one_amount() {
		let read = |fields: serde_json::Value| {
			let mut price = json!({
				"id": "price_mock",
				"currency": "usd",
				"billing_scheme": "per_unit",
				"custom_unit_amount": null,
				"recurring": null,
				"transform_quantity": null,
				"unit_amount": 1000,
				"unit_amount_decimal": "1000",
			});
			for (key, value) in fields.as_object().unwrap() {
				price[key] = value.clone();
			}
			serde_json::from_value::<WirePrice>(price).unwrap().read()
		};
		let unknown = |words: &str| Price::Unknown(words.into());
		read(json!({}))
			.xpect_eq(Price::Fixed(Money::parse("10.00 USD").unwrap()));
		read(json!({"unit_amount": null, "unit_amount_decimal": null,
			"custom_unit_amount": {"minimum": 50}}))
		.xpect_eq(Price::EnteredAtSale);
		read(json!({"unit_amount": null, "billing_scheme": "tiered"}))
			.xpect_eq(unknown("tiered"));
		read(json!({"unit_amount": null, "unit_amount_decimal": "0.05"}))
			.xpect_eq(unknown("0.05 USD as Stripe writes it"));
		read(json!({"currency": "kwd"}))
			.xpect_eq(unknown("1000 KWD as Stripe writes it"));
		read(json!({"recurring": {"interval": "month", "interval_count": 1}}))
			.xpect_eq(unknown("10.00 USD each month"));
		read(json!({"recurring": {"interval": "month", "interval_count": 3}}))
			.xpect_eq(unknown("10.00 USD each 3 months"));
		read(json!({"transform_quantity": {"divide_by": 5}}))
			.xpect_eq(unknown("10.00 USD for a package"));
	}
}
