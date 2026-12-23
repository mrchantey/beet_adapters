//! [`ImapFolder`], a folder and what it is for.
use crate::ids::*;
use base64::Engine;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ImapFolder {
	/// Its name as the server writes it.
	pub name: Bytes,
	pub path: Vec<SmolStr>,
	pub role: Option<FolderRole>,
}

impl ImapFolder {
	/// The inbox, whose name is the same in any case
	/// ([RFC 9051](https://www.rfc-editor.org/rfc/rfc9051.html#section-5.1)).
	const INBOX: &'static [u8] = b"INBOX";
	/// What a server says a folder is for
	/// ([RFC 6154](https://www.rfc-editor.org/rfc/rfc6154.html#section-2)).
	const ATTRIBUTES: [(&'static str, FolderRole); 5] = [
		("\\archive", FolderRole::Archive),
		("\\drafts", FolderRole::Drafts),
		("\\junk", FolderRole::Junk),
		("\\sent", FolderRole::Sent),
		("\\trash", FolderRole::Trash),
	];
	/// Folders of what is in others, and how each is told of.
	const VIEWS: [(&'static str, &'static str); 3] = [
		("\\all", Self::ALL),
		("\\flagged", "flagged"),
		("\\important", "important"),
	];
	const ALL: &'static str = "all";
	/// What mail programs call each where the server does not say.
	const NAMES: [(FolderRole, &'static [&'static str]); 5] = [
		(FolderRole::Archive, &["archive", "archives"]),
		(FolderRole::Drafts, &["drafts", "draft"]),
		(FolderRole::Junk, &[
			"junk",
			"spam",
			"junk e-mail",
			"junk email",
			"junk mail",
			"bulk mail",
		]),
		(FolderRole::Sent, &[
			"sent",
			"sent items",
			"sent messages",
			"sent mail",
		]),
		(FolderRole::Trash, &[
			"trash",
			"deleted items",
			"deleted messages",
			"deleted",
			"bin",
		]),
	];

	/// The folders a `LIST` tells of that hold mail, the inbox first and each
	/// after what it is in, no role given twice.
	pub fn all(listed: Vec<(Vec<SmolStr>, Option<char>, Bytes)>) -> Vec<Self> {
		// 1. each, and what its server says it is for
		let mut folders = listed
			.into_iter()
			.filter(|(attributes, ..)| {
				!attributes.iter().any(|attribute| {
					matches!(attribute.as_str(), "\\noselect" | "\\nonexistent")
				})
			})
			.map(|(attributes, separator, name)| {
				let is_inbox = name.eq_ignore_ascii_case(Self::INBOX);
				let said = |known: &str| {
					attributes.iter().any(|attribute| attribute == known)
				};
				let role = match is_inbox {
					true => Some(FolderRole::Inbox),
					false => Self::ATTRIBUTES
						.into_iter()
						.find(|(attribute, _)| said(attribute))
						.map(|(_, role)| role)
						.or_else(|| {
							Self::VIEWS
								.into_iter()
								.find(|(attribute, _)| said(attribute))
								.map(|(_, view)| {
									FolderRole::Unknown(view.into())
								})
						}),
				};
				Self {
					path: Self::path(&name, separator),
					name,
					role,
				}
			})
			.collect::<Vec<_>>();
		folders.sort_by(|left, right| {
			let is_other =
				|folder: &Self| folder.role != Some(FolderRole::Inbox);
			(is_other(left), &left.path).cmp(&(is_other(right), &right.path))
		});
		folders.dedup_by(|left, right| left.name == right.name);
		// 2. one of each role alone
		for index in 0..folders.len() {
			let (before, rest) = folders.split_at_mut(index);
			if let Some(role) = &rest[0].role
				&& before
					.iter()
					.any(|folder| folder.role.as_ref() == Some(role))
			{
				rest[0].role = None;
			}
		}
		// 3. by its name, where nothing is said to be for that
		for (role, names) in Self::NAMES {
			if folders
				.iter()
				.any(|folder| folder.role.as_ref() == Some(&role))
			{
				continue;
			}
			let named = names.iter().find_map(|name| {
				folders.iter().position(|folder| {
					folder.role.is_none()
						&& Self::is_top(&folder.path)
						&& folder
							.path
							.last()
							.is_some_and(|last| last.eq_ignore_ascii_case(name))
				})
			});
			if let Some(index) = named {
				folders[index].role = Some(role);
			}
		}
		folders
	}

	/// Its id, by which it is found again.
	pub fn id(&self) -> FolderId {
		FolderId::parse(&escape(&self.name))
			.expect("a folder has a name, written with no slash")
	}

	/// Whether it is only a view of what other folders hold.
	pub fn is_view(&self) -> bool {
		matches!(self.role, Some(FolderRole::Unknown(_)))
	}

