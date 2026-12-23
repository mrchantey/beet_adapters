//! [`CalDavReader`], what a WebDAV server's refusal means.
use beet::prelude::*;

/// Reads a refusal by its status, and by the condition its body names, ie
/// `<D:error><C:no-uid-conflict/></D:error>`
/// ([RFC 4918 §16](https://www.rfc-editor.org/rfc/rfc4918#section-16)).
#[derive(Debug, Clone, Copy)]
pub(crate) struct CalDavReader;

impl CalDavReader {
	/// The sync token is one the server no longer knows
	/// ([RFC 6578 §3.2](https://www.rfc-editor.org/rfc/rfc6578#section-3.2)).
	const TOKEN_LAPSED: &'static str = "valid-sync-token";
	/// More was asked for than the server answers at once.
	pub const TOO_MANY: &'static str = "number-of-matches-within-limits";
	/// The server does not do this report
	/// ([RFC 3253 §3.6](https://www.rfc-editor.org/rfc/rfc3253#section-3.6)).
	pub const NO_REPORT: &'static str = "supported-report";
	/// Moved, its message holding where to.
	pub const MOVED: &'static str = "moved";

	/// The condition an error names.
	fn condition(body: &[u8]) -> Option<SmolStr> {
		let body = core::str::from_utf8(body).ok()?;
		let root = BsxElement::parse_xml(body).ok()?;
		if root.local_name() != "error" {
			return None;
		}
		root.elements()
			.next()
			.map(|condition| SmolStr::new(condition.local_name()))
	}
}

impl ReplyReader for CalDavReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let failure = StatusReader.read(action, status, headers, body)?;
		if (300..400).contains(&status.as_u16())
			&& let Some(place) = headers.first_raw("location")
		{
			return ApiFailure {
				code: Self::MOVED.into(),
				message: place.into(),
				..failure
			}
			.xsome();
		}
		let Some(condition) = Self::condition(body) else {
			// what it never does is not worth asking for again
			return match status.as_u16() {
				405 | 501 => ApiFailure {
					kind: ApiFailureKind::Invalid,
					..failure
				},
				_ => failure,
			}
			.xsome();
		};
		ApiFailure {
			kind: match condition.as_str() {
				Self::TOKEN_LAPSED => ApiFailureKind::CursorExpired,
				Self::NO_REPORT => ApiFailureKind::Invalid,
				_ => failure.kind,
			},
			message: format!("{}: `{condition}`", failure.message),
			code: condition,
			..failure
		}
		.xsome()
	}
}
