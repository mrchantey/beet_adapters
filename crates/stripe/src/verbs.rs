//! What Stripe says beside its contracts: a payment whole.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// One payment as Stripe has it, ie its method, metadata and why it was
/// refused, `null` where there is none. The secret its buyer pays by is left
/// out.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn StripePayment(
	/// The payment's id, ie `pi_3MtwBw`.
	#[param(path)]
	payment: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let payment = PaymentId::parse(&payment)?;
	let payment = ProductMount::own_of::<StripeClient>(&cx.caller)
		.await?
		.find::<serde_json::Value>(
			"get payment",
			Request::get(format!("payment_intents/{payment}"))
				.with_param("expand[]", "latest_charge"),
		)
		.await?
		.map(StripeClient::without_secrets);
	MediaBytes::serialize(MediaType::Json, &payment)
}

impl StripeClient {
	/// `value` less every `client_secret` in it, with which anyone could finish
	/// the payment.
	fn without_secrets(value: serde_json::Value) -> serde_json::Value {
		match value {
			serde_json::Value::Object(fields) => fields
				.into_iter()
				.filter(|(key, _)| key != "client_secret")
				.map(|(key, value)| (key, Self::without_secrets(value)))
				.collect(),
			serde_json::Value::Array(items) => {
				items.into_iter().map(Self::without_secrets).collect()
			}
			value => value,
		}
	}
}
