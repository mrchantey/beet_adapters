//! [`ShopifyReader`], what a reply of Shopify's means.
use crate::prelude::*;
use beet::prelude::*;
use serde_json::Value as Json;
use std::sync::Once;

/// Reads a refusal as the Admin API
/// [words one](https://shopify.dev/docs/api/admin-graphql/2026-10#status-and-error-codes),
/// which is nearly always a `200` with its reason in the body.
#[derive(Debug, Default, Clone, Copy)]
pub struct ShopifyReader;

impl ShopifyReader {
	/// The code of a shop closed or unpaid.
	pub(crate) const INACTIVE: &'static str = "SHOP_INACTIVE";

	/// The first of a reply's errors, which is prose alone where the request
	/// never reached the api, ie for a wrong token.
	fn error(reply: &Json) -> Option<Json> {
		match reply.get("errors")? {
			Json::Array(errors) => errors.first().cloned(),
			Json::Null => None,
			errors => Some(errors.clone()),
		}
	}

	/// The kind of an error by its own code, `None` for one that says too
	/// little.
	fn kind(code: &str, message: &str) -> Option<ApiFailureKind> {
		match code {
			"THROTTLED" => ApiFailureKind::Throttled,
			"ACCESS_DENIED" => ApiFailureKind::MissingScope,
			Self::INACTIVE => ApiFailureKind::Forbidden,
			"INTERNAL_SERVER_ERROR" => ApiFailureKind::Unavailable,
			// a customer's own details, which an app is approved for one by
			// one, are refused with no code
			"" if message.contains("not approved to") => {
				ApiFailureKind::MissingScope
			}
			// the rest name a fault in the document or what filled it
			_ => return None,
		}
		.xsome()
	}

	/// When the points a throttled query asked for will be there, by its
	/// [cost](https://shopify.dev/docs/apps/build/apis/graphql-admin/rate-limits).
	fn retry_at(reply: &Json) -> Option<Timestamp> {
		let cost = reply.pointer("/extensions/cost")?;
		let asked = cost.get("requestedQueryCost")?.as_f64()?;
		let throttle = cost.get("throttleStatus")?;
		let held = throttle.get("currentlyAvailable")?.as_f64()?;
		let a_second = throttle.get("restoreRate")?.as_f64()?;
		if a_second <= 0. {
			return None;
		}
		let wait = ((asked - held) / a_second).ceil().max(1.);
		(Timestamp::now() + Duration::from_secs(wait as u64)).xsome()
	}

	/// What a refund says of its
	/// [key](https://shopify.dev/docs/api/usage/idempotent-requests), the one
	/// refusal among a mutation's own that is no fault of what was asked.
	fn refund_key(reply: &Json) -> Option<ApiFailure> {
		reply
			.pointer("/data/refundCreate/userErrors")?
			.as_array()?
			.iter()
			.filter_map(|error| error.get("message")?.as_str())
			.find_map(|message| {
				let kind = if message.contains("currently in progress") {
					ApiFailureKind::Unavailable
				} else if message.contains("same idempotency key") {
					ApiFailureKind::Conflict
				} else {
					return None;
				};
				ApiFailure::new(kind, message).xsome()
			})
	}

	/// Say once that Shopify answers as another version than was asked for,
	/// which it does once a version is a year old.
	fn check_version(headers: &HeaderMap) {
		static SAID: Once = Once::new();
		let Some(served) = headers.first_raw("x-shopify-api-version") else {
			return;
		};
		if served != ShopifyAccount::VERSION {
			SAID.call_once(|| {
				warn!(
					"Shopify answers as its version {served}, {} being past \
					 its year: a field may have changed",
					ShopifyAccount::VERSION
				);
			});
		}
	}
}

