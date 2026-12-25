//! What the stand-ins of Google's editors share: how Google refuses, what Drive
//! lists of them, and how a test asks.
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// Its code, its status and what it says.
pub(crate) struct GoogleRefusal(pub u16, pub &'static str, pub String);

pub(crate) type Answered<T = Json> = Result<T, GoogleRefusal>;

impl GoogleRefusal {
	pub fn invalid(message: impl Into<String>) -> Self {
		Self(400, "INVALID_ARGUMENT", message.into())
	}

	pub fn not_found() -> Self {
		Self(404, "NOT_FOUND", "Requested entity was not found.".into())
	}

	pub fn forbidden() -> Self {
		Self(
			403,
			"PERMISSION_DENIED",
			"The caller does not have permission".into(),
		)
	}

	pub fn body(&self) -> Json {
		json!({"error": {
			"code": self.0, "status": self.1, "message": self.2,
		}})
	}

	pub fn respond(&self, body: &Json) -> Response {
		Response::with_json(body)
			.unwrap()
			.with_status(StatusCode::new(self.0))
	}

	/// A fault in Google's words, which names no time to wait, so
	/// `retry-after` stands in for one.
	pub fn respond_as(refusal: MockRefusal) -> Option<Response> {
		let refused = |code: u16, status: &'static str, message: &str| {
			Self(code, status, message.to_string())
		};
		let refused = match refusal {
			MockRefusal::LapsedToken => refused(
				401,
				"UNAUTHENTICATED",
				"Request had invalid authentication credentials.",
			),
			MockRefusal::RefusedScope => refused(
				403,
				"PERMISSION_DENIED",
				"Request had insufficient authentication scopes.",
			),
			MockRefusal::Forbidden => Self::forbidden(),
			MockRefusal::Throttled { .. } => refused(
				429,
				"RESOURCE_EXHAUSTED",
				"Quota exceeded for quota metric 'Read requests'",
			),
			MockRefusal::NotFound => Self::not_found(),
			MockRefusal::Unavailable => refused(
				503,
				"UNAVAILABLE",
				"The service is currently unavailable.",
			),
			MockRefusal::QuotaSpent | MockRefusal::CursorExpired => {
				return None;
			}
		};
		let mut body = refused.body();
		if refusal == MockRefusal::RefusedScope {
			body["error"]["details"] = json!([{
				"@type": "type.googleapis.com/google.rpc.ErrorInfo",
				"reason": "ACCESS_TOKEN_SCOPE_INSUFFICIENT",
				"domain": "googleapis.com",
			}]);
		}
		let response = refused.respond(&body);
		match refusal {
			MockRefusal::Throttled { wait } => response.with_header(
				"retry-after",
				&wait.as_secs_f64().ceil().to_string(),
			),
			_ => response,
		}
		.xsome()
	}
}

/// Refuse a field Google does not know, as it does.
pub(crate) fn require_known(asked: &Json, known: &[&str]) -> Answered<()> {
	let fields = asked
		.as_object()
		.ok_or_else(|| GoogleRefusal::invalid("not an object"))?;
	match fields.keys().find(|key| !known.contains(&key.as_str())) {
		Some(key) => Err(GoogleRefusal::invalid(format!(
			"Invalid JSON payload received. Unknown name \"{key}\": Cannot \
			 find field."
		))),
		None => Ok(()),
	}
}

pub(crate) fn number(value: &Json) -> Answered<usize> {
	value
		.as_u64()
		.map(|number| number as usize)
		.ok_or_else(|| GoogleRefusal::invalid("not a number"))
}

/// A file as Drive has it.
pub(crate) struct MockDriveFile {
	pub id: String,
	pub title: String,
	/// Whether it is of the editor, ie a document and no picture.
	pub is_editor: bool,
	pub is_trashed: bool,
}

impl MockDriveFile {
	/// Items on a page, however many more are asked for.
	const PAGE: usize = 3;

	/// By the words of a query this asks alone
	/// (<https://developers.google.com/workspace/drive/api/guides/ref-search-terms>).
	pub fn list(
		files: &[Self],
		editor: &str,
		param: impl Fn(&str) -> Option<String>,
	) -> Answered {
		let editor =
			format!("mimeType = 'application/vnd.google-apps.{editor}'");
		let asked = param("q").unwrap_or_default();
		let terms = asked.split(" and ").collect::<Vec<_>>();
		let mut is_editor = false;
		let mut is_kept = false;
		let mut title = None;
		for term in terms {
			match term {
				term if term == editor => is_editor = true,
				"trashed = false" => is_kept = true,
				term => {
					let quoted = term
						.strip_prefix("name contains '")
						.and_then(|term| term.strip_suffix('\''))
						.ok_or_else(|| {
							GoogleRefusal::invalid("Invalid Value")
						})?;
					// "escape single quotes in queries with \'"
					let bare = quoted.replace("\\\\", "").replace("\\'", "");
					if bare.contains('\'') || bare.contains('\\') {
						return Err(GoogleRefusal::invalid("Invalid Value"));
					}
					title = Some(
						quoted
							.replace("\\'", "'")
							.replace("\\\\", "\\")
							.to_lowercase(),
					);
				}
			}
		}
		let files = files
			.iter()
			.filter(|file| {
				(!is_editor || file.is_editor) && (!is_kept || !file.is_trashed)
			})
			// "only performs prefix matching"
			.filter(|file| {
				let held = file.title.to_lowercase();
				title.as_ref().is_none_or(|title| {
					held.starts_with(title.as_str())
						|| held.contains(&format!(" {title}"))
				})
			})
			.map(|file| {
				json!({
					"id": file.id,
					"name": file.title,
					"modifiedTime": "2026-12-24T09:00:00.000Z",
				})
			})
			.collect::<Vec<_>>();
		let from = match param("pageToken") {
			Some(token) => token
				.strip_prefix("page-")
				.and_then(|from| from.parse::<usize>().ok())
				.ok_or_else(|| GoogleRefusal::invalid("Invalid Value"))?,
			None => 0,
		};
		let to = (from + Self::PAGE).min(files.len());
		let mut page = json!({ "files": files[from..to] });
		if to < files.len() {
			page["nextPageToken"] = format!("page-{to}").into();
		}
		Ok(page)
	}
}

/// Ask the scene's router, as its owner does.
pub(crate) fn ask(scene: &MockScene, request: Request) -> Reply<Json> {
	let world = scene.world();
	Box::pin(async move {
		let router = world
			.with_state::<Query<Entity, With<Router>>, _>(|routers| {
				routers.iter().next()
			})
			.await
			.ok_or_else(|| bevyhow!("the scene has no router"))?;
		world
			.entity(router)
			.exchange(request)
			.await
			.into_result()
			.await?
			.json()
			.await
	})
}

pub(crate) fn post(path: &str, body: Json) -> Request {
	Request::post(path).with_json_body(&body).unwrap()
}

/// What the answer to a refused `request` says.
pub(crate) async fn refusal(scene: &MockScene, request: Request) -> String {
	ask(scene, request).await.unwrap_err().to_string()
}
