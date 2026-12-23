//! What the mocks of Meta's products share.
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// A refusal in the body of
/// <https://developers.facebook.com/docs/graph-api/guides/error-handling>. No
/// page gives the status beside each, which is assumed.
pub(crate) struct MetaRefusal {
	pub status: u16,
	pub code: u32,
	pub subcode: Option<u32>,
	pub message: &'static str,
}

impl MetaRefusal {
	pub const fn new(status: u16, code: u32, message: &'static str) -> Self {
		Self {
			status,
			code,
			subcode: None,
			message,
		}
	}

	pub const INVALID: Self = Self::new(400, 100, "Invalid parameter");
	/// Its subcode is on no page, and assumed.
	pub const NOT_FOUND: Self = Self {
		subcode: Some(33),
		..Self::new(
			400,
			100,
			"Unsupported get request. Object with ID does not exist",
		)
	};

	pub fn respond(&self) -> Response {
		let mut error = json!({
			"message": format!("(#{}) {}", self.code, self.message),
			"type": "OAuthException",
			"code": self.code,
			"fbtrace_id": "EJplcsCHuLu",
		});
		if let Some(subcode) = self.subcode {
			error["error_subcode"] = subcode.into();
		}
		Response::with_json(&json!({ "error": error }))
			.unwrap()
			.with_status(StatusCode::new(self.status))
	}

	/// Refuse a request with no token of a scene's.
	pub fn check_token(parts: &RequestParts) -> Result<(), Self> {
		parts
			.headers
			.first_raw("authorization")
			.and_then(|sent| sent.strip_prefix("Bearer "))
			.filter(|sent| sent.starts_with(MockTransport::CREDENTIAL))
			.map(drop)
			.ok_or(Self::new(401, 190, "Invalid OAuth 2.0 Access Token"))
	}

	/// How each of Meta's products refuses, one being throttled by `code` and
	/// told so of `business`, by
	/// <https://developers.facebook.com/docs/graph-api/guides/error-handling>
	/// and
	/// <https://developers.facebook.com/docs/graph-api/overview/rate-limiting>.
	pub fn answer(
		refusal: MockRefusal,
		kind: &str,
		code: u32,
		business: &str,
	) -> Option<Response> {
		match refusal {
			MockRefusal::LapsedToken => Self {
				subcode: Some(463),
				..Self::new(401, 190, "Access token has expired")
			},
			MockRefusal::RefusedScope => Self::new(
				403,
				283,
				"Requires extended permission: pages_read_engagement",
			),
			MockRefusal::Forbidden => Self::new(
				400,
				368,
				"The action attempted has been deemed abusive or is otherwise \
				 disallowed",
			),
			// it is told in whole minutes, so never as seconds
			MockRefusal::Throttled { wait } if wait.as_secs() < 60 => {
				return None;
			}
			MockRefusal::Throttled { wait } => {
				let usage = json!({ business: [{
					"type": kind,
					"call_count": 100,
					"total_cputime": 25,
					"total_time": 25,
					"estimated_time_to_regain_access": wait.as_secs() / 60,
				}]});
				return Self::new(
					400,
					code,
					"There have been too many calls to this account. Wait a \
					 bit and try again.",
				)
				.respond()
				.with_header("x-business-use-case-usage", &usage.to_string())
				.xsome();
			}
			MockRefusal::NotFound => Self::NOT_FOUND,
			MockRefusal::Unavailable => {
				Self::new(500, 2, "Service temporarily unavailable")
			}
			// on no page
			MockRefusal::QuotaSpent | MockRefusal::CursorExpired => {
				return None;
			}
		}
		.respond()
		.xsome()
	}

	/// As every page's sample has one, ie `2019-01-02T18:31:28+0000`.
	pub fn time(secs: i64) -> String {
		Timestamp::from_secs(secs)
			.format_iso8601_secs()
			.replace('Z', "+0000")
	}
}

/// The fields of a form, a file being one.
pub(crate) struct MetaForm(Vec<MultipartPart>);

impl MetaForm {
	pub fn read(
		parts: &RequestParts,
		body: &[u8],
	) -> Result<Self, MetaRefusal> {
		parts
			.headers
			.first_raw("content-type")
			.filter(|content| content.starts_with("multipart/form-data"))
			.and_then(|content| Multipart::parse(content, body).ok())
			.map(|form| Self(form.into_parts()))
			.ok_or(MetaRefusal::INVALID)
	}
	pub fn file(&self, name: &str) -> Result<Bytes, MetaRefusal> {
		self.media(name).map(|media| media.bytes().clone())
	}
	pub fn media(&self, name: &str) -> Result<MediaBytes, MetaRefusal> {
		self.0
			.iter()
			.find(|part| part.name() == Some(name))
			.filter(|part| part.filename().is_some())
			.map(|part| part.media().clone())
			.ok_or(MetaRefusal::INVALID)
	}
	pub fn text(&self, name: &str) -> Option<String> {
		self.0
			.iter()
			.find(|part| part.name() == Some(name))
			.map(|part| part.media().as_utf8().unwrap().to_string())
	}
	pub fn number<T: core::str::FromStr>(
		&self,
		name: &str,
	) -> Result<T, MetaRefusal> {
		self.text(name)
			.and_then(|text| text.parse().ok())
			.ok_or(MetaRefusal::INVALID)
	}
}
