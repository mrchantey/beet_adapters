//! What LINE does beside its contract: the month's count.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// How many messages the account's plan sends this month, and about how many it
/// has, each person a push reaches being one.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn LineQuotaRead(
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let quota = ProductMount::own_of::<LineClient>(&cx.caller)
		.await?
		.quota()
		.await?;
	MediaBytes::serialize(MediaType::Json, &quota)
}