impl ReplyReader for ShopifyReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		Self::check_version(headers);
		let refused = StatusReader.read(action, status, headers, body);
		let reply = serde_json::from_slice::<Json>(body).unwrap_or_default();
		// 1. refused before the api was asked
		if let Some(mut failure) = refused {
			failure.kind = match status.as_u16() {
				// unpaid, locked, or turned away as malicious
				402 | 423 | 430 => ApiFailureKind::Forbidden,
				_ => failure.kind,
			};
			if let Some(Json::String(message)) = Self::error(&reply) {
				failure.message = message;
			}
			return failure.xsome();
		}
		// 2. refused by it, data beside an error being for its caller to weigh.
		// A field that failed is `null`, so data of nothing else holds none
		let holds_data = reply
			.get("data")
			.and_then(Json::as_object)
			.is_some_and(|data| data.values().any(|value| !value.is_null()));
		if holds_data {
			return Self::refund_key(&reply);
		}
		let error = Self::error(&reply)?;
		let message = error["message"]
			.as_str()
			.or(error.as_str())
			.unwrap_or_default();
		let code = error
			.pointer("/extensions/code")
			.and_then(Json::as_str)
			.unwrap_or_default();
		let kind = Self::kind(code, message).unwrap_or(ApiFailureKind::Invalid);
		ApiFailure {
			code: code.into(),
			retry_at: match kind {
				ApiFailureKind::Throttled => Self::retry_at(&reply),
				_ => None,
			},
			..ApiFailure::new(kind, message)
		}
		.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::json;

	fn read(status: u16, body: Json) -> Option<ApiFailure> {
		ShopifyReader.read(
			"GetOrder",
			StatusCode::new(status),
			&HeaderMap::default(),
			body.to_string().as_bytes(),
		)
	}

	fn kind(status: u16, body: Json) -> ApiFailureKind {
		read(status, body).unwrap().kind
	}

	/// By the examples of <https://shopify.dev/docs/api/admin-graphql/2026-10#status-and-error-codes>.
	#[beet::test]
	fn reads_a_code_in_a_reply_that_succeeded() {
		for (code, expected) in [
			("THROTTLED", ApiFailureKind::Throttled),
			("ACCESS_DENIED", ApiFailureKind::MissingScope),
			("SHOP_INACTIVE", ApiFailureKind::Forbidden),
			("INTERNAL_SERVER_ERROR", ApiFailureKind::Unavailable),
			("MAX_COST_EXCEEDED", ApiFailureKind::Invalid),
			("undefinedField", ApiFailureKind::Invalid),
		] {
			let error = json!({
				"errors": [{
					"message": "Sorry",
					"extensions": { "code": code },
				}],
			});
			let failure = read(200, error).unwrap();
			(failure.kind, failure.code.as_str()).xpect_eq((expected, code));
		}
	}

	#[beet::test]
	fn reads_a_status_first() {
		let prose = json!({ "errors": "[API] Invalid API key" });
		let failure = read(401, prose).unwrap();
		failure.kind.xpect_eq(ApiFailureKind::Unauthorized);
		failure.message.xpect_eq("[API] Invalid API key");
		for status in [402, 403, 423, 430] {
			kind(status, json!({})).xpect_eq(ApiFailureKind::Forbidden);
		}
		kind(503, json!({})).xpect_eq(ApiFailureKind::Unavailable);
	}

	/// The wait is for the points that are short, at the rate they return.
	#[beet::test]
	fn waits_for_its_points() {
		let failure = read(
			200,
			json!({
				"errors": [{
					"message": "Throttled",
					"extensions": { "code": "THROTTLED" },
				}],
				"extensions": { "cost": {
					"requestedQueryCost": 502,
					"actualQueryCost": null,
					"throttleStatus": {
						"maximumAvailable": 1000.0,
						"currentlyAvailable": 2,
						"restoreRate": 50.0,
					},
				} },
			}),
		)
		.unwrap();
		let wait =
			failure.retry_at.unwrap().millis() - Timestamp::now().millis();
		(9_000..=10_000).contains(&wait).xpect_true();
	}

	/// An error beside data is no refusal of the whole.
	#[beet::test]
	fn leaves_data_to_its_caller() {
		read(
			200,
			json!({
				"data": { "order": { "email": null } },
				"errors": [{ "message": "hidden" }],
			}),
		)
		.xpect_none();
	}

	/// A mutation that failed answers its own field empty, which is no data.
	#[beet::test]
	fn reads_an_emptied_field_as_refused() {
		for (code, expected) in [
			("ACCESS_DENIED", ApiFailureKind::MissingScope),
			("INTERNAL_SERVER_ERROR", ApiFailureKind::Unavailable),
		] {
			let reply = json!({
				"data": { "refundCreate": null },
				"errors": [{
					"message": "Sorry",
					"extensions": { "code": code },
				}],
			});
			kind(200, reply).xpect_eq(expected);
		}
		read(200, json!({ "data": { "order": null } })).xpect_none();
	}

	/// A refund still at work is asked for again, and a key is of one refund.
	#[beet::test]
	fn reads_what_a_key_is_refused_for() {
		let refund = |message: &str| {
			json!({ "data": { "refundCreate": {
				"refund": null,
				"userErrors": [{ "field": null, "message": message }],
			} } })
		};
		kind(
			200,
			refund("This request is currently in progress, please try again."),
		)
		.xpect_eq(ApiFailureKind::Unavailable);
		kind(
			200,
			refund(
				"The same idempotency key cannot be used with different \
				 operation parameters.",
			),
		)
		.xpect_eq(ApiFailureKind::Conflict);
		read(200, refund("Refund amount is too large")).xpect_none();
	}
}
