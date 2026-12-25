//! What a shop says beside its contracts: how much there is to sell.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// How many of a variant there are to sell, `null` where there is no such
/// variant.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn WooCommerceStock(
	/// The variant's id, as the catalog and a line of an order name it.
	#[param(path)]
	variant: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let stock = ProductMount::own_of::<WooCommerceShop>(&cx.caller)
		.await?
		.stock(VariantId::parse(&variant)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &stock)
}

/// How a shop stands with one variant.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct WooCommerceStockLevel {
	/// How many there are, below nothing where more was sold than there was,
	/// and `None` where the shop does not count them.
	pub available: Option<Decimal>,
	/// `instock`, `outofstock` or `onbackorder`, which a person says of what is
	/// not counted.
	pub status: SmolStr,
}

#[derive(Deserialize)]
struct WireStock {
	stock_quantity: Option<Decimal>,
	stock_status: SmolStr,
}

impl WooCommerceShop {
	/// How many of `variant` there are, those of the whole product where the
	/// shop counts no variation by itself.
	pub async fn stock(
		&self,
		variant: VariantId,
	) -> Result<Option<WooCommerceStockLevel>> {
		let Some(id) = WireId::read(variant.as_str()) else {
			return None.xok();
		};
		// a variation answers to its own id here, as its webhooks are read
		let request = Request::get(format!("products/{id}"))
			.with_param("_fields", "id,stock_quantity,stock_status");
		self.find::<WireStock>("read stock", request)
			.await?
			.map(|stock| WooCommerceStockLevel {
				available: stock.stock_quantity,
				status: stock.stock_status,
			})
			.xok()
	}
}
