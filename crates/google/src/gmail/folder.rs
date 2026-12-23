//! [`GmailFolder`], what a folder is where there are only labels.
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Where a mail is: beneath a label, or beneath none that would keep it out of
/// the archive.
///
/// `UNREAD` and `STARRED` are marks, and `IMPORTANT` and the inbox's tabs
/// (`CATEGORY_SOCIAL`) are folders to nobody
/// ([Labels](https://developers.google.com/workspace/gmail/api/guides/labels)).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum GmailFolder {
	Label(SmolStr),
	Archive,
}

impl GmailFolder {
	pub const UNREAD: &'static str = "UNREAD";
	pub const STARRED: &'static str = "STARRED";
	/// The id the archive goes by here, Gmail having no label for it.
	pub const ARCHIVE: &'static str = "ARCHIVE";
	const SENT: &'static str = "SENT";
	const DRAFT: &'static str = "DRAFT";
	/// Those a listing leaves out unless it is told not to.
	const BINS: [&'static str; 2] = ["SPAM", "TRASH"];

	/// # Errors
	/// Errors for a label that is no folder, ie `UNREAD`, and with
	/// [`MailError::NoFolder`] for a role Gmail has not got.
	pub fn new(folder: &FolderRef) -> Result<Self> {
		match folder {
			FolderRef::Role(FolderRole::Archive) => Self::Archive.xok(),
			FolderRef::Role(role) => Self::roles()
				.into_iter()
				.find(|(_, known)| known == role)
				.map(|(label, _)| Self::Label(label.into()))
				.ok_or_else(|| {
					MailError::NoFolder { role: role.clone() }.into()
				}),
			FolderRef::Id(id) if id.as_str() == Self::ARCHIVE => {
				Self::Archive.xok()
			}
			FolderRef::Id(id) if !Self::is_folder(id.as_str()) => bevybail!(
				"the label `{id}` is no folder: `mail/folders` lists those \
				 there are"
			),
			FolderRef::Id(id) => Self::Label(id.as_str().into()).xok(),
		}
	}

	/// One end of a move, which `SENT` and `DRAFT` cannot be, Gmail alone
	/// putting them on.
	///
	/// # Errors
	/// Errors with [`MailError::NoFolder`] for those, and as
	/// [`new`](Self::new).
	pub fn movable(folder: &FolderRef) -> Result<Self> {
		let folder = Self::new(folder)?;
		let role = match folder.label() {
			Some(Self::SENT) => FolderRole::Sent,
			Some(Self::DRAFT) => FolderRole::Drafts,
			_ => return folder.xok(),
		};
		Err(MailError::NoFolder { role }.into())
	}

	/// Every folder that `labels` put a mail in.
	pub fn ids(labels: &[SmolStr]) -> Result<Vec<FolderId>> {
		let mut folders = labels
			.iter()
			.filter(|label| Self::is_folder(label))
			.map(|label| FolderId::parse(label))
			.collect::<Result<Vec<_>>>()?;
		let is_kept_out = labels
			.iter()
			.any(|label| Self::roles().iter().any(|(kept, _)| kept == label));
		if !is_kept_out {
			folders.push(FolderId::parse(Self::ARCHIVE)?);
		}
		folders.xok()
	}

	/// The mailbox's folders, `labels` being its every label's id and name.
	pub fn list<'a>(
		labels: impl IntoIterator<Item = (&'a str, &'a str)>,
	) -> Result<Vec<MailFolder>> {
		let mut folders = vec![MailFolder {
			id: FolderId::parse(Self::ARCHIVE)?,
			path: vec!["Archive".into()],
			role: Some(FolderRole::Archive),
		}];
		for (id, name) in labels {
			if Self::is_folder(id) {
				folders.push(MailFolder {
					id: FolderId::parse(id)?,
					path: name.split('/').map(SmolStr::new).collect(),
					role: Self::roles()
						.into_iter()
						.find(|(label, _)| *label == id)
						.map(|(_, role)| role),
				});
			}
		}
		// Gmail's own first, and so a parent before what is nested in it
		folders.sort_by(|a, b| {
			(a.role.is_none(), &a.path).cmp(&(b.role.is_none(), &b.path))
		});
		folders.xok()
	}

