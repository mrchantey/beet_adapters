//! [`OutlookFolder`], a folder by a name Graph takes.
use super::types::*;
use crate::graph::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// A folder by its id, or by the name Graph knows it by in every language
/// ([mailFolder](https://learn.microsoft.com/en-us/graph/api/resources/mailfolder)),
/// either of which may stand in a path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum OutlookFolder {
	/// One of [`ROLES`](Self::ROLES).
	Known(&'static str, FolderRole),
	Id(SmolStr),
}

impl OutlookFolder {
	pub const JUNK: &'static str = "junkemail";
	pub const TRASH: &'static str = "deleteditems";
	const SENT: &'static str = "sentitems";
	const DRAFTS: &'static str = "drafts";
	const ROLES: [(&'static str, FolderRole); 6] = [
		("inbox", FolderRole::Inbox),
		("archive", FolderRole::Archive),
		(Self::DRAFTS, FolderRole::Drafts),
		(Self::SENT, FolderRole::Sent),
		(Self::JUNK, FolderRole::Junk),
		(Self::TRASH, FolderRole::Trash),
	];
	/// Folders on each page.
	const PAGE: usize = 100;

	/// # Errors
	/// Errors with [`MailError::NoFolder`] for a role Outlook has not got.
	pub fn new(folder: &FolderRef) -> Result<Self> {
		let known = |is_it: &dyn Fn(&(&'static str, FolderRole)) -> bool| {
			Self::ROLES
				.into_iter()
				.find(is_it)
				.map(|(name, role)| Self::Known(name, role))
		};
		match folder {
			FolderRef::Role(role) => known(&|(_, known)| known == role)
				.ok_or_else(|| {
					MailError::NoFolder { role: role.clone() }.into()
				}),
			// Graph takes such a name for an id
			FolderRef::Id(id) => {
				known(&|(name, _)| name.eq_ignore_ascii_case(id.as_str()))
					.unwrap_or_else(|| Self::Id(id.as_str().into()))
					.xok()
			}
		}
	}

	/// One end of a move, which Sent and Drafts cannot be: what is in them says
	/// what Outlook has done with a mail.
	///
	/// # Errors
	/// Errors with [`MailError::NoFolder`] for those, and as
	/// [`new`](Self::new).
	pub fn movable(folder: &FolderRef) -> Result<Self> {
		match Self::new(folder)? {
			Self::Known(Self::SENT | Self::DRAFTS, role) => {
				Err(MailError::NoFolder { role }.into())
			}
			folder => folder.xok(),
		}
	}

	/// What stands for it in a path.
	pub fn name(&self) -> &str {
		match self {
			Self::Known(name, _) => name,
			Self::Id(id) => id,
		}
	}

	/// The path of what is beneath it, ie `["messages"]`.
	pub fn path<'a>(
		&'a self,
		beneath: impl IntoIterator<Item = &'a str>,
	) -> Url {
		GraphApi::me(["mailFolders", self.name()].into_iter().chain(beneath))
	}

	/// Its id, one known by name being asked for.
	///
	/// # Errors
	/// Errors with [`MailError::NoFolder`] for a role this mailbox has no
	/// folder of.
	pub async fn id(&self, api: &GraphApi) -> Result<SmolStr> {
		match self {
			Self::Id(id) => id.clone().xok(),
			Self::Known(_, role) => {
				self.entry(api).await?.map(|entry| entry.id).ok_or_else(|| {
					MailError::NoFolder { role: role.clone() }.into()
				})
			}
		}
	}

	/// The folder, `None` where this mailbox has no such one
	/// ([Get mailFolder](https://learn.microsoft.com/en-us/graph/api/mailfolder-get)).
	async fn entry(
		&self,
		api: &GraphApi,
	) -> Result<Option<OutlookFolderEntry>> {
		let request = Request::get(self.path([]))
			.with_param("$select", "id,displayName,childFolderCount");
		api.find("get folder", request).await
	}

	/// Refuses an id that is of Sent or Drafts, which only Graph can tell.
	pub async fn check_movable(api: &GraphApi, ids: &[&Self]) -> Result {
		let ids = ids
			.iter()
			.filter(|folder| matches!(folder, Self::Id(_)))
			.map(|folder| folder.name())
			.collect::<Vec<_>>();
		if ids.is_empty() {
			return OK;
		}
		for role in [FolderRole::Sent, FolderRole::Drafts] {
			let folder = Self::new(&FolderRef::Role(role.clone()))?;
			if ids.contains(&folder.id(api).await?.as_str()) {
				return Err(MailError::NoFolder { role }.into());
			}
		}
		OK
	}

	/// Every folder shown to a person, those at the top first, then each level
	/// beneath
	/// ([List mailFolders](https://learn.microsoft.com/en-us/graph/api/user-list-mailfolders)).
	pub async fn list(api: &GraphApi) -> Result<Vec<MailFolder>> {
		// 1. the top, asked for alone before anything is asked at once
		let mut level = Self::children(api, GraphApi::me(["mailFolders"]))
			.await?
			.into_iter()
			.map(|entry| (Vec::new(), entry))
			.collect::<Vec<_>>();
		// 2. which of them is which, their names being in the person's language
		let roles = Self::ROLES
			.into_iter()
			.chain([("outbox", FolderRole::Unknown("outbox".into()))])
			.map(|(name, role)| async move {
				Self::Known(name, role.clone())
					.entry(api)
					.await?
					.map(|entry| (entry.id, role))
					.xok::<BevyError>()
			});
		let roles = async_ext::try_join_all_bounded(GraphApi::AT_ONCE, roles)
			.await?
			.into_iter()
			.flatten()
			.collect::<HashMap<_, _>>();
		// 3. each level, and the one beneath it
		let mut folders = Vec::new();
		while !level.is_empty() {
			let mut parents = Vec::new();
			for (mut path, entry) in level {
				path.push(entry.display_name);
				folders.push(MailFolder {
					id: FolderId::parse(&entry.id)?,
					path: path.clone(),
					role: roles.get(&entry.id).cloned(),
				});
				if entry.child_folder_count > 0 {
					parents.push((path, entry.id));
				}
			}
			let children = parents.into_iter().map(|(path, id)| async move {
				Self::children(api, Self::Id(id).path(["childFolders"]))
					.await?
					.into_iter()
					.map(|entry| (path.clone(), entry))
					.collect::<Vec<_>>()
					.xok::<BevyError>()
			});
			level =
				async_ext::try_join_all_bounded(GraphApi::AT_ONCE, children)
					.await?
					.into_iter()
					.flatten()
					.collect();
		}
		folders.xok()
	}

	/// The id of Junk, of Trash and of each folder within them, which a list of
	/// the whole mailbox does not leave out.
	pub async fn bins(api: &GraphApi) -> Result<Vec<SmolStr>> {
		let mut bins = Vec::new();
		let mut parents = Vec::new();
		for (name, role) in [
			(Self::JUNK, FolderRole::Junk),
			(Self::TRASH, FolderRole::Trash),
		] {
			parents.extend(Self::Known(name, role).entry(api).await?);
		}
		while let Some(folder) = parents.pop() {
			if folder.child_folder_count > 0 {
				let path = Self::Id(folder.id.clone());
				let path = path.path(["childFolders"]);
				parents.extend(Self::children(api, path).await?);
			}
			bins.push(folder.id);
		}
		bins.xok()
	}

	async fn children(
		api: &GraphApi,
		path: Url,
	) -> Result<Vec<OutlookFolderEntry>> {
		let request = Request::get(path)
			.with_param("$select", "id,displayName,childFolderCount")
			.with_param("$top", &Self::PAGE.to_string());
		api.all("list folders", request).await
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn no_folder(answer: Result<OutlookFolder>) -> FolderRole {
		match answer.unwrap_err().downcast_ref::<MailError>() {
			Some(MailError::NoFolder { role }) => role.clone(),
			other => panic!("{other:?}"),
		}
	}

	/// A name Graph knows is that folder, however it is asked for.
	#[beet::test]
	fn a_name_is_its_role() {
		let folder = |text: &str| text.parse::<FolderRef>().unwrap();
		OutlookFolder::new(&folder("trash"))
			.unwrap()
			.xpect_eq(OutlookFolder::new(&folder("id:DeletedItems")).unwrap());
		OutlookFolder::new(&folder("id:AAMk-1="))
			.unwrap()
			.path(["messages"])
			.to_string()
			.as_str()
			.xpect_eq("me/mailFolders/AAMk-1=/messages");
		no_folder(OutlookFolder::movable(&folder("sent")))
			.xpect_eq(FolderRole::Sent);
		no_folder(OutlookFolder::movable(&folder("id:drafts")))
			.xpect_eq(FolderRole::Drafts);
		let other = FolderRole::Unknown("outbox".into());
		no_folder(OutlookFolder::new(&FolderRef::Role(other.clone())))
			.xpect_eq(other);
	}
}
