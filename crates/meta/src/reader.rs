//! [`MetaReader`], what a refusal of Meta's means.
use beet::prelude::*;
use std::collections::BTreeMap;

/// Reads a refusal of the Graph API by the code in its body, no page saying
/// which status comes with which
/// ([Handle errors](https://developers.facebook.com/docs/graph-api/guides/error-handling)).
///
/// | Code | Kind |
/// |---|---|
/// | 0, 102, 104, 190 | [`Unauthorized`](ApiFailureKind::Unauthorized) |
/// | 10, 200 to 299, 131005 | [`MissingScope`](ApiFailureKind::MissingScope) |
/// | 3, 25, 368, 551, 130403, 130497, 1 with subcode 2853006, 4 with subcode 2207051, 10 with subcode 1893063, 100 with subcode 2534037, 131026, 131030, 131031, 131037, 131042, 131045, 131049, 131050, 130472, 131063, 131064, 131066, 133010, a [closed conversation](Self::is_past_window) | [`Forbidden`](ApiFailureKind::Forbidden) |
/// | 4, 17, 32, 341, 613, 80000 to 80014, 130429, 131048, 131056, 133016 | [`Throttled`](ApiFailureKind::Throttled) |
/// | 9 | [`QuotaSpent`](ApiFailureKind::QuotaSpent) |
/// | -2, -1, 1, 2, 131000, 131016, 131057, 133004, 2494100 | [`Unavailable`](ApiFailureKind::Unavailable) |
/// | 506 | [`Conflict`](ApiFailureKind::Conflict) |
/// | 24, 33, 100 with subcode 33 or 2018001 | [`NotFound`](ApiFailureKind::NotFound) |
/// | 100, 131008, 131009, 131051, 131053, 1 with subcode 2207057, 200 with subcode 2069030, 2069031 or 2069033 | [`Invalid`](ApiFailureKind::Invalid) |
/// | any other | as its status reads |
///
/// Subcode 33 is what the API answers for an id that is not there, or not the
/// token's to see, and is on no page.
///
/// A failure's code is the two together, ie `100/33`, or the code alone.
#[derive(Debug, Default, Clone, Copy)]
pub struct MetaReader;

/// What a refusal's body holds.
#[derive(Deserialize)]
struct MetaRefusal {
	error: MetaError,
}

#[derive(Deserialize)]
struct MetaError {
	#[serde(default)]
	message: String,
	/// Below zero for some of Instagram's.
	code: Option<i64>,
	error_subcode: Option<u32>,
	/// What to show a person, more exact than the message where there is one.
	error_user_msg: Option<String>,
	/// WhatsApp's own, whose `details` say what the message does not.
	error_data: Option<serde_json::Value>,
}

/// One use of a business, in the header beside each of its replies.
#[derive(Deserialize)]
struct MetaUsage {
	/// Whole minutes until it may be asked again, zero where it may be now.
	#[serde(default)]
	estimated_time_to_regain_access: u64,
}

impl MetaError {
	/// The unsupported endpoints, fields and features a permission code is
	/// given to ([Pages error codes](https://developers.facebook.com/documentation/pages-api/error-codes)).
	const UNSUPPORTED: [u32; 3] = [2069030, 2069031, 2069033];
	/// The person behind the token may not see what was asked for (the same
	/// page).
	const NO_ROLE: u32 = 2853006;
	/// The time to answer somebody ran out
	/// ([Messenger error codes](https://developers.facebook.com/docs/messenger-platform/reference/send-api/error-codes)).
	const PAST_WINDOW: [u32; 3] = [2018278, 2018065, 2534022];
	/// The person cannot be written to, by their own settings, their region's
	/// rules or another app holding the conversation (the same page).
	const UNREACHABLE: [u32; 4] = [2018108, 2018300, 2018336, 1545041];
	/// The Page is restricted from sending for a while, for going against the
	/// messaging policies (the same page).
	const RESTRICTED: u32 = 1893063;
	/// Another app owns the conversation (the same page).
	const NOT_OWNER: u32 = 2534037;

	/// A reel's thumbnail offset is outside its video, which the code alone
	/// does not say
	/// ([Instagram error codes](https://developers.facebook.com/documentation/instagram-platform/instagram-graph-api/reference/error-codes)).
	const THUMB_OFFSET: u32 = 2207057;

	/// Instagram takes the act for spam, however long it is waited
	/// ([Instagram error codes](https://developers.facebook.com/documentation/instagram-platform/instagram-graph-api/reference/error-codes)).
	const SPAM: u32 = 2207051;

	/// A day has gone since the person last wrote
	/// ([WhatsApp error codes](https://developers.facebook.com/documentation/business-messaging/whatsapp/support/error-codes),
	/// as is each code past 130000).
	const REENGAGEMENT: i64 = 131047;

