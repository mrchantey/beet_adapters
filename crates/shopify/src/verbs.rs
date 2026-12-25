//! What Shopify says beside its contracts: how much there is to sell.
use crate::documents;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// How many of a variant there are to sell at each place the shop keeps it,
/// `null` where there is no such variant.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn ShopifyStock(
	/// The variant's id, as the catalog and a line of an order name it.
	#[param(path)]
	variant: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let stock = ProductMount::own_of::<ShopifyClient>(&cx.caller)
		.await?
		.stock(VariantId::parse(&variant)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &stock)
}

/// What one place holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ShopifyStockLevel {
	/// What the shop calls it.
	pub place: SmolStr,
	/// To sell now, below nothing where more was sold than there was.
	pub available: Decimal,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireStock {
	product_variant: Option<WireStockVariant>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireStockVariant {
	inventory_item: WireInventoryItem,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireInventoryItem {
	tracked: bool,
	inventory_levels: Connection<WireLevel>,
}

#[derive(Deserialize)]
struct WireLevel {
	location: WirePlace,
	quantities: Vec<WireQuantity>,
}

#[derive(Deserialize)]
struct WirePlace {
	name: SmolStr,
}

#[derive(Deserialize)]
struct WireQuantity {
	quantity: i64,
}

impl ShopifyClient {
	/// How many of `variant` each place has to sell.
	///
	/// # Errors
	/// Errors for one whose stock the shop does not count, whose number would
	/// mean nothing.
	pub async fn stock(
		&self,
		variant: VariantId,
	) -> Result<Option<Vec<ShopifyStockLevel>>> {
		let mut levels = Vec::new();
		let mut page = None;
		loop {
			let answer = self
				.graph
				.read::<WireStock>(
					documents::READ_STOCK,
					value!({
						"id": Gid::write("ProductVariant", &variant),
						"after": PageInfo::after(page.as_ref()),
					}),
				)
				.await?;
			let Some(found) = answer.product_variant else {
				return None.xok();
			};
			let item = found.inventory_item;
			if !item.tracked {
				bevybail!(
					"the shop does not count the stock of variant `{variant}`"
				);
			}
			for level in item.inventory_levels.nodes {
				let available = level
					.quantities
					.iter()
					.map(|quantity| quantity.quantity)
					.sum::<i64>();
				levels.push(ShopifyStockLevel {
					place: level.location.name,
					available: Decimal::parse(&available.to_string())?,
				});
			}
			page = item.inventory_levels.page_info.next();
			if page.is_none() {
				return Some(levels).xok();
			}
		}
	}
}
