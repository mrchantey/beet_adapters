//! How a job reaches its server: a [`Request`] in, what the server said back.
use crate::server::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;

/// Who signs in, as a request's own headers have it.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum MailLogin {
	Password {
		user: String,
		password: String,
	},
	/// An OAuth access token, which names nobody, so the user is beside it.
	Token {
		user: String,
		token: String,
	},
}

impl MailLogin {
	/// The header naming the user a token is of.
	pub const USER: &'static str = "mail-user";

	/// # Errors
	/// Errors where the request carries no credential.
	pub fn of(request: &RequestParts) -> Result<Self> {
		let header = |name| request.headers().first_raw(name);
		let authorization = header("authorization").unwrap_or_default();
		if let Some(token) = authorization.strip_prefix("Bearer ") {
			return Self::Token {
				user: header(Self::USER)
					.ok_or_else(|| bevyhow!("a token is of no known user"))?
					.into(),
				token: token.into(),
			}
			.xok();
		}
		let (user, password) = authorization
			.strip_prefix("Basic ")
			.and_then(|pair| BASE64.decode(pair).ok())
			.and_then(|pair| String::from_utf8(pair).ok())
			.and_then(|pair| {
				let (user, password) = pair.split_once(':')?;
				Some((user.to_string(), password.to_string()))
			})
			.ok_or_else(|| {
				bevyhow!(
					"a mail server is signed in to by a password or a token"
				)
			})?;
		Self::Password { user, password }.xok()
	}

	/// The answer to `PLAIN`
	/// ([RFC 4616](https://www.rfc-editor.org/rfc/rfc4616.html)) for a
	/// password, and to
	/// [`XOAUTH2`](https://developers.google.com/workspace/gmail/imap/xoauth2-protocol)
	/// for a token.
	pub fn proof(&self) -> String {
		BASE64.encode(match self {
			Self::Password { user, password } => {
				format!("\0{user}\0{password}")
			}
			Self::Token { user, token } => {
				format!("user={user}\x01auth=Bearer {token}\x01\x01")
			}
		})
	}

	/// The mechanism [`Self::proof`] answers.
	pub fn mechanism(&self) -> &'static str {
		match self {
			Self::Password { .. } => "PLAIN",
			Self::Token { .. } => "XOAUTH2",
		}
	}
}

pub(crate) use base64::Engine;
pub(crate) const BASE64: base64::engine::GeneralPurpose =
	base64::engine::general_purpose::STANDARD;

/// What a server said, which has no status of its own.
pub(crate) fn wire_reply(bytes: impl Into<Bytes>) -> Response {
	Response::from_status(StatusCode::new(0)).with_body(bytes.into())
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn mail_transport(server: MailServer) -> ApiTransport {
	use crate::wire::*;
	use std::sync::Arc;
	match server.protocol {
		MailProtocol::Imap => {
			let sessions = Arc::new(ImapSessions::new(server));
			Arc::new(move |request| {
				let sessions = sessions.clone();
				Box::pin(async move { sessions.run(request).await })
			})
		}
		MailProtocol::Smtp => Arc::new(move |request| {
			let server = server.clone();
			Box::pin(async move { SmtpSession::run(&server, request).await })
		}),
	}
}

/// A page opens no TCP connection, so nothing is sent.
#[cfg(target_arch = "wasm32")]
pub(crate) fn mail_transport(_server: MailServer) -> ApiTransport {
	std::sync::Arc::new(|_| {
		Box::pin(async {
			Err(RequestNotSent::new(
				"a page opens no connection to a mail server: run this natively",
			)
			.into())
		})
	})
}
