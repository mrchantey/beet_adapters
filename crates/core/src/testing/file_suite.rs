//! The suite of [`FileDrive`].
use super::*;
use crate::prelude::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

/// What a mock holds for the suite of [`FileDrive`].
#[derive(Debug, Clone)]
pub struct FileMockIds {
	/// A folder of the drive's root holding at least three pages of items, a
	/// folder and a file with bytes among them, and beside them one in the
	/// trash.
	pub folder: FileId,
	/// Its name.
	pub name: SmolStr,
	/// What it holds.
	pub items: Vec<FileId>,
	/// One of `items`, whose name no other has.
	pub file: FileId,
	/// The bytes of `file`.
	pub bytes: Bytes,
	/// What was in `folder` and is in the trash.
	pub trashed: FileId,
	/// One of `items` with no bytes of its own. `None` where the product lacks
	/// [`FileAbility::Export`].
	pub document: Option<FileId>,
	/// Two of `items` sharing a name, the one a path means first. `None` where
	/// the product has [`FileAbility::UniqueNames`].
	pub twins: Option<[FileId; 2]>,
	/// A text that a search finds in `found` and nothing else.
	pub text: SmolStr,
	/// At least three pages of items.
	pub found: Vec<FileId>,
}

impl ContractSuite for FileDrive {
	type MockIds = FileMockIds;

	fn run(handle: Self, mock: MockTransport, ids: Self::MockIds) -> Reply {
		Box::pin(async move {
			let suite = FileSuite {
				checks: ContractChecks::new(&mock),
				handle,
				ids,
			};
			suite.listings().await?;
			suite.finds().await?;
			suite.searches().await?;
			suite.gets().await?;
			suite.reads().await?;
			suite.exports().await?;
			suite.creates().await?;
			suite.replaces().await?;
			suite.relocates().await?;
			suite.trashes().await?;
			suite.settles().await?;
			suite.locks().await?;
			suite.checks.hides_credential(&suite.handle)
		})
	}
}

struct FileSuite {
	checks: ContractChecks,
	handle: FileDrive,
	ids: FileMockIds,
}

impl FileSuite {
	/// Longer than taking a free lock takes.
	const EARLY: Duration = Duration::from_millis(1_500);

	fn folder(&self) -> FileFolder { FileFolder::Id(self.ids.folder.clone()) }

	/// Everything in a folder and no other, over all its pages.
	async fn listings(&self) -> Result {
		let ask = |page| self.handle.list(self.folder(), page);
		let entries = self.checks.pages("list", ask).await?;
		self.expect_items("list", &entries, &self.ids.items)?;
		for entry in &entries {
			let is_in = entry.parent == Some(self.folder());
			self.expect("list", "folder each is in", is_in)?;
			self.expect("list", "name of each", !entry.name.is_empty())?;
		}
		let has = |kind: fn(&FileKind) -> bool| {
			entries.iter().any(|entry| kind(&entry.kind))
		};
		self.expect("list", "folder in it", {
			has(|kind| matches!(kind, FileKind::Folder))
		})?;
		self.expect("list", "file in it", {
			has(|kind| matches!(kind, FileKind::File { .. }))
		})?;
		// the root is a folder like another
		let root = self
			.checks
			.listing("list", |page| self.handle.list(FileFolder::Root, page))
			.await?;
		self.expect("list` of the root", "folder of its mock", {
			root.iter().any(|entry| {
				entry.id == self.ids.folder && entry.name == self.ids.name
			})
		})?;
		self.checks.read("list", || ask(None)).await?;
		self.checks.missing_parent("list", || ask(None)).await
	}

