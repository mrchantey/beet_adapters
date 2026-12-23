//! [`GoogleDriveFiles`], a person's files on the contract.
use super::api::*;
use super::lock::*;
use super::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

#[derive(Clone)]
pub(super) struct GoogleDriveFiles {
	pub api: DriveApi,
	pub lock: DriveLock,
}

impl GoogleDriveFiles {
	/// What Drive calls the folder all others are in.
	const ROOT: &'static str = "root";

	fn id(folder: &FileFolder) -> &str {
		match folder {
			FileFolder::Root => Self::ROOT,
			FileFolder::Id(id) => id.as_str(),
		}
	}

	async fn page(
		&self,
		query: String,
		page: Option<PageCursor>,
	) -> Result<Paged<FileEntry>> {
		let found = self
			.api
			.list(Some(&query), page.as_ref().map(PageCursor::as_str))
			.await?;
		Paged {
			items: found
				.files
				.into_iter()
				.filter(|file| !file.is_lock())
				.map(DriveFile::entry)
				.collect::<Result<Vec<_>>>()?,
			next: found.next_page_token.map(PageCursor::new),
		}
		.xok()
	}

	async fn add(
		&self,
		folder: FileFolder,
		name: SmolStr,
		media_type: &str,
		body: Option<MediaBytes>,
	) -> Result<FileEntry> {
		let folder = Self::id(&folder);
		let lasts = Self::lasts(&body);
		let hold = self.lock.hold(folder, false, lasts).await?;
		let created = async {
			let [id] = self.api.reserve::<1>().await?;
			let about = json!({
				"name": name,
				"parents": [folder],
				"mimeType": media_type,
			});
			self.api.create(&id, about, body.as_ref()).await
		}
		.await;
		self.lock.give_up(hold).await;
		created?.file.entry()
	}

	fn lasts(body: &Option<MediaBytes>) -> Duration {
		DriveLock::lasts(body.as_ref().map_or(0, |body| body.bytes().len()))
	}

	/// Run `write` over a file at the version `expected`, no other writer of
	/// this adapter in its folder meanwhile.
	async fn change<T>(
		&self,
		file: DriveFile,
		expected: Option<FileVersion>,
		lasts: Duration,
		write: impl AsyncFnOnce() -> Result<T>,
	) -> Result<T> {
		let hold = match file.parents.first() {
			Some(folder) => {
				self.lock.hold(folder, expected.is_some(), lasts).await?
			}
			// shared with this account and not the folder it is in
			None => None,
		};
		let written = async {
			if let Some(expected) = expected {
				let now = self.api.get(&file.id).await?;
				if now.head_revision_id.as_deref() != Some(expected.as_str()) {
					return Err(FileDriveError::VersionMoved {
						id: FileId::parse(&file.id)?,
					}
					.into());
				}
			}
			write().await
		}
		.await;
		self.lock.give_up(hold).await;
		written
	}

	/// What is said of a file that has no bytes, asked for them.
	async fn no_bytes(&self, id: &FileId) -> BevyError {
		match self.api.get(id.as_str()).await.map(|file| file.kind()) {
			Ok(Ok(kind)) => Self::refuse_kind(id, &kind),
			Ok(Err(err)) | Err(err) => err,
		}
	}

	fn refuse_kind(id: &FileId, kind: &FileKind) -> BevyError {
		match kind {
			FileKind::Folder => bevyhow!("`{id}` is a folder: list it"),
			FileKind::Unknown(kind) => bevyhow!(
				"`{id}` is a {kind} of Google's, which has no bytes and is not \
				 exported"
			),
			_ => FileDriveError::NoBytes { id: id.clone() }.into(),
		}
	}
}

impl ProductProvider for GoogleDriveFiles {
	fn id(&self) -> &'static str { "google_drive" }
	fn describe(&self) -> String {
		"google drive, whose writes are kept apart from one another and not \
		 from a person's or another app's"
			.into()
	}
}

