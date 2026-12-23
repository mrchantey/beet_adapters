//! [`MailServer`], where a mailbox is read or its mail is handed in.
use beet::prelude::*;

/// A server, and how a connection to it is kept private.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MailServer {
	pub protocol: MailProtocol,
	pub host: SmolStr,
	pub port: u16,
	pub privacy: MailPrivacy,
	pub trust: PeerTrust,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MailProtocol {
	Imap,
	Smtp,
}

/// How a connection is encrypted
/// ([RFC 8314](https://www.rfc-editor.org/rfc/rfc8314.html#section-3)).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MailPrivacy {
	/// From its first byte.
	Tls,
	/// By `STARTTLS`, nothing being said before it.
	StartTls,
	/// Not at all, which only this machine's own server may be.
	Open,
}

impl MailProtocol {
	/// The scheme and port of a connection encrypted from its first byte, then
	/// of one that upgrades.
	fn schemes(&self) -> [(&'static str, u16); 2] {
		match self {
			Self::Imap => [("imaps", 993), ("imap", 143)],
			Self::Smtp => [("smtps", 465), ("smtp", 587)],
		}
	}
}

impl MailServer {
	/// Reads `imap.example.com`, with or without a port, or a whole url whose
	/// scheme says how it is encrypted, ie `imap://imap.example.com` for one
	/// that upgrades by `STARTTLS`.
	///
	/// # Errors
	/// Errors where it is no address of this protocol's.
	pub fn parse(
		protocol: MailProtocol,
		text: &str,
		pin: Option<&str>,
	) -> Result<Self> {
		let [(secure, secure_port), (upgrades, upgrades_port)] =
			protocol.schemes();
		let is_no_server = || {
			bevyhow!(
				"`{text}` is no server: name it as `mail.example.com`, \
				 `mail.example.com:{secure_port}` or \
				 `{upgrades}://mail.example.com`"
			)
		};
		// 1. where it is
		let (scheme, rest) = text
			.split_once("://")
			.map(|(scheme, rest)| (Some(scheme), rest))
			.unwrap_or((None, text));
		let url = Url::parse(format!("https://{rest}"))?;
		let (host, port) = url.host_and_port().ok_or_else(is_no_server)?;
		let is_bare = !host.is_empty()
			&& !host.contains('@')
			&& url.path().is_empty()
			&& url.params().is_empty()
			&& url.fragment().is_none();
		if !is_bare {
			return Err(is_no_server());
		}
		// 2. how it is encrypted
		let is_upgraded = match scheme {
			Some(scheme) if scheme == secure => false,
			Some(scheme) if scheme == upgrades => true,
			Some(_) => return Err(is_no_server()),
			None => port == Some(upgrades_port),
		};
		let is_here =
			matches!(host, "localhost" | "127.0.0.1" | "::1" | "[::1]");
		let privacy = match (is_upgraded, is_here && pin.is_none()) {
			(false, _) => MailPrivacy::Tls,
			(true, true) => MailPrivacy::Open,
			(true, false) => MailPrivacy::StartTls,
		};
		Self {
			protocol,
			host: host.into(),
			port: port.unwrap_or(match is_upgraded {
				true => upgrades_port,
				false => secure_port,
			}),
			privacy,
			trust: match pin {
				Some(pin) => PeerTrust::PinnedKey(PublicKeyPin::parse(pin)?),
				None => PeerTrust::PublicRoots,
			},
		}
		.xok()
	}

	/// What every request to it is addressed to, which nothing resolves: under
	/// `https`, a [`Url`] holding a host for the schemes it knows alone, its
	/// path naming the protocol.
	pub fn url(&self) -> Result<Url> {
		let protocol = match self.protocol {
			MailProtocol::Imap => "imap",
			MailProtocol::Smtp => "smtp",
		};
		Url::parse(format!("https://{}:{}/{protocol}", self.host, self.port))
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn encrypts_every_other_machine() {
		let parse =
			|protocol, text: &str| MailServer::parse(protocol, text, None);
		let privacy = |text: &str| {
			let server = parse(MailProtocol::Imap, text).unwrap();
			(server.port, server.privacy)
		};
		privacy("mail.example.com").xpect_eq((993, MailPrivacy::Tls));
		privacy("mail.example.com:1993").xpect_eq((1993, MailPrivacy::Tls));
		privacy("mail.example.com:143").xpect_eq((143, MailPrivacy::StartTls));
		privacy("imap://mail.example.com")
			.xpect_eq((143, MailPrivacy::StartTls));
		privacy("imap://localhost.example.com:1143")
			.xpect_eq((1143, MailPrivacy::StartTls));
		privacy("imap://127.0.0.1:1143").xpect_eq((1143, MailPrivacy::Open));
		parse(MailProtocol::Smtp, "mail.example.com")
			.unwrap()
			.url()
			.unwrap()
			.to_string()
			.xpect_eq("https://mail.example.com:465/smtp");
		for text in [
			"",
			"https://mail.example.com",
			"smtp://mail.example.com",
			"ann@mail.example.com",
			"mail.example.com/inbox",
		] {
			parse(MailProtocol::Imap, text).xpect_err();
		}
	}
}
