//! The [items](https://developer.squareup.com/reference/square/catalog-api) of
//! a [`SquareClient`]'s seller, priced as its location sells them.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;
use std::collections::BTreeMap;

/// An item, or a variation of one.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireObject {
	pub id: SmolStr,
	pub updated_at: WireTime,
	#[serde(default)]
	pub is_deleted: bool,
	#[serde(default = "WireObject::everywhere")]
	present_at_all_locations: bool,
	#[serde(default)]
	present_at_location_ids: Vec<SmolStr>,
	#[serde(default)]
	absent_at_location_ids: Vec<SmolStr>,
	pub item_data: Option<WireItem>,
	pub item_variation_data: Option<WireVariation>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireItem {
	#[serde(default)]
	pub name: SmolStr,
	#[serde(default)]
	is_archived: bool,
	#[serde(default)]
	pub variations: Vec<WireObject>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireVariation {
	item_id: Option<SmolStr>,
	#[serde(default)]
	pub name: SmolStr,
	sku: Option<SmolStr>,
	#[serde(flatten)]
	price: WirePrice,
	#[serde(default)]
	location_overrides: Vec<WireOverride>,
	#[serde(default)]
	track_inventory: bool,
	/// Milliseconds, of one that is a service.
	#[serde(default)]
	pub service_duration: i64,
	#[serde(default)]
	pub available_for_booking: bool,
	pub no_show_fee: Option<WireMoney>,
}

#[derive(Debug, Clone, Deserialize)]
struct WirePrice {
	pricing_type: Option<SmolStr>,
	price_money: Option<WireMoney>,
}

/// What one location has of its own.
#[derive(Debug, Clone, Deserialize)]
struct WireOverride {
	location_id: SmolStr,
	#[serde(flatten)]
	price: WirePrice,
	track_inventory: Option<bool>,
}

impl WirePrice {
	/// `None` where it says none.
	fn read(&self) -> Result<Option<Price>> {
		match (self.pricing_type.as_deref(), &self.price_money) {
			(Some("VARIABLE_PRICING"), _) => Some(Price::EnteredAtSale),
			(_, Some(price)) => Some(Price::Fixed(price.read()?)),
			(Some(kind), None) => Some(Price::Unknown(kind.into())),
			(None, None) => None,
		}
		.xok()
	}
}

impl WireVariation {
	fn here(&self, location: &str) -> Option<&WireOverride> {
		self.location_overrides
			.iter()
			.find(|held| held.location_id == location)
	}

	fn price(&self, location: &str) -> Result<Price> {
		let here = match self.here(location) {
			Some(held) => held.price.read()?,
			None => None,
		};
		match here {
			Some(price) => price,
			None => self
				.price
				.read()?
				.unwrap_or_else(|| Price::Unknown("no price".into())),
		}
		.xok()
	}

	/// Whether the seller counts how many `location` has.
	pub fn is_counted(&self, location: &str) -> bool {
		self.here(location)
			.and_then(|held| held.track_inventory)
			.unwrap_or(self.track_inventory)
	}
}

impl WireObject {
	fn everywhere() -> bool { true }

	/// Whether `location` has it.
	pub fn is_at(&self, location: &SmolStr) -> bool {
		match self.present_at_all_locations {
			true => !self.absent_at_location_ids.contains(location),
			false => self.present_at_location_ids.contains(location),
		}
	}

	/// `None` for anything but an item, ie a discount, and for one removed.
	fn product(self, location: &SmolStr) -> Result<Option<CatalogProduct>> {
		let is_here = self.is_at(location);
		let Some(item) = self.item_data.filter(|_| !self.is_deleted) else {
			return None.xok();
		};
		// 1. those sold here, or all where the item is not
		let (here, elsewhere) = item
			.variations
			.iter()
			.partition::<Vec<_>, _>(|variation| variation.is_at(location));
		let is_sold = is_here && !here.is_empty();
		let variations = match is_sold {
			true => here,
			false => here.into_iter().chain(elsewhere).collect(),
		};
		// 2. each at this location's price
		let mut variants = Vec::new();
		for variation in variations {
			let Some(data) = &variation.item_variation_data else {
				continue;
			};
			variants.push(ProductVariant {
				id: VariantId::parse(&variation.id)?,
				name: match data.name.is_empty() {
					true => item.name.clone(),
					false => data.name.clone(),
				},
				sku: data.sku.clone().filter(|sku| !sku.is_empty()),
				price: data.price(location)?,
			});
		}
		if variants.is_empty() {
			bevybail!(
				"Square's item `{}` has no variation, which each item has",
				self.id
			);
		}
		CatalogProduct {
			id: CatalogProductId::parse(&self.id)?,
			name: item.name,
			is_offered: is_sold && !item.is_archived,
			variants,
		}
		.xsome()
		.xok()
	}
}

impl SquareClient {
	/// Every item changed at or after `since`, removed ones too, and when it or
	/// a variation of it last did: one repriced is told as itself alone, its
	/// item standing as it was.
	pub(crate) async fn changed_items(
		&self,
		since: Timestamp,
	) -> Result<BTreeMap<SmolStr, (Timestamp, Option<WireObject>)>> {
		// what changed after a time, and not at it
		let begin = Timestamp::from_millis(since.millis() - 1);
		let listing = Listing::search(
			"list changed items",
			"v2/catalog/search",
			json!({
				"object_types": ["ITEM", "ITEM_VARIATION"],
				"include_deleted_objects": true,
				"begin_time": begin.format_iso8601(),
				"limit": 1_000,
			}),
		);
		let mut changed = BTreeMap::new();
		for object in self.all::<WireObject>(&listing).await? {
			let time = object.updated_at.0;
			if time < since {
				continue;
			}
			let item = match &object.item_variation_data {
				Some(variation) => variation.item_id.clone(),
				None => Some(object.id.clone()),
			};
			let Some(item) = item else { continue };
			let held = changed.entry(item).or_insert((time, None));
			held.0 = held.0.max(time);
			if object.item_variation_data.is_none() {
				held.1 = Some(object);
			}
		}
		changed.xok()
	}

	/// The items of these ids, one removed left out.
	async fn items(&self, ids: Vec<SmolStr>) -> Result<Vec<WireObject>> {
		let mut items = Vec::new();
		for ids in ids.chunks(1_000) {
			let listing = Listing::search(
				"read items",
				"v2/catalog/batch-retrieve",
				json!({ "object_ids": ids }),
			);
			items.extend(self.all::<WireObject>(&listing).await?);
		}
		items.xok()
	}

	pub(crate) async fn find_object(
		&self,
		id: &str,
	) -> Result<Option<WireObject>> {
		self.find::<WireOne<WireObject>>("get item", "v2/catalog/object", id)
			.await?
			.map(|found| found.item)
			.filter(|object| !object.is_deleted)
			.xok()
	}

	/// Every item there is.
	pub(crate) fn every_item() -> Listing {
		Listing::get("list items", "v2/catalog/list").with("types", "ITEM")
	}
}

impl CatalogProvider for SquareClient {
	fn lacks(&self, _: CatalogAbility) -> Option<&'static str> { None }

	fn list(
		&self,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Reply<Paged<CatalogProduct>> {
		let this = self.clone();
		Box::pin(async move {
			let found = match since {
				None => {
					this.page::<WireObject>(&Self::every_item(), page.as_ref())
						.await?
				}
				// whole, so an item is told once whatever of it changed
				Some(since) => {
					let mut items = Vec::new();
					let mut unread = Vec::new();
					for (id, (_, item)) in this.changed_items(since).await? {
						match item {
							Some(item) => items.push(item),
							None => unread.push(id),
						}
					}
					items.extend(this.items(unread).await?);
					Paged::whole(items)
				}
			};
			let mut items = Vec::new();
			for item in found.items {
				items.extend(item.product(&this.location)?);
			}
			Paged {
				items,
				next: found.next,
			}
			.xok()
		})
	}

	fn get(&self, product: CatalogProductId) -> Reply<Option<CatalogProduct>> {
		let this = self.clone();
		Box::pin(async move {
			match this.find_object(product.as_str()).await? {
				Some(object) => object.product(&this.location),
				None => None.xok(),
			}
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn price(rest: serde_json::Value) -> Price {
		serde_json::from_value::<WireVariation>(rest)
			.unwrap()
			.price("HERE")
			.unwrap()
	}

	/// A location's own price is the price there, and one that only counts its
	/// stock has none of its own.
	#[beet::test]
	fn prices_as_the_location_does() {
		let usd = |amount: i64| json!({ "amount": amount, "currency": "USD" });
		let fixed = |amount: i64| {
			Price::Fixed(Money::from_minor_units(
				amount,
				Currency::parse("USD").unwrap(),
			))
		};
		let sold = |held: serde_json::Value| {
			price(json!({
				"pricing_type": "FIXED_PRICING",
				"price_money": usd(500),
				"location_overrides": [held],
			}))
		};
		sold(json!({ "location_id": "THERE", "price_money": usd(900) }))
			.xpect_eq(fixed(500));
		sold(json!({ "location_id": "HERE", "price_money": usd(900) }))
			.xpect_eq(fixed(900));
		sold(json!({ "location_id": "HERE", "track_inventory": true }))
			.xpect_eq(fixed(500));
		sold(json!({
			"location_id": "HERE",
			"pricing_type": "VARIABLE_PRICING",
		}))
		.xpect_eq(Price::EnteredAtSale);
		price(json!({})).xpect_eq(Price::Unknown("no price".into()));
	}
}
