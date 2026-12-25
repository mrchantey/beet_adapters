//! [`SteamReader`], what Steam means by a refusal.
use crate::types::*;
use beet::prelude::*;

/// Reads a refusal by its
/// [status code](https://partner.steamgames.com/doc/webapi_overview/responses),
/// a 403 being for the key as a 401 is, but where the answer says that it is of
/// the player asked about.
#[derive(Debug, Default, Clone, Copy)]
pub struct SteamReader;

impl ReplyReader for SteamReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let mut failure = StatusReader.read(action, status, headers, body)?;
		// an answer about achievements says why in its own shape
		let reason = serde_json::from_slice::<WireAchievementsAnswer>(body)
			.ok()
			.and_then(|answer| answer.playerstats.reason());
		let is_denied = matches!(
			failure.kind,
			ApiFailureKind::Unauthorized | ApiFailureKind::Forbidden
		);
		match reason {
			Some(reason) => {
				failure.message = reason;
				if is_denied {
					failure.kind = ApiFailureKind::Forbidden;
				}
			}
			None if is_denied => {
				failure.message = "Steam refused the key".into();
				failure.kind = ApiFailureKind::Unauthorized;
			}
			None => {}
		}
		failure.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// "Access is denied. Retrying will not help. Please verify your key="
	/// stands for a 401 and a 403 both.
	#[beet::test]
	fn reads_every_status() {
		use ApiFailureKind::*;
		let read = |status: u16, body: &str| {
			SteamReader
				.read(
					"read",
					StatusCode::new(status),
					&default(),
					body.as_bytes(),
				)
				.map(|failure| failure.kind)
		};
		read(200, "{}").xpect_none();
		for (status, kind) in [
			(400, Invalid),
			(401, Unauthorized),
			(403, Unauthorized),
			(404, NotFound),
			(405, Unknown),
			(429, Throttled),
			(500, Unavailable),
			(503, Unavailable),
		] {
			read(status, "<html></html>").xpect_eq(Some(kind));
		}
		// of the player, not of the key
		let hidden =
			r#"{"playerstats":{"error":"It is hidden","success":false}}"#;
		read(401, hidden).xpect_eq(Some(Forbidden));
		read(403, hidden).xpect_eq(Some(Forbidden));
		read(400, hidden).xpect_eq(Some(Invalid));
	}
}
