//! [`HomeAssistantReader`], what a reply of Home Assistant's means.
use beet::prelude::*;

/// Reads a refusal by its status and, where there is one, its `message`.
///
/// By `homeassistant/components/{api,http,camera}`: most refusals are a bare
/// status, `401` is a token that is no good and a thing its user may not have
/// alike, and a `500` with a `message` is of the action or the device, not of
/// the server.
#[derive(Debug, Default, Clone, Copy)]
pub struct HomeAssistantReader;

/// By `HomeAssistantView.json_message`.
#[derive(Deserialize)]
struct WireMessage {
	message: String,
}

impl HomeAssistantReader {
	/// What an act is sent as, which may have been done in part when it fails.
	pub(crate) const ACT: &'static str = "act";
	/// What a picture is asked for as.
	pub(crate) const PICTURE: &'static str = "take picture";
	/// What a bare `400` says.
	pub(crate) const NO_SUCH_VALUE: &'static str =
		"it takes no such value, or was not given one it needs";
}

impl ReplyReader for HomeAssistantReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let mut failure = StatusReader.read(action, status, headers, body)?;
		let said = serde_json::from_slice::<WireMessage>(body)
			.ok()
			.map(|body| body.message);
		let (kind, message) = match (status.as_u16(), said) {
			(400, None) => (failure.kind, Self::NO_SUCH_VALUE.into()),
			(401, _) => (
				failure.kind,
				"the token is no good, or its user may not do this".into(),
			),
			// a banned address is answered nothing else, whatever it asks
			(403, None) => (
				failure.kind,
				"Home Assistant takes nothing from this address: it may be \
				 banned, in `ip_bans.yaml`"
					.into(),
			),
			(500, Some(said)) if action == Self::ACT => (
				ApiFailureKind::OutcomeUnknown,
				format!("it failed, and may have been done in part: {said}"),
			),
			(500, Some(said)) => (ApiFailureKind::Invalid, said),
			(500, None) if action == Self::PICTURE => {
				(ApiFailureKind::Invalid, "it gives no picture".into())
			}
			(503, None) if action == Self::PICTURE => {
				(ApiFailureKind::Invalid, "the camera is off".into())
			}
			(_, Some(said)) => (failure.kind, said),
			(_, None) => return failure.xsome(),
		};
		failure.kind = kind;
		failure.message = message;
		failure.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(action: &str, status: u16, body: &str) -> ApiFailure {
		HomeAssistantReader
			.read(
				action,
				StatusCode::new(status),
				&HeaderMap::default(),
				body.as_bytes(),
			)
			.unwrap()
	}

	/// What fails at a device is not a server that is down, so it is not sent
	/// again, and what it had done stays done.
	#[beet::test]
	fn tells_a_fault_from_an_outage() {
		let jammed = r#"{"message":"The lock is jammed"}"#;
		let failure = read(HomeAssistantReader::ACT, 500, jammed);
		failure.kind.xpect_eq(ApiFailureKind::OutcomeUnknown);
		failure.message.xpect_contains("The lock is jammed");
		read("read events", 500, jammed)
			.kind
			.xpect_eq(ApiFailureKind::Invalid);
		read(
			"read events",
			500,
			"500 Internal Server Error\n\nServer got itself in trouble",
		)
		.kind
		.xpect_eq(ApiFailureKind::Unavailable);
	}

	#[beet::test]
	fn reads_a_picture_not_given() {
		let asked = HomeAssistantReader::PICTURE;
		for (status, said) in [
			(503, "503: Service Unavailable"),
			(500, "500: Internal Server Error"),
		] {
			read(asked, status, said)
				.kind
				.xpect_eq(ApiFailureKind::Invalid);
		}
		read(asked, 404, "404: Not Found")
			.kind
			.xpect_eq(ApiFailureKind::NotFound);
	}

	#[beet::test]
	fn explains_a_bare_status() {
		read("act", 400, "400: Bad Request")
			.message
			.xpect_contains("no such value");
		read("read things", 401, "401: Unauthorized")
			.message
			.xpect_contains("may not do this");
		read("read things", 403, "403: Forbidden")
			.message
			.xpect_contains("ip_bans.yaml");
	}
}