	/// Whether it is searched where no folder is named, one of everything being
	/// for what is in no other.
	pub fn is_everywhere(&self) -> bool {
		match &self.role {
			Some(FolderRole::Junk | FolderRole::Trash) => false,
			Some(FolderRole::Unknown(view)) => view == Self::ALL,
			_ => true,
		}
	}

	/// Whether mail may be moved through it, which is not where only what this
	/// mailbox wrote belongs.
	pub fn takes_mail(&self) -> bool {
		!self.is_view()
			&& !matches!(self.role, Some(FolderRole::Sent | FolderRole::Drafts))
	}

	/// Whether it is in nothing but the inbox, where some servers keep all.
	fn is_top(path: &[SmolStr]) -> bool {
		match path {
			[_] => true,
			[parent, _] => parent.eq_ignore_ascii_case("INBOX"),
			_ => false,
		}
	}

	fn path(name: &[u8], separator: Option<char>) -> Vec<SmolStr> {
		let name = Self::decode(name);
		match separator {
			Some(separator) => name
				.split(separator)
				.filter(|part| !part.is_empty())
				.map(SmolStr::new)
				.collect::<Vec<_>>(),
			None => vec![name.as_str().into()],
		}
		.xmap(|path| match path.is_empty() {
			true => vec![name.into()],
			false => path,
		})
	}

	/// A name in letters, whether written in UTF-8 or as an older server does,
	/// ie `Entw&APw-rfe`
	/// ([RFC 3501](https://www.rfc-editor.org/rfc/rfc3501.html#section-5.1.3)).
	fn decode(name: &[u8]) -> String {
		let name = String::from_utf8_lossy(name);
		let mut text = String::new();
		let mut rest = name.as_ref();
		while let Some((before, after)) = rest.split_once('&') {
			text.push_str(before);
			let Some((shifted, after)) = after.split_once('-') else {
				return name.into();
			};
			match shifted {
				"" => text.push('&'),
				shifted => match Self::decode_shifted(shifted) {
					Some(letters) => text.push_str(&letters),
					None => return name.into(),
				},
			}
			rest = after;
		}
		text.push_str(rest);
		text
	}

	/// UTF-16 in base64 with a comma for its slash.
	fn decode_shifted(shifted: &str) -> Option<String> {
		let bytes = base64::engine::general_purpose::STANDARD_NO_PAD
			.decode(shifted.replace(',', "/"))
			.ok()?;
		let units = bytes
			.chunks(2)
			.map(|pair| match pair {
				[high, low] => Some(u16::from_be_bytes([*high, *low])),
				_ => None,
			})
			.collect::<Option<Vec<_>>>()?;
		String::from_utf16(&units).ok()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn folders(listed: &[(&str, &str)]) -> Vec<(String, Option<FolderRole>)> {
		listed
			.iter()
			.map(|(attributes, name)| {
				(
					attributes
						.split_ascii_whitespace()
						.map(SmolStr::new)
						.collect(),
					Some('/'),
					Bytes::copy_from_slice(name.as_bytes()),
				)
			})
			.collect::<Vec<_>>()
			.xmap(ImapFolder::all)
			.into_iter()
			.map(|folder| (folder.path.join(">"), folder.role))
			.collect()
	}

	#[beet::test]
	fn finds_roles() {
		// what a server says wins over what a folder is called
		folders(&[
			("", "Work/Sent"),
			("", "Sent"),
			("\\sent", "Gesendet"),
			("\\noselect", "Work"),
			("\\trash", "Papierkorb"),
			("\\trash", "Trash"),
			("\\all", "All Mail"),
			("", "inbox"),
			("", "INBOX/Spam"),
		])
		.xpect_eq(vec![
			("inbox".into(), Some(FolderRole::Inbox)),
			("All Mail".into(), Some(FolderRole::Unknown("all".into()))),
			("Gesendet".into(), Some(FolderRole::Sent)),
			("INBOX>Spam".into(), Some(FolderRole::Junk)),
			("Papierkorb".into(), Some(FolderRole::Trash)),
			("Sent".into(), None),
			("Trash".into(), None),
			("Work>Sent".into(), None),
		]);
	}

	#[beet::test]
	fn reads_names() {
		for (name, text) in [
			("Entw&APw-rfe", "Entw\u{fc}rfe"),
			("&U,BTFw-", "\u{53f0}\u{5317}"),
			("Tom &- Ann", "Tom & Ann"),
			("Caf\u{e9}", "Caf\u{e9}"),
			("AT&T", "AT&T"),
			("a&!!-b", "a&!!-b"),
		] {
			ImapFolder::decode(name.as_bytes()).xpect_eq(text);
		}
	}
}
