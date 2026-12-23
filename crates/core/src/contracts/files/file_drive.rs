//! [`FileDriveProvider`], what a drive's adapter writes, and [`FileDrive`], the
//! handle over it.
use crate::prelude::*;
use beet::prelude::*;

/// One drive, its items addressed by id.
pub trait FileDriveProvider: ProductProvider {
	/// What was tried for an ability the product has not got.
	fn lacks(&self, ability: FileAbility) -> Option<&'static str>;

	/// How [`replace`](Self::replace) and [`trash`](Self::trash) keep `expected`.
	fn guard(&self) -> WriteGuard;
	/// `None` where it is missing or in the trash.
	fn get(&self, id: FileId) -> Reply<Option<FileEntry>>;
	/// Immediate children, in no promised order.
	fn list(
		&self,
		folder: FileFolder,
		page: Option<PageCursor>,
	) -> Reply<Paged<FileEntry>>;
	/// The children of this name, the one a path means first. More than one
	/// only without [`FileAbility::UniqueNames`].
	fn find(&self, folder: FileFolder, name: SmolStr) -> Reply<Vec<FileEntry>>;
	/// By name or content as the product sees fit. May lag behind a write.
	fn search(
		&self,
		text: SmolStr,
		page: Option<PageCursor>,
	) -> Reply<Paged<FileEntry>>;
	/// Refused for a [`FileKind::VendorDocument`], naming `export`.
	fn read(&self, id: FileId) -> Reply<MediaBytes>;
	/// Add a file, never replacing or renaming one.
	fn create(
		&self,
		folder: FileFolder,
		name: SmolStr,
		body: MediaBytes,
		token: CallToken,
	) -> Reply<FileEntry>;
	fn create_folder(
		&self,
		folder: FileFolder,
		name: SmolStr,
		token: CallToken,
	) -> Reply<FileEntry>;
	/// New bytes, the id kept. With `expected`, only while it is that version.
	fn replace(
		&self,
		id: FileId,
		body: MediaBytes,
		expected: Option<FileVersion>,
	) -> Reply<FileEntry>;
	/// Into `folder` under `name`, a rename where the folder is its own.
	fn relocate(
		&self,
		id: FileId,
		folder: FileFolder,
		name: SmolStr,
	) -> Reply<FileEntry>;
	/// To the product's trash, and all a folder holds.
	fn trash(&self, id: FileId, expected: Option<FileVersion>) -> Reply;

	// by ability

	/// A vendor's document as one of its [`FileKind::VendorDocument`] exports.
	fn export(&self, id: FileId, format: MediaType) -> Reply<MediaBytes> {
		let _ = (id, format);
		Unsupported::reply(self, FileAbility::Export)
	}
	/// Hold every other writer through this adapter off `folder`. A drive
	/// guarding its writes as one step holds nothing, which is the default.
	fn lock(&self, folder: FileFolder) -> Reply<FolderLock> {
		let _ = folder;
		Box::pin(async { Ok(FolderLock::none()) })
	}
}

/// What not every drive has.
#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, Reflect, Serialize, Deserialize,
)]
pub enum FileAbility {
	/// A folder holds one item of a name.
	UniqueNames,
	Export,
	/// A create whose reply is lost is sent again, the vendor taking it once.
	Keyed,
}

#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, Reflect, Serialize, Deserialize,
)]
pub enum WriteGuard {
	/// The product checks and writes as one step.
	Atomic,
	/// We read the version, then write, so someone else may land between.
	Checked,
}

/// What only a drive can answer.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum FileDriveError {
	#[error("the folder already holds `{name}`")]
	NameTaken { name: SmolStr },
	#[error("the file `{id}` changed since it was read: read it again")]
	VersionMoved { id: FileId },
	/// A [`FileKind::VendorDocument`], read as bytes.
	#[error("`{id}` is a document with no bytes of its own: export it")]
	NoBytes { id: FileId },
}

vendor_ids! {
	/// The same after a rename or a move.
	pub struct FileId;
	/// Compared for equality alone.
	pub struct FileVersion;
}

