//! [`Outlook`], the tag.
use super::feed::*;
use super::files::*;
use super::folder::*;
use super::mail::*;
use crate::graph::*;
use crate::graph_hook::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The mailbox of a [`MicrosoftAccount`], on [`MailClient`].
///
/// ```bsx
/// <Outlook account=$entity:office verbs=["mail", "mail/send"] watch=["mail"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Outlook>)]
pub struct Outlook {
	#[entities]
	pub account: Entity,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `mail` for what arrives in each of `folders`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// The folders watched, each a role or an id as `mail/folders` has it, ie
	/// `id:AAMkAG`. The inbox where empty.
	#[reflect(default)]
	pub folders: Vec<SmolStr>,
	/// How often to ask what arrived, a minute by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl Outlook {
	const BASIC: &'static str = "Mail.ReadBasic";
	const READ: &'static str = "Mail.Read";
	const WRITE: &'static str = "Mail.ReadWrite";
	const SEND: &'static str = "Mail.Send";
	/// How long a subscription to mail may stand, 10,080 minutes
	/// ([Subscription lifetime](https://learn.microsoft.com/en-us/graph/api/resources/subscription#subscription-lifetime)),
	/// counted short.
	const WATCHED_FOR: Duration = Duration::from_secs(10_000 * 60);
}

impl ProductTag for Outlook {
	const ID: &'static str = "outlook";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }

	/// As the page of each method lists them. `Mail.ReadBasic` leaves out a
	/// mail's opening words, which a list gives.
	fn scopes() -> Vec<ScopeNeed> {
		let basic: &[&[&str]] =
			&[&[Self::BASIC], &[Self::READ], &[Self::WRITE]];
		let read: &[&[&str]] = &[&[Self::READ], &[Self::WRITE]];
		let change: &[&[&str]] = &[&[Self::WRITE]];
		[
			("mail/folders", basic),
			("mail/list", read),
			("mail/read", read),
			("mail/attachment", read),
			("mail/thread", read),
			("mail/mark", change),
			("mail/move", change),
			("mail/draft", change),
			("mail/send", &[&[Self::SEND]]),
			// the draft is read first for the id it goes under
			("mail/send-draft", &[
				&[Self::SEND, Self::BASIC],
				&[Self::SEND, Self::READ],
				&[Self::SEND, Self::WRITE],
			]),
			("watch/mail", basic),
		]
		.into_iter()
		.map(|(used_by, any_of)| MicrosoftAccount::need(used_by, any_of))
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		mount.vendor::<MicrosoftAccount>()?;
		let api = GraphApi::mailbox(mount)?;
		let files = OutlookFiles::new(api.clone(), mount)?;
		mount.contract(MailClient::new(OutlookMail {
			api: api.clone(),
			files,
		}))?;
		let folders = match self.folders.is_empty() {
			true => {
				vec![OutlookFolder::new(&FolderRef::Role(FolderRole::Inbox))?]
			}
			false => self
				.folders
				.iter()
				.map(|folder| OutlookFolder::new(&folder.parse::<FolderRef>()?))
				.collect::<Result<Vec<_>>>()?,
		};
		mount.hook(GraphHook {
			api: api.clone(),
			product: Self::ID,
			resource: OutlookFeed::RESOURCE,
			watched: GraphWatched::known(
				folders
					.iter()
					.map(|folder| {
						let folder = GraphApi::quoted(folder.name());
						format!("me/mailFolders({folder})/messages")
					})
					.collect(),
			),
			change_type: "created,deleted",
			longest: Self::WATCHED_FOR,
		});
		for folder in folders {
			mount.feed(OutlookFeed {
				api: api.clone(),
				folder,
			});
		}
		OK
	}
}
