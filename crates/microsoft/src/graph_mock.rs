//! What every mock of Microsoft Graph answers alike: its refusals and its
//! subscriptions.
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// A refusal in the body of <https://learn.microsoft.com/en-us/graph/errors>.
#[derive(Debug, Clone, Copy)]
pub(crate) struct GraphRefusal {
	status: u16,
	code: &'static str,
	message: &'static str,
}

impl GraphRefusal {
	pub const fn new(
		status: u16,
		code: &'static str,
		message: &'static str,
	) -> Self {
		Self {
			status,
			code,
			message,
		}
	}

	pub const NOT_FOUND: Self = Self::new(
		404,
		"ErrorItemNotFound",
		"The specified object was not found in the store.",
	);
	pub const INVALID: Self =
		Self::new(400, "BadRequest", "The request is malformed.");
	pub const FORBIDDEN: Self = Self::new(
		403,
		"ErrorAccessDenied",
		"Access is denied. Check credentials and try again.",
	);
	pub const FULL: Self = Self::new(
		507,
		"ErrorQuotaExceeded",
		"The mailbox has exceeded its quota.",
	);

	pub fn respond(&self) -> Response {
		Response::with_json(&json!({"error": {
			"code": self.code,
			"message": self.message,
			"innerError": {
				"request-id": "b1b2c3d4-0000-1111-2222-333344445555",
				"date": "2027-01-15T08:00:00",
			},
		}}))
		.unwrap()
		.with_status(StatusCode::new(self.status))
	}

	/// How `refusal` of `request` reads, by
	/// <https://learn.microsoft.com/en-us/graph/errors> and, for a throttle,
	/// <https://learn.microsoft.com/en-us/graph/throttling>. No page tells a
	/// scope that is missing from any other refusal.
	pub fn answer(request: &Request, refusal: MockRefusal) -> Option<Response> {
		let is_delta = request
			.url()
			.path()
			.last()
			.is_some_and(|last| last == "delta");
		match refusal {
			MockRefusal::LapsedToken => Self::new(
				401,
				"InvalidAuthenticationToken",
				"Lifetime validation failed, the token is expired.",
			),
			MockRefusal::RefusedScope | MockRefusal::Forbidden => {
				Self::FORBIDDEN
			}
			MockRefusal::Throttled { wait } => {
				return Self::new(
					429,
					"TooManyRequests",
					"Please retry again later.",
				)
				.respond()
				.with_header("Retry-After", &wait.as_secs().to_string())
				.xsome();
			}
			MockRefusal::QuotaSpent => Self::FULL,
			MockRefusal::NotFound => Self::NOT_FOUND,
			// delta-query-overview, "Synchronization reset"
			MockRefusal::CursorExpired if is_delta => Self::new(
				410,
				"syncStateNotFound",
				"The sync state generation is not found.",
			),
			MockRefusal::CursorExpired => return None,
			MockRefusal::Unavailable => Self::new(
				503,
				"serviceNotAvailable",
				"The service is temporarily unavailable.",
			),
		}
		.respond()
		.xsome()
	}
}

/// The subscriptions that stand, each as it was asked for and its id.
#[derive(Default)]
pub(crate) struct GraphSubscriptions {
	pub open: Vec<Json>,
	/// Those given their authority again.
	pub reauthorized: Vec<String>,
	made: usize,
}

impl GraphSubscriptions {
	/// The status and body of a request under `subscriptions`, `None` for one
	/// of anything else.
	pub fn reply(
		&mut self,
		method: HttpMethod,
		path: &[&str],
		body: &[u8],
	) -> Option<Result<(u16, Json), GraphRefusal>> {
		match (method, path) {
			// api/subscription-list, what each was made with never said back
			(HttpMethod::Get, ["subscriptions"]) => {
				let mut open = self.open.clone();
				for known in &mut open {
					known["clientState"] = Json::Null;
				}
				Ok((200, json!({ "value": open })))
			}
			(HttpMethod::Post, ["subscriptions"]) => {
				self.open(body).map(|made| (201, made))
			}
			// api/subscription-reauthorize
			(HttpMethod::Post, ["subscriptions", id, "reauthorize"]) => {
				self.reauthorized.push((*id).into());
				Ok((204, Json::Null))
			}
			// api/subscription-delete
			(HttpMethod::Delete, ["subscriptions", id]) => {
				let count = self.open.len();
				self.open.retain(|known| known["id"] != **id);
				match self.open.len() < count {
					true => Ok((204, Json::Null)),
					false => Err(GraphRefusal::NOT_FOUND),
				}
			}
			_ => return None,
		}
		.xsome()
	}

	/// api/subscription-post-subscriptions
	fn open(&mut self, body: &[u8]) -> Result<Json, GraphRefusal> {
		let mut asked = serde_json::from_slice::<Json>(body)
			.map_err(|_| GraphRefusal::INVALID)?;
		let is_known = self.open.iter().any(|known| {
			known["resource"] == asked["resource"]
				&& known["changeType"] == asked["changeType"]
		});
		if is_known {
			return Err(GraphRefusal::new(
				409,
				"Conflict",
				"Subscription Id <> already exists for the requested \
				 combination.",
			));
		}
		// teams-changenotifications-chatmessage, "lifecycleNotificationUrl is a
		// required property"
		let state = asked["clientState"].as_str().unwrap_or_default();
		if !(1..=128).contains(&state.len())
			|| asked["lifecycleNotificationUrl"].is_null()
		{
			return Err(GraphRefusal::INVALID);
		}
		self.made += 1;
		asked["id"] = format!("sub-{}", self.made).into();
		self.open.push(asked.clone());
		Ok(asked)
	}
}