	pub fn label(&self) -> Option<&str> {
		match self {
			Self::Label(label) => Some(label),
			Self::Archive => None,
		}
	}

	/// Whether a listing leaves this out unless it is told not to.
	pub fn is_bin(&self) -> bool {
		self.label()
			.is_some_and(|label| Self::BINS.contains(&label))
	}

	/// Whether `labels` put a mail here as a listing of here would show it, one
	/// thrown away being nowhere else.
	pub fn holds(&self, labels: &[SmolStr]) -> bool {
		(self.is_bin() || !Self::is_binned(labels))
			&& match self {
				Self::Label(label) => labels.contains(label),
				Self::Archive => !labels.iter().any(|label| {
					Self::roles().iter().any(|(kept, _)| kept == label)
				}),
			}
	}

	/// Whether any of `labels` is that of a bin.
	pub fn is_binned(labels: &[SmolStr]) -> bool {
		labels
			.iter()
			.any(|label| Self::BINS.contains(&label.as_str()))
	}

	/// The labels that are folders of Gmail's own.
	fn roles() -> [(&'static str, FolderRole); 5] {
		[
			("INBOX", FolderRole::Inbox),
			(Self::SENT, FolderRole::Sent),
			(Self::DRAFT, FolderRole::Drafts),
			("SPAM", FolderRole::Junk),
			("TRASH", FolderRole::Trash),
		]
	}

	/// Whether `label` is one of [`roles`](Self::roles) or a person's own.
	/// Gmail names its own in capitals, and a person's `Label_7`.
	fn is_folder(label: &str) -> bool {
		label.chars().any(|char| char.is_ascii_lowercase())
			|| Self::roles().iter().any(|(known, _)| *known == label)
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn folder(text: &str) -> Result<GmailFolder> {
		GmailFolder::new(&text.parse().unwrap())
	}

	#[beet::test]
	fn a_mark_is_no_folder() {
		folder("inbox")
			.unwrap()
			.xpect_eq(folder("id:INBOX").unwrap());
		folder("archive")
			.unwrap()
			.xpect_eq(folder("id:ARCHIVE").unwrap());
		folder("id:Label_7").unwrap();
		folder("id:UNREAD").unwrap_err();
		folder("id:CATEGORY_SOCIAL").unwrap_err();
		GmailFolder::movable(&"id:SENT".parse().unwrap())
			.unwrap_err()
			.downcast_ref::<MailError>()
			.unwrap()
			.xpect_eq(MailError::NoFolder {
				role: FolderRole::Sent,
			});
	}

	#[beet::test]
	fn what_nothing_keeps_is_archived() {
		let ids = |labels: &[&str]| {
			let labels =
				labels.iter().copied().map(SmolStr::new).collect::<Vec<_>>();
			GmailFolder::ids(&labels)
				.unwrap()
				.iter()
				.map(ToString::to_string)
				.collect::<Vec<_>>()
				.join(" ")
		};
		ids(&["INBOX", "UNREAD", "Label_7"])
			.as_str()
			.xpect_eq("INBOX Label_7");
		ids(&["IMPORTANT", "Label_7"])
			.as_str()
			.xpect_eq("Label_7 ARCHIVE");
		ids(&["SENT"]).as_str().xpect_eq("SENT");
	}

	/// A mail in the trash may keep the label of where it was.
	#[beet::test]
	fn holds_nothing_thrown_away() {
		let labels = ["INBOX", "TRASH"].map(SmolStr::new);
		folder("inbox").unwrap().holds(&labels).xpect_false();
		folder("trash").unwrap().holds(&labels).xpect_true();
		folder("inbox").unwrap().holds(&labels[..1]).xpect_true();
	}

	#[beet::test]
	fn parents_come_first() {
		GmailFolder::list([
			("Label_2", "Projects/Garden"),
			("UNREAD", "UNREAD"),
			("Label_1", "Projects"),
			("INBOX", "INBOX"),
		])
		.unwrap()
		.iter()
		.map(|folder| folder.id.to_string())
		.collect::<Vec<_>>()
		.join(" ")
		.as_str()
		.xpect_eq("ARCHIVE INBOX Label_1 Label_2");
	}
}
