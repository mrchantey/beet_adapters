//! [`WooCommerceReader`], what a reply of WooCommerce's means.
use beet::prelude::*;
use std::collections::BTreeMap;

/// Reads a refusal by the
/// [code](https://developer.woocommerce.com/docs/apis/rest-api#errors) it is
/// given.
///
/// A status alone says too little: a code whose own status is left out of its
/// data is answered as a
/// [`500`](https://developer.wordpress.org/reference/functions/rest_convert_error_to_response/),
/// ie that of a refund there is not.
#[derive(Debug, Default, Clone, Copy)]
pub struct WooCommerceReader;

/// A `WP_Error` as the API sends one.
#[derive(Deserialize)]
struct WireError {
	code: SmolStr,
	#[serde(default)]
	message: String,
	/// An object, or the bare status it was meant to have.
	#[serde(default)]
	data: Value,
}

/// What was wrong with each parameter.
#[derive(Default, Deserialize)]
struct WireErrorData {
	#[serde(default)]
	params: BTreeMap<SmolStr, Value>,
}

impl WooCommerceReader {
	/// A customer made with an address somebody has.
	const MADE_TAKEN: &'static str = "registration-error-email-exists";
	/// A customer given an address somebody has, one that is no address being
	/// refused as a parameter.
	const GIVEN_TAKEN: &'static str = "woocommerce_rest_customer_invalid_email";

	/// Whether `failure` is of an address another account of the site has.
	pub(crate) fn is_taken(failure: &ApiFailure) -> bool {
		[Self::MADE_TAKEN, Self::GIVEN_TAKEN].contains(&failure.code.as_str())
	}

	/// What a refusal of `code` is, `None` where its status says.
	fn kind(
		code: &str,
		message: &str,
		status: ApiFailureKind,
	) -> Option<ApiFailureKind> {
		match code {
			// one code for every fault of a key, told apart by its words
			"woocommerce_rest_authentication_error"
				if message.contains("does not have")
					&& message.contains("permissions") =>
			{
				ApiFailureKind::MissingScope
			}
			// of the thing asked for, and never of one it names
			"woocommerce_rest_invalid_id"
			| "woocommerce_rest_invalid_order_id"
			| "woocommerce_rest_invalid_order_refund_id"
			| "woocommerce_rest_product_invalid_id"
			| "woocommerce_rest_shop_order_invalid_id"
			| "woocommerce_rest_shop_webhook_invalid_id" => ApiFailureKind::NotFound,
			"woocommerce_rest_invalid_order_refund" => ApiFailureKind::Invalid,
			"rest_no_route" => return None,
			_ if status == ApiFailureKind::NotFound => ApiFailureKind::NotFound,
			_ => return None,
		}
		.xsome()
	}

	/// A message as text, which WordPress writes as HTML.
	fn plain(message: &str) -> String {
		let mut text = String::new();
		let mut is_tag = false;
		for char in message.chars() {
			match char {
				'<' => is_tag = true,
				'>' if is_tag => is_tag = false,
				char if !is_tag => text.push(char),
				_ => {}
			}
		}
		html_ext::decode_references(text.trim())
	}
}

impl ReplyReader for WooCommerceReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let mut failure = StatusReader.read(action, status, headers, body)?;
		let error = serde_json::from_slice::<WireError>(body).ok();
		let kind = error.and_then(|error| {
			failure.message = Self::plain(&error.message);
			failure.field = error
				.data
				.into_serde::<WireErrorData>()
				.ok()
				.and_then(|data| data.params.into_keys().next());
			let kind = Self::kind(&error.code, &failure.message, failure.kind);
			failure.code = error.code;
			kind
		});
		match (kind, failure.kind) {
			(Some(kind), _) => failure.kind = kind,
			// no route, or no API at all, and never a missing order
			(None, ApiFailureKind::NotFound) => {
				failure.kind = ApiFailureKind::Invalid;
				failure.message = "the site has no WooCommerce REST API \
				                   there: its address may be wrong, its \
				                   permalinks plain, or WooCommerce not active"
					.into();
			}
			// a key it saw and did not know is refused by another code
			(None, ApiFailureKind::Unauthorized)
				if failure.code.starts_with("woocommerce_rest_cannot_") =>
			{
				failure.message = format!(
					"{} The site saw no key: its server may drop the \
					 `Authorization` header",
					failure.message
				);
			}
			_ => {}
		}
		failure.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, body: &str) -> ApiFailure {
		WooCommerceReader
			.read(
				"get order",
				StatusCode::new(status),
				&HeaderMap::default(),
				body.as_bytes(),
			)
			.unwrap()
	}

	/// By `check_permissions` of
	/// [`WC_REST_Authentication`](https://woocommerce.github.io/code-reference/classes/WC-REST-Authentication.html).
	#[beet::test]
	fn tells_a_wrong_key_from_a_narrow_one() {
		let refused = |message: &str| {
			let body = format!(
				r#"{{"code": "woocommerce_rest_authentication_error",
				"message": "{message}", "data": {{"status": 401}}}}"#
			);
			read(401, &body).kind
		};
		refused("Consumer key is invalid.")
			.xpect_eq(ApiFailureKind::Unauthorized);
		refused("The API key provided does not have write permissions.")
			.xpect_eq(ApiFailureKind::MissingScope);
		// no key arrived at all
		read(
			401,
			r#"{"code": "woocommerce_rest_cannot_view",
			"message": "Sorry, you cannot list resources.",
			"data": {"status": 401}}"#,
		)
		.message
		.xpect_contains("`Authorization` header");
	}

	/// By `prepare_object_for_response` of
	/// [`WC_REST_Order_Refunds_V2_Controller`](https://woocommerce.github.io/code-reference/classes/WC-REST-Order-Refunds-V2-Controller.html),
	/// whose status is no part of an object.
	#[beet::test]
	fn reads_past_a_status() {
		read(
			500,
			r#"{"code": "woocommerce_rest_invalid_order_refund_id",
			"message": "Invalid order refund ID.", "data": 404}"#,
		)
		.kind
		.xpect_eq(ApiFailureKind::NotFound);
		read(
			404,
			r#"{"code": "rest_no_route",
			"message": "No route was found matching the URL and request method.",
			"data": {"status": 404}}"#,
		)
		.kind
		.xpect_eq(ApiFailureKind::Invalid);
		read(404, "<!doctype html><title>Page not found</title>")
			.message
			.xpect_contains("permalinks");
		let failure = read(
			400,
			r#"{"code": "rest_invalid_param",
			"message": "Invalid parameter(s): email",
			"data": {"status": 400, "params": {"email": "Invalid email address."}}}"#,
		);
		failure.kind.xpect_eq(ApiFailureKind::Invalid);
		failure.field.xpect_eq(Some("email".into()));
	}
}
