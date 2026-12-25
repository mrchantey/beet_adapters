//! What Square says beside its contracts: how much there is to sell.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// How many of a variant the location has to sell, `null` where there is no
/// such variant.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SquareStock(
	/// The variant's id, as the catalog and a line of an order name it.
	#[param(path)]
	variant: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let stock = ProductMount::own_of::<SquareClient>(&cx.caller)
		.await?
		.stock(VariantId::parse(&variant)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &stock)
}

/// What the location holds of a variant.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SquareStockLevel {
	/// What the seller calls the location.
	pub place: SmolStr,
	/// To sell now, below nothing where more was sold than there was.
	pub available: Decimal,
}

/// A [count](https://developer.squareup.com/reference/square/objects/InventoryCount).
#[derive(Deserialize)]
struct WireCount {
	state: SmolStr,
	quantity: SmolStr,
}

impl SquareClient {
	/// How many of `variant` the location has to sell.
	///
	/// # Errors
	/// Errors for one whose stock the seller does not count, whose number would
	/// mean nothing.
	pub async fn stock(
		&self,
		variant: VariantId,
	) -> Result<Option<SquareStockLevel>> {
		let Some(data) = self
			.find_object(variant.as_str())
			.await?
			.and_then(|object| object.item_variation_data)
		else {
			return None.xok();
		};
		if !data.is_counted(&self.location) {
			bevybail!(
				"the seller does not count the stock of variant `{variant}`"
			);
		}
		let listing = Listing::search(
			"read stock",
			"v2/inventory/counts/batch-retrieve",
			json!({
				"catalog_object_ids": [variant],
				"location_ids": [self.location],
				"states": ["IN_STOCK"],
			}),
		);
		// one never counted has none
		let available = self
			.all::<WireCount>(&listing)
			.await?
			.into_iter()
			.find(|count| count.state == "IN_STOCK")
			.map(|count| Decimal::parse(&count.quantity))
			.transpose()?
			.unwrap_or_default();
		SquareStockLevel {
			place: self.place().await?.name,
			available,
		}
		.xsome()
		.xok()
	}
}