impl FileDriveProvider for GoogleDriveFiles {
	fn lacks(&self, ability: FileAbility) -> Option<&'static str> {
		match ability {
			FileAbility::UniqueNames => {
				Some("a folder may hold two files of one name")
			}
			FileAbility::Export | FileAbility::Keyed => None,
		}
	}

	fn guard(&self) -> WriteGuard { WriteGuard::Checked }

	fn get(&self, id: FileId) -> Reply<Option<FileEntry>> {
		let api = self.api.clone();
		Box::pin(async move {
			api.find(id.as_str())
				.await?
				.map(DriveFile::entry)
				.transpose()
		})
	}

	fn list(
		&self,
		folder: FileFolder,
		page: Option<PageCursor>,
	) -> Reply<Paged<FileEntry>> {
		let this = self.clone();
		Box::pin(async move {
			let folder = DriveApi::quote(Self::id(&folder));
			this.page(format!("{folder} in parents"), page).await
		})
	}

	fn find(&self, folder: FileFolder, name: SmolStr) -> Reply<Vec<FileEntry>> {
		let api = self.api.clone();
		Box::pin(async move {
			api.named(Self::id(&folder), &name)
				.await?
				.into_iter()
				.filter(|file| !file.is_lock())
				.map(DriveFile::entry)
				.collect()
		})
	}

	/// By name, description and the text of its contents.
	fn search(
		&self,
		text: SmolStr,
		page: Option<PageCursor>,
	) -> Reply<Paged<FileEntry>> {
		let this = self.clone();
		Box::pin(async move {
			let text = DriveApi::quote(&text);
			this.page(format!("fullText contains {text}"), page).await
		})
	}

	fn read(&self, id: FileId) -> Reply<MediaBytes> {
		let this = self.clone();
		Box::pin(async move {
			let read = this
				.api
				.bytes(
					"read file",
					DriveApi::path(["files", id.as_str()])
						.with_param("alt", "media")
						.with_param("supportsAllDrives", "true"),
				)
				.await;
			match read {
				Err(err)
					if DriveApi::is_refused(&err, "fileNotDownloadable") =>
				{
					Err(this.no_bytes(&id).await)
				}
				read => read,
			}
		})
	}

	fn create(
		&self,
		folder: FileFolder,
		name: SmolStr,
		body: MediaBytes,
		_token: CallToken,
	) -> Reply<FileEntry> {
		let this = self.clone();
		Box::pin(async move {
			let media_type = body.media_type().to_string();
			this.add(folder, name, &media_type, Some(body)).await
		})
	}

	fn create_folder(
		&self,
		folder: FileFolder,
		name: SmolStr,
		_token: CallToken,
	) -> Reply<FileEntry> {
		let this = self.clone();
		Box::pin(async move {
			this.add(folder, name, DriveFile::FOLDER, None).await
		})
	}

	fn replace(
		&self,
		id: FileId,
		body: MediaBytes,
		expected: Option<FileVersion>,
	) -> Reply<FileEntry> {
		let this = self.clone();
		Box::pin(async move {
			let file = this.api.get(id.as_str()).await?;
			// Drive would turn the bytes into a document
			match file.kind()? {
				FileKind::File { .. } => {}
				kind => return Err(Self::refuse_kind(&id, &kind)),
			}
			let lasts = DriveLock::lasts(body.bytes().len());
			this.change(file, expected, lasts, async || {
				this.api.replace(id.as_str(), &body).await?.entry()
			})
			.await
		})
	}

	fn relocate(
		&self,
		id: FileId,
		folder: FileFolder,
		name: SmolStr,
	) -> Reply<FileEntry> {
		let this = self.clone();
		Box::pin(async move {
			// 1. where it is and where to, the root by its own id so the two
			// compare
			let into = match &folder {
				FileFolder::Root => this.api.get(Self::ROOT).await?.id,
				FileFolder::Id(folder) => folder.as_str().into(),
			};
			let file = this.api.get(id.as_str()).await?;
			let from = file.parents.first().map(SmolStr::as_str);
			let moved = (from != Some(&into)).then_some((from, into.as_str()));
			// 2. as nobody else writes there
			let hold =
				this.lock.hold(&into, false, DriveLock::lasts(0)).await?;
			let about = json!({ "name": name });
			let file = match this
				.api
				.patch("move file", id.as_str(), &about, moved)
				.await
			{
				// a parent added twice is refused, as a move sent again after
				// its reply was lost does
				Err(err)
					if moved.is_some()
						&& DriveApi::is(&err, ApiFailureKind::Invalid) =>
				{
					match this.api.get(id.as_str()).await {
						Ok(now)
							if now.parents.first() == Some(&into)
								&& now.name == name =>
						{
							Ok(now)
						}
						_ => Err(err),
					}
				}
				file => file,
			};
			this.lock.give_up(hold).await;
			file?.entry()
		})
	}

	fn trash(&self, id: FileId, expected: Option<FileVersion>) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let (file, _) = this.api.look(id.as_str()).await?;
			if file.trashed {
				return OK;
			}
			this.change(file, expected, DriveLock::lasts(0), async || {
				let about = json!({ "trashed": true });
				this.api
					.patch("trash file", id.as_str(), &about, None)
					.await
					.map(drop)
			})
			.await
		})
	}

	fn export(&self, id: FileId, format: MediaType) -> Reply<MediaBytes> {
		let api = self.api.clone();
		Box::pin(async move {
			api.bytes(
				"export file",
				DriveApi::path(["files", id.as_str(), "export"])
					.with_param("mimeType", format.as_str()),
			)
			.await
			// ie `text/csv; charset=utf-8`, which is the format asked for
			.map(|body| MediaBytes::new(format, body.bytes().clone()))
		})
	}

	fn lock(&self, folder: FileFolder) -> Reply<FolderLock> {
		let this = self.clone();
		Box::pin(async move { this.lock.lock(Self::id(&folder)).await })
	}
}