	/// Each item of a name, and a path by them.
	async fn finds(&self) -> Result {
		let file = self.get("get", &self.ids.file).await?;
		let ask = || self.handle.find(self.folder(), file.name.clone());
		let found = self.checks.ok("find", ask().await)?;
		self.expect("find", "one item of its name", found == [file.clone()])?;
		let nobody = "no such name.txt";
		let found = self.handle.find(self.folder(), nobody.into()).await;
		let found = self.checks.ok("find", found)?;
		self.expect("find", "nothing, there being none", found.is_empty())?;
		// 1. a name read as text, whatever the product's query makes of it
		let name = "Ann's \\ 50% \"best\".txt";
		if !self.handle.supports(FileAbility::UniqueNames) {
			let entry = self.create(name, "quoted").await?;
			let found = self.handle.find(self.folder(), name.into()).await;
			let found = self.checks.ok("find", found)?;
			self.expect("find", "item of a quoted name", found == [entry])?;
		}
		// 2. two of one
		let has_twins = !self.handle.supports(FileAbility::UniqueNames);
		match (&self.ids.twins, has_twins) {
			(Some(twins), true) => {
				let first = self.get("get", &twins[0]).await?;
				let found =
					self.handle.find(self.folder(), first.name.clone()).await;
				let found = self.checks.ok("find", found)?;
				self.expect("find", "twins, the one a path means first", {
					found.iter().map(|entry| &entry.id).eq(twins)
				})?;
				let path = format!("{}/{}", self.ids.name, first.name);
				let resolved = self.resolve(&path).await?;
				self.expect("resolve", "first of two", {
					resolved == Some(first)
				})?;
			}
			(None, false) => {}
			(Some(_), false) => bevybail!(
				"`find` gives two of one name, and `UniqueNames` is declared"
			),
			(None, true) => bevybail!(
				"give two files of one name in the mock, or declare \
				 `UniqueNames`"
			),
		}
		// 3. by path
		let path = format!("{}/{}", self.ids.name, file.name);
		let resolved = self.resolve(&path).await?;
		self.expect(
			"resolve",
			"file of its path",
			resolved == Some(file.clone()),
		)?;
		self.checks.read("find", ask).await
	}

	async fn searches(&self) -> Result {
		let ask = |page| self.handle.search(self.ids.text.clone(), page);
		let found = self.checks.pages("search", ask).await?;
		self.expect_items("search", &found, &self.ids.found)?;
		self.checks.read("search", || ask(None)).await
	}

	/// Each item as it was listed, none missing or in the trash.
	async fn gets(&self) -> Result {
		let entries = self
			.checks
			.listing("list", |page| self.handle.list(self.folder(), page))
			.await?;
		for listed in entries {
			let entry = self.get("get", &listed.id).await?;
			if entry != listed {
				bevybail!("`get` gave {entry:?}, where `list` has {listed:?}");
			}
		}
		let trashed = self.handle.get(self.ids.trashed.clone()).await;
		let trashed = self.checks.ok("get", trashed)?;
		self.expect("get", "`None` for one in the trash", trashed.is_none())?;
		let ask = || self.handle.get(self.ids.file.clone());
		self.checks.read("get", ask).await?;
		self.checks.missing("get", ask).await
	}

	/// A file's bytes, and a refusal for what has none.
	async fn reads(&self) -> Result {
		let ask = || self.handle.read(self.ids.file.clone());
		let body = self.checks.ok("read", ask().await)?;
		self.expect("read", "bytes", *body.bytes() == *self.ids.bytes)?;
		let entry = self.get("get", &self.ids.file).await?;
		let is_its = match &entry.kind {
			FileKind::File {
				size, media_type, ..
			} => {
				*size == self.ids.bytes.len() as u64
					&& media_type == body.media_type()
			}
			_ => false,
		};
		self.expect("read", "size and media type as listed", is_its)?;
		if let Some(document) = &self.ids.document {
			let refused = self.handle.read(document.clone()).await.err();
			let no_bytes = FileDriveError::NoBytes {
				id: document.clone(),
			};
			self.expect("read` of a document", "`NoBytes`", {
				Self::is(refused, &no_bytes)
			})?;
		}
		self.checks.read_bytes("read", ask).await?;
		self.checks.missing_parent("read", ask).await
	}