/// In a route, `root` or the folder's id.
#[derive(
	Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Reflect,
)]
pub enum FileFolder {
	Root,
	Id(FileId),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct FileEntry {
	pub id: FileId,
	pub name: SmolStr,
	/// `None` where this account cannot see the folder it is in.
	pub parent: Option<FileFolder>,
	pub created: Option<Timestamp>,
	pub modified: Option<Timestamp>,
	/// Where a person signed in opens it, never a public link.
	pub link: Option<Url>,
	pub kind: FileKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum FileKind {
	Folder,
	File {
		size: u64,
		media_type: MediaType,
		version: FileVersion,
	},
	/// Of the product's own format, ie a Google Doc, with no bytes of its own.
	VendorDocument {
		exports: Vec<MediaType>,
	},
	Unknown(SmolStr),
}

/// Held until released, or until it lapses.
pub struct FolderLock {
	pub until: Option<Timestamp>,
	release: Option<Box<dyn FnOnce() -> Reply + Send + Sync>>,
}

impl FolderLock {
	/// A lock lapsing at `until`, given up early by `release`.
	pub fn new(
		until: Timestamp,
		release: impl 'static + Send + Sync + FnOnce() -> Reply,
	) -> Self {
		Self {
			until: Some(until),
			release: Some(Box::new(release)),
		}
	}
	/// Holding nothing, for a drive whose guard is [`WriteGuard::Atomic`].
	pub fn none() -> Self {
		Self {
			until: None,
			release: None,
		}
	}
	pub async fn release(self) -> Result {
		match self.release {
			Some(release) => release().await,
			None => OK,
		}
	}
}

impl core::fmt::Debug for FolderLock {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		f.debug_struct("FolderLock")
			.field("until", &self.until)
			.finish_non_exhaustive()
	}
}

/// One folder of the drive beside it as a [`BlobStore`], ie
/// `<Dropbox account=$entity:office {FileDriveStore{folder:"site"}}/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
pub struct FileDriveStore {
	pub folder: FwdPath,
}

contract_handle! {
	/// One drive, whichever product keeps it.
	pub struct FileDrive(FileDriveProvider, FileAbility);

	fn get(id: FileId) -> Option<FileEntry>;
	fn list(folder: FileFolder, page: Option<PageCursor>) -> Paged<FileEntry>;
	fn find(folder: FileFolder, name: SmolStr) -> Vec<FileEntry>;
	fn search(text: SmolStr, page: Option<PageCursor>) -> Paged<FileEntry>;
	fn read(id: FileId) -> MediaBytes;
	fn replace(
		id: FileId,
		body: MediaBytes,
		expected: Option<FileVersion>,
	) -> FileEntry;
	fn relocate(id: FileId, folder: FileFolder, name: SmolStr) -> FileEntry;
	fn trash(id: FileId, expected: Option<FileVersion>) -> ();
	fn export(id: FileId, format: MediaType) -> MediaBytes, needs Export;
	fn lock(folder: FileFolder) -> FolderLock;
}

impl FileDrive {
	/// [`FileDriveProvider::guard`].
	pub fn guard(&self) -> WriteGuard { self.provider.guard() }

	/// The item at a path, a segment at a time.
	pub async fn resolve(&self, path: &FwdPath) -> Result<Option<FileEntry>> {
		let mut folder = FileFolder::Root;
		let mut found = None::<FileEntry>;
		for segment in path.as_smol_path().to_string().split('/') {
			if segment.is_empty() {
				continue;
			}
			// a file holds nothing, so a path through one names nothing
			if let Some(entry) = found.take() {
				let FileKind::Folder = entry.kind else {
					return Ok(None);
				};
				folder = FileFolder::Id(entry.id);
			}
			found = self
				.find(folder.clone(), segment.into())
				.await?
				.into_iter()
				.next();
			if found.is_none() {
				return Ok(None);
			}
		}
		found.xok()
	}

	/// [`FileDriveProvider::create`], once for each token.
	pub fn create(
		&self,
		folder: FileFolder,
		name: SmolStr,
		body: MediaBytes,
		token: CallToken,
	) -> Reply<FileEntry> {
		let provider = self.provider.clone();
		CallReceipts::once(
			self.receipts.as_ref(),
			"files/create",
			token,
			(
				folder.clone(),
				name.clone(),
				body.media_type().clone(),
				Cid::new(Cid::RAW, body.bytes()).to_string(),
			),
			move |token| provider.create(folder, name, body, token),
			|entry| vec![entry.id.to_string().into()],
			self.created(),
		)
	}

	/// [`FileDriveProvider::create_folder`], once for each token.
	pub fn create_folder(
		&self,
		folder: FileFolder,
		name: SmolStr,
		token: CallToken,
	) -> Reply<FileEntry> {
		let provider = self.provider.clone();
		CallReceipts::once(
			self.receipts.as_ref(),
			"files/create-folder",
			token,
			(folder.clone(), name.clone()),
			move |token| provider.create_folder(folder, name, token),
			|entry| vec![entry.id.to_string().into()],
			self.created(),
		)
	}

