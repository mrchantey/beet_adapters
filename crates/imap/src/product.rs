//! [`Imap`], a mailbox read by IMAP and sent from by SMTP.
use crate::api::*;
use crate::feed::*;
use crate::mail::*;
use crate::prelude::*;
use crate::server::*;
use crate::transport::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;
use std::sync::OnceLock;

/// The mailbox of an [`ImapAccount`], or of a Google account, on
/// [`MailClient`].
///
/// ```bsx
/// <Imap account=$entity:home verbs=["mail", "mail/send"] watch=["mail"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Imap>)]
pub struct Imap {
	#[entities]
	pub account: Entity,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `mail` for what arrives in each of `folders`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// The folders watched, each a role or an id as `mail/folders` has it, ie
	/// `id:Garden`. The inbox where empty.
	#[reflect(default)]
	pub folders: Vec<SmolStr>,
	/// How often to ask what arrived where the server is not waited on.
	#[reflect(default)]
	pub every: Option<Duration>,
}

/// The servers of an account.
struct MailServers {
	imap: MailServer,
	smtp: Option<MailServer>,
	/// Whether what is sent is put in Sent by the server.
	keeps_sent: bool,
	mailbox: SmolStr,
	/// What names the user beside a token.
	names_user: Option<ApiShaper>,
}

impl Imap {
	const GOOGLE: &'static str = "google";
	/// The only scope either protocol takes
	/// ([OAuth 2.0 Mechanism](https://developers.google.com/workspace/gmail/imap/xoauth2-protocol)).
	const GOOGLE_SCOPE: &'static str = "https://mail.google.com/";

	fn servers(mount: &ProductMount) -> Result<MailServers> {
		let account = mount.account()?;
		if account.vendor() == Self::GOOGLE {
			// as https://developers.google.com/workspace/gmail/imap/imap-smtp
			// has them, Gmail keeping what is sent by SMTP
			// (https://support.google.com/mail/answer/78892)
			return MailServers {
				imap: MailServer::parse(
					MailProtocol::Imap,
					"imap.gmail.com",
					None,
				)?,
				smtp: Some(MailServer::parse(
					MailProtocol::Smtp,
					"smtp.gmail.com",
					None,
				)?),
				keeps_sent: true,
				mailbox: format!("{} at imap.gmail.com", account.name()).into(),
				names_user: Some(Self::names_user(account.clone())),
			}
			.xok();
		}
		let account = mount.vendor::<ImapAccount>()?;
		MailServers {
			imap: account.imap()?,
			smtp: account.smtp()?,
			keeps_sent: false,
			mailbox: account.mailbox()?,
			names_user: None,
		}
		.xok()
	}

	/// Asks `account` once whose it is, and says so on each request.
	fn names_user(account: VendorAccount) -> ApiShaper {
		let known = Arc::new(OnceLock::<SmolStr>::new());
		Arc::new(move |mut shaped| {
			let (account, known) = (account.clone(), known.clone());
			Box::pin(async move {
				let user = match known.get() {
					Some(user) => user.clone(),
					None => {
						let user =
							account.check().await?.name.ok_or_else(|| {
								bevyhow!(
									"`{}` does not say whose it is",
									account.name()
								)
							})?;
						known.get_or_init(|| user).clone()
					}
				};
				shaped
					.request
					.headers_mut()
					.set_raw(MailLogin::USER, user.as_str());
				shaped.xok()
			})
		})
	}

	fn client(
		mount: &ProductMount,
		server: MailServer,
		names_user: Option<&ApiShaper>,
	) -> Result<ApiClient> {
		let auth = mount.account()?.auth(Audience::Account);
		let url = server.url()?;
		let client = match server.protocol {
			MailProtocol::Imap => {
				ApiClient::new(Self::ID, url, auth, ImapReader)
			}
			MailProtocol::Smtp => {
				ApiClient::new(Self::ID, url, auth, SmtpReader)
			}
		}
		.with_transport(mail_transport(server));
		let client = mount.transported(client)?;
		match names_user {
			Some(names_user) => client.with_shaper(names_user.clone()),
			None => client,
		}
		.xok()
	}
}

impl ProductTag for Imap {
	const ID: &'static str = "imap";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }

	/// A Google account's, a password reaching everything.
	fn scopes() -> Vec<ScopeNeed> {
		[
			"mail/folders",
			"mail/list",
			"mail/read",
			"mail/attachment",
			"mail/thread",
			"mail/mark",
			"mail/move",
			"mail/draft",
			"mail/send",
			"mail/send-draft",
			"watch/mail",
		]
		.into_iter()
		.map(|used_by| ScopeNeed {
			used_by,
			any_of: vec![ScopeSet::from_iter([Self::GOOGLE_SCOPE])],
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		let servers = Self::servers(mount)?;
		let names_user = servers.names_user.as_ref();
		let api = ImapApi::new(Self::client(mount, servers.imap, names_user)?);
		let submission = servers
			.smtp
			.map(|smtp| -> Result<Submission> {
				Submission {
					client: Self::client(mount, smtp, names_user)?,
					keeps_sent: servers.keeps_sent,
				}
				.xok()
			})
			.transpose()?;
		mount.contract(MailClient::new(ImapMail {
			api: api.clone(),
			submission,
			mailbox: servers.mailbox.clone(),
		}))?;
		let folders = match self.folders.is_empty() {
			true => vec![FolderRef::Role(FolderRole::Inbox)],
			false => self
				.folders
				.iter()
				.map(|folder| folder.parse::<FolderRef>())
				.collect::<Result<Vec<_>>>()?,
		};
		for folder in folders {
			mount.feed(ImapFeed {
				api: api.clone(),
				folder,
				mailbox: servers.mailbox.clone(),
				every: self.every.unwrap_or(ImapFeed::EVERY),
			});
		}
		OK
	}
}