	/// A document as each format it says it has.
	async fn exports(&self) -> Result {
		let has = self.handle.supports(FileAbility::Export);
		let (Some(document), true) = (&self.ids.document, has) else {
			let id = self.ids.file.clone();
			let answer = self.handle.export(id, MediaType::Text);
			self.checks.ability("export", has, answer).await?;
			return OK;
		};
		let entry = self.get("get", document).await?;
		let FileKind::VendorDocument { exports } = entry.kind else {
			bevybail!("`get` gave the document of its mock as {entry:?}");
		};
		self.expect("get", "exports of a document", !exports.is_empty())?;
		for format in &exports {
			let body =
				self.handle.export(document.clone(), format.clone()).await;
			let body = self.checks.ok("export", body)?;
			self.expect("export", "format", body.media_type() == format)?;
			self.expect("export", "bytes", !body.bytes().is_empty())?;
		}
		let ask = || self.handle.export(document.clone(), exports[0].clone());
		self.checks.read_bytes("export", ask).await?;
		self.checks.missing_parent("export", ask).await
	}

	/// A file and a folder, each once for each token, and never over another.
	async fn creates(&self) -> Result {
		// 1. as it was asked for
		let name = Self::name(self.checks.next_act());
		let entry = self.create(&name, "first").await?;
		let is_its = entry.name == name
			&& entry.parent == Some(self.folder())
			&& entry == self.get("create", &entry.id).await?;
		self.expect("create", "file as it is read", is_its)?;
		self.expect_bytes("create", &entry.id, "first").await?;
		// 2. beside another of its name, or not at all
		let has_unique = self.handle.supports(FileAbility::UniqueNames);
		match (self.create(&name, "second").await, has_unique) {
			(Err(err), true) => {
				let taken = FileDriveError::NameTaken {
					name: name.as_str().into(),
				};
				self.expect("create` of a name taken", "`NameTaken`", {
					Self::is(Some(err), &taken)
				})?;
			}
			(Ok(second), false) => {
				self.expect("create` of a name taken", "second file", {
					second.id != entry.id
				})?;
			}
			(Ok(_), true) => bevybail!(
				"`create` took a name twice, and `UniqueNames` is declared"
			),
			(Err(err), false) => return Err(err),
		}
		self.expect_bytes("create` of a name taken", &entry.id, "first")
			.await?;
		// 3. once
		let is_keyed = self.handle.supports(FileAbility::Keyed);
		let happened = |act| self.count(Self::name(act));
		self.checks
			.act(
				"create",
				is_keyed,
				|act, token| {
					self.handle.create(
						self.folder(),
						Self::name(act).into(),
						Self::text("once"),
						token,
					)
				},
				happened,
			)
			.await?;
		// 4. a folder, which holds what is put in it
		let name = Self::name(self.checks.next_act());
		let folder = self
			.handle
			.create_folder(
				self.folder(),
				name.as_str().into(),
				CallToken::mint(),
			)
			.await;
		let folder = self.checks.ok("create folder", folder)?;
		let is_its = folder.name == name
			&& folder.kind == FileKind::Folder
			&& folder == self.get("create folder", &folder.id).await?;
		self.expect("create folder", "folder as it is read", is_its)?;
		let inner = self
			.handle
			.create(
				FileFolder::Id(folder.id.clone()),
				"inner.txt".into(),
				Self::text("inner"),
				CallToken::mint(),
			)
			.await;
		let inner = self.checks.ok("create", inner)?;
		let path = format!("{}/{name}/inner.txt", self.ids.name);
		let resolved = self.resolve(&path).await?;
		self.expect("resolve", "file two deep", resolved == Some(inner))?;
		self.checks
			.act(
				"create folder",
				is_keyed,
				|act, token| {
					self.handle.create_folder(
						self.folder(),
						Self::name(act).into(),
						token,
					)
				},
				happened,
			)
			.await
	}

