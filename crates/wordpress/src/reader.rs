//! [`WordPressReader`], what a reply of WordPress's means.
use beet::prelude::*;
use std::collections::BTreeMap;

/// Reads a refusal by the code WordPress gives it, which it answers under a
/// status of its own choosing.
///
/// Its codes are those of the
/// [posts](https://developer.wordpress.org/reference/classes/wp_rest_posts_controller/)
/// and [media](https://developer.wordpress.org/reference/classes/wp_rest_attachments_controller/)
/// controllers.
#[derive(Debug, Default, Clone, Copy)]
pub struct WordPressReader;

/// A `WP_Error` as the API sends one.
#[derive(Deserialize)]
struct WireError {
	code: SmolStr,
	#[serde(default)]
	message: String,
	#[serde(default)]
	data: Option<WireErrorData>,
}

#[derive(Default, Deserialize)]
struct WireErrorData {
	/// What was wrong with each parameter.
	#[serde(default)]
	params: BTreeMap<SmolStr, Value>,
}

impl WordPressReader {
	/// A page past the last, which a listing that shrank as it was read asks
	/// for.
	pub(crate) const PAST_THE_END: &'static str =
		"rest_post_invalid_page_number";

	/// What `code` says, where its status says another thing.
	fn kind(status: StatusCode, code: &str) -> Option<ApiFailureKind> {
		match code {
			// an upload its user may not make, answered as a bad request
			"rest_cannot_create" if status == StatusCode::BAD_REQUEST => {
				ApiFailureKind::Forbidden
			}
			"rest_post_invalid_id" | "rest_already_trashed" => {
				ApiFailureKind::NotFound
			}
			// answered as a fault of the server's, and final
			"rest_upload_sideload_error" | "rest_trash_not_supported" => {
				ApiFailureKind::Invalid
			}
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

impl ReplyReader for WordPressReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let mut failure = StatusReader.read(action, status, headers, body)?;
		let kind = match serde_json::from_slice::<WireError>(body) {
			Ok(error) => {
				failure.message = Self::plain(&error.message);
				failure.field =
					error.data.and_then(|data| data.params.into_keys().next());
				let kind = Self::kind(status, &error.code);
				failure.code = error.code;
				kind
			}
			Err(_) => None,
		};
		failure.kind = match (kind, failure.kind) {
			(Some(kind), _) => kind,
			// no route, or no API at all, and never a missing post
			(None, ApiFailureKind::NotFound) => {
				failure.message = "the site has no WordPress REST API there: \
				                   its address may be wrong, its permalinks \
				                   plain, or the API turned off"
					.into();
				ApiFailureKind::Invalid
			}
			(None, kind) => kind,
		};
		failure.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, body: &str) -> ApiFailure {
		WordPressReader
			.read(
				"get post",
				StatusCode::new(status),
				&HeaderMap::default(),
				body.as_bytes(),
			)
			.unwrap()
	}

	#[beet::test]
	fn reads_a_refusal() {
		let failure = read(
			400,
			r#"{"code": "rest_invalid_param",
			"message": "Invalid parameter(s): status",
			"data": {"status": 400,
			"params": {"status": "status[0] is not one of publish, future."}}}"#,
		);
		failure.kind.xpect_eq(ApiFailureKind::Invalid);
		failure.code.xpect_eq("rest_invalid_param");
		failure.field.xpect_eq(Some("status".into()));
		// a message in markup, and one whose data is not an object
		let failure = read(
			401,
			r#"{"code": "invalid_username",
			"message": "<strong>Error:</strong> Unknown username. Check again or try your email address.",
			"data": {"status": 401}}"#,
		);
		failure.kind.xpect_eq(ApiFailureKind::Unauthorized);
		failure
			.message
			.xpect_starts_with("Error: Unknown username.");
	}

	/// The media controller's refusal of a user who may not upload.
	#[beet::test]
	fn reads_an_upload_not_allowed() {
		let body = r#"{"code": "rest_cannot_create",
			"message": "Sorry, you are not allowed to upload media on this site.",
			"data": {"status": 400}}"#;
		read(400, body).kind.xpect_eq(ApiFailureKind::Forbidden);
		read(401, body).kind.xpect_eq(ApiFailureKind::Unauthorized);
	}

	/// A site with no API is no blog that lost a post, and a file refused is
	/// no fault that passes.
	#[beet::test]
	fn tells_refusals_from_their_statuses() {
		let invalid_id = r#"{"code": "rest_post_invalid_id",
			"message": "Invalid post ID.", "data": {"status": 404}}"#;
		read(404, invalid_id)
			.kind
			.xpect_eq(ApiFailureKind::NotFound);
		let no_route = r#"{"code": "rest_no_route",
			"message": "No route was found matching the URL and request method.",
			"data": {"status": 404}}"#;
		read(404, no_route).kind.xpect_eq(ApiFailureKind::Invalid);
		read(404, "<!doctype html><title>Page not found</title>")
			.message
			.xpect_contains("permalinks");
		read(
			500,
			r#"{"code": "rest_upload_sideload_error",
			"message": "Sorry, you are not allowed to upload this file type.",
			"data": {"status": 500}}"#,
		)
		.kind
		.xpect_eq(ApiFailureKind::Invalid);
	}
}
