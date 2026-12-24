//! [`ImapAccount`], a mailbox by its address and password.
use crate::command::*;
use crate::prelude::*;
use crate::server::*;
use crate::transport::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A mailbox at any host that speaks IMAP, signed in to with its password, or
/// with an app password where its host gives those.
///
/// ```bsx
/// <ImapAccount bx:ref="home" name="home" secret="HOME_MAIL"
/// 	user="ann@example.com" host="imap.example.com" smtp="smtp.example.com"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<ImapAccount>)]
pub struct ImapAccount {
	/// What a command calls it, ie `home`.
	pub name: SmolStr,
	/// The name of the secret holding the password.
	pub secret: SmolStr,
	/// Who signs in, most often the whole address.
	pub user: SmolStr,
	/// Where the mail is kept, ie `imap.example.com`, by TLS on port 993. For
	/// a server that upgrades by `STARTTLS`, `imap://imap.example.com`.
	pub host: SmolStr,
	/// Where mail is handed in to be sent, by the same password, ie
	/// `smtp.example.com`, by TLS on port 465, or `smtp://smtp.example.com` by
	/// `STARTTLS` on 587. The account sends nothing where it is left out.
	#[reflect(default)]
	pub smtp: Option<SmolStr>,
	/// The public key both servers must hold, `sha256//` and its digest, for
	/// servers whose certificate no authority signed.
	#[reflect(default)]
	pub pin: Option<SmolStr>,
}

impl ImapAccount {
	pub(crate) fn imap(&self) -> Result<MailServer> {
		MailServer::parse(MailProtocol::Imap, &self.host, self.pin.as_deref())
	}

	pub(crate) fn smtp(&self) -> Result<Option<MailServer>> {
		self.smtp
			.as_ref()
			.map(|smtp| {
				MailServer::parse(MailProtocol::Smtp, smtp, self.pin.as_deref())
			})
			.transpose()
	}

	/// Whose mailbox it is, ie `ann@example.com at imap.example.com`.
	pub(crate) fn mailbox(&self) -> Result<SmolStr> {
		SmolStr::new(format!("{} at {}", self.user, self.imap()?.host)).xok()
	}
}

impl VendorAccountProvider for ImapAccount {
	fn vendor(&self) -> &'static str { Imap::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		if self.user.is_empty()
			|| self
				.user
				.contains(|char: char| char == ':' || char.is_control())
		{
			bevybail!("`{}` is no name to sign in to a mailbox by", self.user);
		}
		self.smtp()?;
		VendorSignIn::Key(KeyPlacement::BasicPassword {
			username: self.user.clone(),
		})
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		let server = self.imap()?;
		ApiClient::new(Imap::ID, server.url()?, auth, ImapReader)
			.with_transport(mail_transport(server))
			.xok()
	}

	/// Signing in is all the proof there is.
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		let (mailbox, user) = (self.mailbox(), self.user.clone());
		Box::pin(async move {
			let job = ImapJob::new(ImapCommand::new("NOOP"));
			api.send("sign in", job.into_request(), Resend::Safe)
				.await?;
			VendorAccountIdentity {
				id: Some(mailbox?),
				name: Some(user),
			}
			.xok()
		})
	}
}