	/// New bytes under the same id, and none over a version that moved.
	async fn replaces(&self) -> Result {
		let name = Self::name(self.checks.next_act());
		let first = self.create(&name, "first").await?;
		let version = Self::version(&first)?;
		let replace = |text: &str, expected: Option<&FileVersion>| {
			self.handle.replace(
				first.id.clone(),
				Self::text(text),
				expected.cloned(),
			)
		};
		// 1. at the version it is, and whatever that is
		let mut last = version.clone();
		for expected in [Some(&version), None] {
			let what = "replace";
			let entry =
				self.checks.ok(what, replace("longer", expected).await)?;
			let is_kept = entry.id == first.id && entry.name == first.name;
			self.expect(what, "id and name kept", is_kept)?;
			self.expect_bytes(what, &first.id, "longer").await?;
			let current = Self::version(&entry)?;
			if expected.is_some() {
				self.expect(what, "new version", current != last)?;
			}
			last = current;
		}
		// 2. not at one before
		let refused = replace("too late", Some(&version)).await.err();
		let moved = FileDriveError::VersionMoved {
			id: first.id.clone(),
		};
		self.expect("replace", "`VersionMoved`", Self::is(refused, &moved))?;
		self.expect_bytes("replace", &first.id, "longer").await?;
		// 3. one that is not there
		self.checks
			.missing_parent("replace", || replace("gone", None))
			.await
	}

	/// Another name, another folder, the same id.
	async fn relocates(&self) -> Result {
		let entry = self
			.create(&Self::name(self.checks.next_act()), "moved")
			.await?;
		let into = self
			.handle
			.create_folder(
				self.folder(),
				Self::name(self.checks.next_act()).into(),
				CallToken::mint(),
			)
			.await;
		let into = FileFolder::Id(self.checks.ok("create folder", into)?.id);
		for (folder, name) in [
			(self.folder(), "renamed.txt"),
			(into.clone(), "renamed.txt"),
			(FileFolder::Root, "both at once.txt"),
			(into, "both at once.txt"),
		] {
			let moved = self
				.handle
				.relocate(entry.id.clone(), folder.clone(), name.into())
				.await;
			let moved = self.checks.ok("relocate", moved)?;
			let read = self.get("relocate", &entry.id).await?;
			let is_in = match &folder {
				// a drive may name its root by an id
				FileFolder::Root => self
					.checks
					.ok("find", self.handle.find(folder, name.into()).await)?
					.iter()
					.any(|found| found.id == entry.id),
				folder => read.parent.as_ref() == Some(folder),
			};
			self.expect("relocate", "folder", is_in)?;
			self.expect("relocate", "name", read.name == name)?;
			self.expect("relocate", "item as it is read", moved == read)?;
		}
		self.expect_bytes("relocate", &entry.id, "moved").await?;
		// over another of its name, or beside it
		let name = Self::name(self.checks.next_act());
		self.create(&name, "there first").await?;
		let moved = self
			.handle
			.relocate(entry.id.clone(), self.folder(), name.as_str().into())
			.await;
		match self.handle.supports(FileAbility::UniqueNames) {
			true => {
				let taken = FileDriveError::NameTaken {
					name: name.as_str().into(),
				};
				self.expect("relocate` to a name taken", "`NameTaken`", {
					Self::is(moved.err(), &taken)
				})?;
			}
			false => {
				self.checks.ok("relocate", moved)?;
				let count = self.count(name).await?;
				self.expect("relocate` to a name taken", "both", count == 2)?;
			}
		}
		self.checks
			.missing_parent("relocate", || {
				self.handle.relocate(
					entry.id.clone(),
					self.folder(),
					"gone.txt".into(),
				)
			})
			.await
	}

