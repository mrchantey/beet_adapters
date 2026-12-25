//! What a store says beside its contracts: how much there is to sell.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// How many of a variant there are to sell, `null` where the store counts no
/// such variant, ie of a gift card or a download.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SquarespaceStock(
	/// The variant's id, as the catalog and a line of an order name it.
	#[param(path)]
	variant: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let stock = ProductMount::own_of::<SquarespaceClient>(&cx.caller)
		.await?
		.stock(VariantId::parse(&variant)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &stock)
}

/// How a store stands with one variant.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SquarespaceStockLevel {
	/// How many there are, `None` where it never runs out.
	pub available: Option<Decimal>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireStock {
	quantity: Decimal,
	#[serde(default)]
	is_unlimited: bool,
}

impl SquarespaceClient {
	/// How many of `variant` there are, by the
	/// [inventory](https://developers.squarespace.com/commerce-apis/inventory-overview).
	pub async fn stock(
		&self,
		variant: VariantId,
	) -> Result<Option<SquarespaceStockLevel>> {
		self.find_row::<WireStock>(
			"read stock",
			"1.0/commerce/inventory",
			variant.as_str(),
		)
		.await?
		.map(|stock| SquarespaceStockLevel {
			// kept from before it was unlimited, and no longer true
			available: (!stock.is_unlimited).then_some(stock.quantity),
		})
		.xok()
	}
}
