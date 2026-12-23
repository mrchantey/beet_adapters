//! What a refusal by a mail server means.
use crate::reply::*;
use crate::submission::*;
use beet::prelude::*;

/// Reads a refusal by the code in its brackets
/// ([RFC 5530](https://www.rfc-editor.org/rfc/rfc5530.html#section-3)), else by
/// the command it refuses.
///
/// An answer that is no IMAP is no refusal, and is told by whoever reads it.
#[derive(Debug, Default, Clone, Copy)]
pub struct ImapReader;

/// Reads a refusal by its code
/// ([RFC 5321](https://www.rfc-editor.org/rfc/rfc5321.html#section-4.2)).
#[derive(Debug, Default, Clone, Copy)]
pub struct SmtpReader;

impl ImapReader {
	fn kind(refusal: &ImapStatus) -> ApiFailureKind {
		let code = refusal
			.code
			.as_deref()
			.and_then(|code| code.split_ascii_whitespace().next())
			.unwrap_or_default()
			.to_ascii_uppercase();
		let command = refusal
			.tag
			.as_deref()
			.unwrap_or_default()
			.trim_end_matches(|char: char| char.is_ascii_digit());
		match (refusal.word, code.as_str(), command) {
			(StatusWord::Bye, ..) | (_, "UNAVAILABLE", _) => {
				ApiFailureKind::Unavailable
			}
			// a mailbox locked for a moment, and what two hosts add
			(_, "INUSE" | "THROTTLED", _) => ApiFailureKind::Throttled,
			(_, "AUTHENTICATIONFAILED" | "EXPIRED", _) => {
				ApiFailureKind::Unauthorized
			}
			(
				_,
				"AUTHORIZATIONFAILED"
				| "PRIVACYREQUIRED"
				| "CONTACTADMIN"
				| "NOPERM"
				| "READ-ONLY",
				_,
			) => ApiFailureKind::Forbidden,
			(_, "NONEXISTENT" | "TRYCREATE", _) => ApiFailureKind::NotFound,
			(_, "ALREADYEXISTS" | "EXPUNGEISSUED", _) => {
				ApiFailureKind::Conflict
			}
			(_, "OVERQUOTA", _) => ApiFailureKind::QuotaSpent,
			// `TOOBIG` is of a mail too large to keep
			// (https://www.rfc-editor.org/rfc/rfc7889.html#section-4)
			(
				_,
				"CANNOT" | "CLIENTBUG" | "LIMIT" | "BADCHARSET" | "TOOBIG",
				_,
			)
			| (StatusWord::Bad, ..) => ApiFailureKind::Invalid,
			(_, _, "authenticate" | "login") => ApiFailureKind::Unauthorized,
			// an older server says no more than that it will not open it,
			// where a code such as `SERVERBUG` says it is there to open
			(_, "", "select" | "examine") => ApiFailureKind::NotFound,
			_ => ApiFailureKind::Unknown,
		}
	}
}

impl ReplyReader for ImapReader {
	fn read(
		&self,
		_action: &str,
		_status: StatusCode,
		_headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let refusal = ImapReply::refusal_in(body)?;
		ApiFailure {
			code: refusal.code.clone().unwrap_or_default(),
			..ApiFailure::new(
				Self::kind(&refusal),
				refusal.text.as_str().trim(),
			)
		}
		.xsome()
	}
}

impl SmtpReader {
	fn kind(code: u16) -> ApiFailureKind {
		match code {
			// no mail was taken, and a later try may be
			400..=499 => ApiFailureKind::Throttled,
			530 | 535 => ApiFailureKind::Unauthorized,
			// each command and address was right, and the mail is not wanted
			534 | 538 | 554 => ApiFailureKind::Forbidden,
			_ => ApiFailureKind::Invalid,
		}
	}
}

impl ReplyReader for SmtpReader {
	fn read(
		&self,
		_action: &str,
		_status: StatusCode,
		_headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let reply = SmtpReply::parse(body)?;
		let refusal = reply.refusal()?;
		ApiFailure {
			code: refusal.code.to_string().into(),
			..ApiFailure::new(Self::kind(refusal.code), refusal.lines.join(" "))
		}
		.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn reads_refusals() {
		let read = |body: &str| {
			ImapReader
				.read("x", StatusCode::OK, &default(), body.as_bytes())
				.map(|failure| failure.kind)
		};
		for (body, kind) in [
			(
				"authenticate0 NO [AUTHENTICATIONFAILED] No\r\n",
				ApiFailureKind::Unauthorized,
			),
			("login0 NO LOGIN failed\r\n", ApiFailureKind::Unauthorized),
			("select0 NO No such mailbox\r\n", ApiFailureKind::NotFound),
			(
				"append0 NO [OVERQUOTA] Full\r\n",
				ApiFailureKind::QuotaSpent,
			),
			("uid1 NO [NOPERM] Read only\r\n", ApiFailureKind::Forbidden),
			("uid1 BAD What\r\n", ApiFailureKind::Invalid),
			("append0 NO [TOOBIG] Too large\r\n", ApiFailureKind::Invalid),
			(
				"examine0 NO [SERVERBUG] This should not happen\r\n",
				ApiFailureKind::Unknown,
			),
			("* BYE Going down\r\n", ApiFailureKind::Unavailable),
		] {
			read(body).xpect_eq(Some(kind));
		}
		read("* NO [ALERT] Nearly full\r\nselect0 OK Done\r\n").xpect_none();
		// a mail that holds a refusal is none
		read("* 1 FETCH (BODY[] {9}\r\na NO no\r\n)\r\nuid0 OK Done\r\n")
			.xpect_none();
		read("<html></html>").xpect_none();
	}
}