	/// Out of every reading, a folder with all it holds.
	async fn trashes(&self) -> Result {
		// 1. a file, unless it moved on
		let name = Self::name(self.checks.next_act());
		let entry = self.create(&name, "first").await?;
		let version = Self::version(&entry)?;
		let replaced = self
			.handle
			.replace(entry.id.clone(), Self::text("second"), None)
			.await;
		let replaced = self.checks.ok("replace", replaced)?;
		let refused = self
			.handle
			.trash(entry.id.clone(), Some(version))
			.await
			.err();
		let moved = FileDriveError::VersionMoved {
			id: entry.id.clone(),
		};
		self.expect("trash", "`VersionMoved`", Self::is(refused, &moved))?;
		self.expect_bytes("trash", &entry.id, "second").await?;
		let version = Self::version(&replaced)?;
		let trashed = self.handle.trash(entry.id.clone(), Some(version)).await;
		self.checks.ok("trash", trashed)?;
		self.expect_gone(&entry.id).await?;
		let count = self.count(name).await?;
		self.expect("trash", "absence from its folder", count == 0)?;
		// 2. a folder
		let folder = self
			.handle
			.create_folder(
				self.folder(),
				Self::name(self.checks.next_act()).into(),
				CallToken::mint(),
			)
			.await;
		let folder = self.checks.ok("create folder", folder)?.id;
		let inner = self
			.handle
			.create(
				FileFolder::Id(folder.clone()),
				"inner.txt".into(),
				Self::text("inner"),
				CallToken::mint(),
			)
			.await;
		let inner = self.checks.ok("create", inner)?.id;
		let trashed = self.handle.trash(folder.clone(), None).await;
		self.checks.ok("trash", trashed)?;
		self.expect_gone(&folder).await?;
		self.expect_gone(&inner).await
	}

	/// A change whose reply is lost or malformed is made, or is said to be
	/// unknown.
	async fn settles(&self) -> Result {
		let Self { checks, handle, .. } = self;
		// 1. a file for each act
		let made = Arc::new(Mutex::new(HashMap::<usize, FileEntry>::default()));
		let ready = |act| -> Reply {
			let created = handle.create(
				self.folder(),
				Self::name(act).into(),
				Self::text("first"),
				CallToken::mint(),
			);
			let made = made.clone();
			Box::pin(async move {
				let entry = created.await?;
				made.lock()
					.unwrap_or_else(PoisonError::into_inner)
					.insert(act, entry);
				OK
			})
		};
		let entry = |act| {
			made.lock()
				.unwrap_or_else(PoisonError::into_inner)
				.get(&act)
				.cloned()
				.ok_or_else(|| bevyhow!("no file was created for act {act}"))
		};
		let get = |act| -> Reply<Option<FileEntry>> {
			let entry = entry(act);
			let handle = handle.clone();
			Box::pin(async move { handle.get(entry?.id).await })
		};
		// 2. each change to one
		checks
			.settles(
				"replace",
				ready,
				|act| {
					let entry = entry(act);
					let handle = handle.clone();
					Box::pin(async move {
						let entry = entry?;
						let version = Self::version(&entry)?;
						let body = Self::text("second");
						handle.replace(entry.id, body, Some(version)).await
					})
				},
				|act| {
					let entry = entry(act);
					let handle = handle.clone();
					Box::pin(async move {
						let body = handle.read(entry?.id).await?;
						(body.bytes().as_ref() == b"second").xok()
					})
				},
			)
			.await?;
		let name = |act| SmolStr::new(format!("found {act}.txt"));
		checks
			.settles(
				"relocate",
				ready,
				|act| {
					let entry = entry(act);
					let handle = handle.clone();
					let folder = self.folder();
					Box::pin(async move {
						handle.relocate(entry?.id, folder, name(act)).await
					})
				},
				|act| {
					let found = get(act);
					Box::pin(async move {
						found
							.await?
							.is_some_and(|entry| entry.name == name(act))
							.xok()
					})
				},
			)
			.await?;
		checks
			.settles(
				"trash",
				ready,
				|act| {
					let entry = entry(act);
					let handle = handle.clone();
					Box::pin(async move { handle.trash(entry?.id, None).await })
				},
				|act| {
					let found = get(act);
					Box::pin(async move { found.await?.is_none().xok() })
				},
			)
			.await
	}

