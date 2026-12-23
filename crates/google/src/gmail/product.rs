//! [`Gmail`], the tag.
use super::api::*;
use super::feed::*;
use super::folder::*;
use super::mail::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The mailbox of a [`GoogleAccount`], on [`MailClient`].
///
/// ```bsx
/// <Gmail account=$entity:office verbs=["mail", "mail/send"] watch=["mail"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Gmail>)]
pub struct Gmail {
	#[entities]
	pub account: Entity,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `mail` for what arrives in each of `folders`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// The folders watched, each a role or an id as `mail/folders` has it, ie
	/// `id:Label_7`. The inbox where empty.
	#[reflect(default)]
	pub folders: Vec<SmolStr>,
	/// How often to ask what arrived, a minute by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl Gmail {
	const READONLY: &'static str =
		"https://www.googleapis.com/auth/gmail.readonly";
	const MODIFY: &'static str = "https://www.googleapis.com/auth/gmail.modify";
	const SEND: &'static str = "https://www.googleapis.com/auth/gmail.send";
	const COMPOSE: &'static str =
		"https://www.googleapis.com/auth/gmail.compose";
	const ALL: &'static str = "https://mail.google.com/";
}

impl ProductTag for Gmail {
	const ID: &'static str = "gmail";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }

	/// As the discovery document lists them for each method.
	fn scopes() -> Vec<ScopeNeed> {
		let read: &[&[&str]] =
			&[&[Self::READONLY], &[Self::MODIFY], &[Self::ALL]];
		let change: &[&[&str]] = &[&[Self::MODIFY], &[Self::ALL]];
		[
			("mail/folders", read),
			("mail/list", read),
			("mail/read", read),
			("mail/attachment", read),
			("mail/thread", read),
			("mail/mark", change),
			("mail/move", change),
			// a reply is read to be answered, which `gmail.compose` cannot
			("mail/draft", &[&[Self::MODIFY], &[Self::ALL], &[
				Self::COMPOSE,
				Self::READONLY,
			]]),
			("mail/send", &[
				&[Self::SEND],
				&[Self::COMPOSE],
				&[Self::MODIFY],
				&[Self::ALL],
			]),
			("mail/send-draft", &[&[Self::COMPOSE], &[Self::MODIFY], &[
				Self::ALL,
			]]),
			("watch/mail", read),
		]
		.into_iter()
		.map(|(used_by, any_of)| ScopeNeed {
			used_by,
			any_of: any_of
				.iter()
				.map(|set| set.iter().copied().collect())
				.collect(),
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		mount.vendor::<GoogleAccount>()?;
		let api = GmailApi::new(mount.api(
			Url::parse("https://gmail.googleapis.com/")?,
			Audience::Account,
			GoogleReader,
		)?);
		mount.contract(MailClient::new(GmailMail { api: api.clone() }))?;
		let folders = match self.folders.is_empty() {
			true => {
				vec![GmailFolder::new(&FolderRef::Role(FolderRole::Inbox))?]
			}
			false => self
				.folders
				.iter()
				.map(|folder| GmailFolder::new(&folder.parse::<FolderRef>()?))
				.collect::<Result<Vec<_>>>()?,
		};
		for folder in folders {
			mount.feed(GmailFeed {
				api: api.clone(),
				folder,
			});
		}
		OK
	}
}