	/// `None` for a code its status explains.
	fn kind(&self) -> Option<ApiFailureKind> {
		let subcode = self.error_subcode.unwrap_or_default();
		match self.code? {
			// 0 is a user who could not be authenticated (WhatsApp's page)
			0 | 102 | 104 | 190 => ApiFailureKind::Unauthorized,
			200 if Self::UNSUPPORTED.contains(&subcode) => {
				ApiFailureKind::Invalid
			}
			10 | 200
				if Self::PAST_WINDOW.contains(&subcode)
					|| Self::UNREACHABLE.contains(&subcode) =>
			{
				ApiFailureKind::Forbidden
			}
			10 if subcode == Self::RESTRICTED => ApiFailureKind::Forbidden,
			100 if subcode == Self::NOT_OWNER => ApiFailureKind::Forbidden,
			10 | 200..=299 | 131005 => ApiFailureKind::MissingScope,
			1 if subcode == Self::NO_ROLE => ApiFailureKind::Forbidden,
			1 if subcode == Self::THUMB_OFFSET => ApiFailureKind::Invalid,
			4 if subcode == Self::SPAM => ApiFailureKind::Forbidden,
			// 25 is an account Instagram restricts
			3 | 25 | 368 | 551 => ApiFailureKind::Forbidden,
			// by the person's settings, their client or their country
			130403 | 130497 | 131026 | 131049 | 131050 | Self::REENGAGEMENT => {
				ApiFailureKind::Forbidden
			}
			// by what the business has yet to set up, pay for or put right
			131030 | 131031 | 131037 | 131042 | 131045 | 133010 => {
				ApiFailureKind::Forbidden
			}
			// marketing held back, or a limit set on the account's templates
			130472 | 131063 | 131064 | 131066 => ApiFailureKind::Forbidden,
			// a day's posts
			9 => ApiFailureKind::QuotaSpent,
			4
			| 17
			| 32
			| 341
			| 613
			| 80000..=80014
			| 130429
			| 131048
			| 131056
			| 133016 => ApiFailureKind::Throttled,
			// 2494100 is a number in maintenance
			-2 | -1 | 1 | 2 | 131000 | 131016 | 131057 | 133004 | 2494100 => {
				ApiFailureKind::Unavailable
			}
			506 => ApiFailureKind::Conflict,
			// a container that lapsed, or was never made
			24 => ApiFailureKind::NotFound,
			// a phone number since deleted
			33 => ApiFailureKind::NotFound,
			100 if matches!(subcode, 33 | 2018001) => ApiFailureKind::NotFound,
			100 | 131008 | 131009 | 131051 | 131053 => ApiFailureKind::Invalid,
			_ => return None,
		}
		.xsome()
	}

	fn code(&self) -> SmolStr {
		match (self.code, self.error_subcode) {
			(None, _) => default(),
			(Some(code), None) => format!("{code}").into(),
			(Some(code), Some(subcode)) => format!("{code}/{subcode}").into(),
		}
	}

	fn message(self) -> String {
		let details = self
			.error_data
			.as_ref()
			.and_then(|data| data.get("details")?.as_str())
			.filter(|details| !details.is_empty());
		match (self.error_user_msg, details) {
			(Some(message), _) if !message.is_empty() => message,
			(_, Some(details)) => format!("{}: {details}", self.message),
			_ => self.message,
		}
	}
}

impl MetaReader {
	/// Whether `code`, a failure's, says that nothing may be sent until the
	/// other side writes again.
	pub fn is_past_window(code: &str) -> bool {
		code.split('/').next()
			== Some(MetaError::REENGAGEMENT.to_string().as_str())
			|| MetaError::PAST_WINDOW
				.iter()
				.any(|subcode| code == format!("10/{subcode}"))
	}

	/// When to ask again, by the longest wait of a business's uses
	/// ([Rate limits](https://developers.facebook.com/docs/graph-api/overview/rate-limiting#headers-2)).
	/// `None` for a limit of the app's own, whose header names no time.
	fn retry_at(headers: &HeaderMap) -> Option<Timestamp> {
		let usage = headers.first_raw("x-business-use-case-usage")?;
		let minutes =
			serde_json::from_str::<BTreeMap<SmolStr, Vec<MetaUsage>>>(usage)
				.ok()?
				.into_values()
				.flatten()
				.map(|usage| usage.estimated_time_to_regain_access)
				.max()
				.filter(|minutes| *minutes > 0)?;
		(Timestamp::now() + Duration::from_secs(minutes * 60)).xsome()
	}
}