	/// Nobody else holds a folder that is held, and somebody does once it is
	/// not.
	async fn locks(&self) -> Result {
		let ask = || self.handle.lock(self.folder());
		let held = self.checks.ok("lock", ask().await)?;
		let Some(until) = held.until else {
			let is_atomic = self.handle.guard() == WriteGuard::Atomic;
			self.expect("lock", "end, its guard being `Checked`", is_atomic)?;
			return self.checks.ok("lock", held.release().await);
		};
		self.expect("lock", "end to come", until > Timestamp::now())?;
		// 1. its holder writes meanwhile
		let name = Self::name(self.checks.next_act());
		let entry = self.create(&name, "first").await?;
		let version = Self::version(&entry)?;
		let replaced = self
			.handle
			.replace(entry.id.clone(), Self::text("second"), Some(version))
			.await;
		self.checks
			.ok("replace` while its folder is held", replaced)?;
		// 2. and another waits, however often it asks
		let mut second = ask();
		let early = async_ext::timeout(Self::EARLY, &mut second);
		// a js timer is polled only on the thread that made it
		#[cfg(target_arch = "wasm32")]
		let early = beet::exports::SendWrapper::new(early);
		let early = early.await;
		self.expect("lock", "folder to one alone", early.is_err())?;
		self.checks.ok("lock", held.release().await)?;
		// 3. and has it then
		let second = self.checks.ok("lock", second.await)?;
		self.checks.ok("lock", second.release().await)?;
		// 4. as often as it is wanted
		let again = self.checks.ok("lock", ask().await)?;
		self.checks.ok("lock", again.release().await)
	}

	// ---- what the checks are made of ----

	/// The name of the act of this number, unlike any the mock holds.
	fn name(act: usize) -> String { format!("conformance {act}.txt") }

	fn text(text: &str) -> MediaBytes {
		MediaBytes::new(MediaType::Text, Bytes::from(text.to_string()))
	}

	async fn create(&self, name: &str, text: &str) -> Result<FileEntry> {
		self.handle
			.create(
				self.folder(),
				name.into(),
				Self::text(text),
				CallToken::mint(),
			)
			.await
	}

	async fn get(&self, what: &str, id: &FileId) -> Result<FileEntry> {
		let found = self.handle.get(id.clone()).await;
		self.checks
			.ok(what, found)?
			.ok_or_else(|| bevyhow!("after `{what}` there is no item `{id}`"))
	}

	async fn resolve(&self, path: &str) -> Result<Option<FileEntry>> {
		let found = self.handle.resolve(&FwdPath::new(path)?).await;
		self.checks.ok("resolve", found)
	}

	/// How many items of the folder have this name.
	fn count(&self, name: String) -> Reply<usize> {
		let found = self.handle.find(self.folder(), name.into());
		Box::pin(async move { found.await?.len().xok() })
	}

	fn version(entry: &FileEntry) -> Result<FileVersion> {
		match &entry.kind {
			FileKind::File { version, .. } => version.clone().xok(),
			_ => bevybail!("a file was kept as {:?}", entry.kind),
		}
	}

	fn is(err: Option<BevyError>, expected: &FileDriveError) -> bool {
		err.is_some_and(|err| {
			err.downcast_ref::<FileDriveError>() == Some(expected)
		})
	}

	async fn expect_bytes(
		&self,
		what: &str,
		id: &FileId,
		text: &str,
	) -> Result {
		let body = self.handle.read(id.clone()).await;
		let body = self.checks.ok("read", body)?;
		self.expect(what, "bytes", *body.bytes() == *text.as_bytes())
	}

	async fn expect_gone(&self, id: &FileId) -> Result {
		let found = self.handle.get(id.clone()).await;
		let found = self.checks.ok("get", found)?;
		self.expect("trash", "absence", found.is_none())
	}

	/// `entries` are those of `ids`, each once and in any order.
	fn expect_items(
		&self,
		what: &str,
		entries: &[FileEntry],
		ids: &[FileId],
	) -> Result {
		let sorted = |mut ids: Vec<FileId>| {
			ids.sort_by(|one, other| one.as_str().cmp(other.as_str()));
			ids
		};
		let found =
			sorted(entries.iter().map(|entry| entry.id.clone()).collect());
		let ids = sorted(ids.to_vec());
		match found == ids {
			true => OK,
			false => bevybail!(
				"`{what}` gave {found:?}, where its mock holds {ids:?}"
			),
		}
	}

	fn expect(&self, what: &str, field: &str, holds: bool) -> Result {
		match holds {
			true => OK,
			false => bevybail!("`{what}` did not give its {field}"),
		}
	}
}