	/// Reads again what a receipt says was made.
	fn created(
		&self,
	) -> impl 'static + Send + FnOnce(Vec<SmolStr>) -> Reply<FileEntry> + use<>
	{
		let provider = self.provider.clone();
		move |ids| {
			Box::pin(async move {
				let id = FileId::parse(
					ids.first().map(SmolStr::as_str).unwrap_or_default(),
				)?;
				provider.get(id.clone()).await?.ok_or_else(|| {
					bevyhow!(
						"`{id}` was created under this token and has since \
						 been removed"
					)
				})
			})
		}
	}
}

impl Contract for FileDrive {
	const PREFIX: &'static str = "files";
	fn verbs() -> Vec<Verb> {
		vec![
			Verb::read::<FilesGet>("files/get"),
			Verb::read::<FilesList>("files/list/:folder"),
			Verb::read::<FilesSearch>("files/search"),
			Verb::read::<FilesFind>("files/find/:folder"),
			Verb::read::<FilesRead>("files/read/:id"),
			Verb::read::<FilesExport>("files/export/:id"),
			Verb::write::<FilesCreate>("files/create"),
			Verb::write::<FilesCreateFolder>("files/create-folder/:folder"),
			Verb::write::<FilesReplace>("files/replace"),
			Verb::write::<FilesTrash>("files/trash/:id"),
			Verb::shared::<FilesMove>("files/move/:id")
				.shows(super::file_verbs::describe_move),
		]
	}
	fn provider(&self) -> &dyn ProductProvider { &*self.provider }
	fn with_receipts(mut self, receipts: CallReceipts) -> Self {
		self.receipts = Some(receipts);
		self
	}
}

impl core::str::FromStr for FileFolder {
	type Err = BevyError;
	fn from_str(text: &str) -> Result<Self> {
		match text {
			"root" => Self::Root.xok(),
			id => Self::Id(FileId::parse(id)?).xok(),
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// `site/`, holding `index.html`.
	struct OneFolder;

	impl OneFolder {
		fn entry(id: &str, name: &str, kind: FileKind) -> FileEntry {
			FileEntry {
				id: FileId::parse(id).unwrap(),
				name: name.into(),
				parent: None,
				created: None,
				modified: None,
				link: None,
				kind,
			}
		}
		fn refuse<T: 'static>() -> Reply<T> {
			Box::pin(async { Err(bevyhow!("only read here")) })
		}
	}

	impl ProductProvider for OneFolder {
		fn id(&self) -> &'static str { "one_folder" }
		fn describe(&self) -> String { "one folder".into() }
	}

	impl FileDriveProvider for OneFolder {
		fn lacks(&self, ability: FileAbility) -> Option<&'static str> {
			match ability {
				FileAbility::UniqueNames => None,
				FileAbility::Export => Some("it holds only files"),
				FileAbility::Keyed => Some("it keeps no tokens"),
			}
		}
		fn guard(&self) -> WriteGuard { WriteGuard::Atomic }
		fn get(&self, _id: FileId) -> Reply<Option<FileEntry>> {
			Self::refuse()
		}
		fn list(
			&self,
			_folder: FileFolder,
			_page: Option<PageCursor>,
		) -> Reply<Paged<FileEntry>> {
			Self::refuse()
		}
		fn find(
			&self,
			folder: FileFolder,
			name: SmolStr,
		) -> Reply<Vec<FileEntry>> {
			let folder = match folder {
				FileFolder::Root => "root".into(),
				FileFolder::Id(id) => id.to_string(),
			};
			let found = match (folder.as_str(), name.as_str()) {
				("root", "site") => {
					vec![Self::entry("f1", "site", FileKind::Folder)]
				}
				("f1", "index.html") => {
					vec![Self::entry("f2", "index.html", FileKind::File {
						size: 1,
						media_type: MediaType::Html,
						version: FileVersion::parse("1").unwrap(),
					})]
				}
				_ => Vec::new(),
			};
			Box::pin(async move { Ok(found) })
		}
		fn search(
			&self,
			_text: SmolStr,
			_page: Option<PageCursor>,
		) -> Reply<Paged<FileEntry>> {
			Self::refuse()
		}
		fn read(&self, _id: FileId) -> Reply<MediaBytes> { Self::refuse() }
		fn create(
			&self,
			_folder: FileFolder,
			_name: SmolStr,
			_body: MediaBytes,
			_token: CallToken,
		) -> Reply<FileEntry> {
			Self::refuse()
		}
		fn create_folder(
			&self,
			_folder: FileFolder,
			_name: SmolStr,
			_token: CallToken,
		) -> Reply<FileEntry> {
			Self::refuse()
		}
		fn replace(
			&self,
			_id: FileId,
			_body: MediaBytes,
			_expected: Option<FileVersion>,
		) -> Reply<FileEntry> {
			Self::refuse()
		}
		fn relocate(
			&self,
			_id: FileId,
			_folder: FileFolder,
			_name: SmolStr,
		) -> Reply<FileEntry> {
			Self::refuse()
		}
		fn trash(&self, _id: FileId, _expected: Option<FileVersion>) -> Reply {
			Self::refuse()
		}
	}

	#[beet::test]
	async fn resolves_a_path() {
		let drive = FileDrive::new(OneFolder);
		let resolve = async |path: &str| {
			drive
				.resolve(&FwdPath::new(path).unwrap())
				.await
				.unwrap()
				.map(|entry| entry.id.to_string())
		};
		resolve("site/index.html")
			.await
			.xpect_eq(Some("f2".to_string()));
		resolve("site").await.xpect_eq(Some("f1".to_string()));
		resolve("site/none.html").await.xpect_none();
		// a file holds nothing
		resolve("site/index.html/more").await.xpect_none();
	}

	#[beet::test]
	async fn refuses_what_it_lacks() {
		FileDrive::new(OneFolder)
			.export(FileId::parse("f2").unwrap(), MediaType::Markdown)
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("it holds only files");
	}
}