impl ReplyReader for MetaReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let mut failure = StatusReader.read(action, status, headers, body)?;
		let Ok(MetaRefusal { error }) = serde_json::from_slice(body) else {
			return Some(failure);
		};
		failure.kind = error.kind().unwrap_or(failure.kind);
		failure.code = error.code();
		if failure.kind == ApiFailureKind::Throttled {
			failure.retry_at = Self::retry_at(headers).or(failure.retry_at);
		}
		let message = error.message();
		if !message.is_empty() {
			failure.message = message;
		}
		Some(failure)
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(
		code: i64,
		subcode: Option<u32>,
		usage: Option<&str>,
	) -> ApiFailure {
		let mut headers = HeaderMap::new();
		if let Some(usage) = usage {
			headers.set_raw("X-Business-Use-Case-Usage", usage);
		}
		let body = serde_json::json!({"error": {
			"message": "No.", "type": "OAuthException", "code": code,
			"error_subcode": subcode, "fbtrace_id": "EJplcsCHuLu",
		}});
		MetaReader
			.read(
				"get post",
				StatusCode::BAD_REQUEST,
				&headers,
				body.to_string().as_bytes(),
			)
			.unwrap()
	}

	/// One status is many things, which the code tells apart.
	#[beet::test]
	fn reads_by_code() {
		for (code, subcode, kind) in [
			(190, Some(463), ApiFailureKind::Unauthorized),
			(10, None, ApiFailureKind::MissingScope),
			(283, None, ApiFailureKind::MissingScope),
			(200, Some(2069030), ApiFailureKind::Invalid),
			(368, None, ApiFailureKind::Forbidden),
			(1, Some(2853006), ApiFailureKind::Forbidden),
			(1, None, ApiFailureKind::Unavailable),
			(1, Some(2207057), ApiFailureKind::Invalid),
			(80001, None, ApiFailureKind::Throttled),
			(506, None, ApiFailureKind::Conflict),
			(100, None, ApiFailureKind::Invalid),
			(100, Some(33), ApiFailureKind::NotFound),
			(100, Some(2018001), ApiFailureKind::NotFound),
			(10, Some(2018278), ApiFailureKind::Forbidden),
			(10, Some(1893063), ApiFailureKind::Forbidden),
			(100, Some(2534037), ApiFailureKind::Forbidden),
			(200, Some(1545041), ApiFailureKind::Forbidden),
			(200, Some(2018028), ApiFailureKind::MissingScope),
			// on no page, so as a `400` reads
			(324, None, ApiFailureKind::Invalid),
			// Instagram's own
			(-1, Some(2207001), ApiFailureKind::Unavailable),
			(4, None, ApiFailureKind::Throttled),
			(4, Some(2207051), ApiFailureKind::Forbidden),
			(9, Some(2207042), ApiFailureKind::QuotaSpent),
			(24, Some(2207008), ApiFailureKind::NotFound),
			(36003, Some(2207009), ApiFailureKind::Invalid),
			// WhatsApp's own
			(131005, None, ApiFailureKind::MissingScope),
			(131047, None, ApiFailureKind::Forbidden),
			(131056, None, ApiFailureKind::Throttled),
			(131057, None, ApiFailureKind::Unavailable),
			(0, None, ApiFailureKind::Unauthorized),
			(130472, None, ApiFailureKind::Forbidden),
			(131063, None, ApiFailureKind::Forbidden),
			(131064, None, ApiFailureKind::Forbidden),
			(131066, None, ApiFailureKind::Forbidden),
			(133016, None, ApiFailureKind::Throttled),
			(2494100, None, ApiFailureKind::Unavailable),
			(33, None, ApiFailureKind::NotFound),
		] {
			read(code, subcode, None).kind.xpect_eq(kind);
		}
		let failure = read(100, Some(33), None);
		failure.code.xpect_eq("100/33");
		failure.message.xpect_eq("No.");
	}

	#[beet::test]
	fn waits_as_long_as_a_business_must() {
		let usage = |minutes: u32| {
			format!(
				r#"{{"66782684": [{{"type": "pages", "call_count": 100,
				"total_cputime": 20, "total_time": 20,
				"estimated_time_to_regain_access": {minutes}}}]}}"#
			)
		};
		let wait = read(80001, None, Some(&usage(19)))
			.retry_at
			.unwrap()
			.millis() - Timestamp::now().millis();
		(18 * 60_000..=19 * 60_000).contains(&wait).xpect_true();
		read(80001, None, Some(&usage(0))).retry_at.xpect_none();
		read(4, None, None).retry_at.xpect_none();
	}

	#[beet::test]
	fn falls_back_to_the_status() {
		let read = |status| {
			MetaReader.read("get post", status, &HeaderMap::new(), b"<html>")
		};
		read(StatusCode::NOT_FOUND)
			.unwrap()
			.kind
			.xpect_eq(ApiFailureKind::NotFound);
		read(StatusCode::OK).xpect_none();
	}
}
