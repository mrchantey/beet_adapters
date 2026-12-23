//! [`DropboxFiles`], a Dropbox on the contract.
use crate::client::*;
use crate::content_hash::*;
use crate::prelude::*;
use crate::types::*;
use crate::upload::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

#[derive(Clone)]
pub(crate) struct DropboxFiles {
	pub client: DropboxClient,
}

/// A write that is refused where it was made already.
enum DropboxWrite {
	Upload(DropboxUpload),
	/// A folder at a path where there was nothing.
	Folder(String),
}

impl DropboxFiles {
	/// How many of a listing are asked for at once.
	const PAGE: u32 = 500;
	/// How often a write whose answer was lost is asked for in all.
	const TRIES: usize = 3;
	/// How far this clock may be behind Dropbox's.
	const SKEW: Duration = Duration::from_secs(5 * 60);

	/// Whether an item may have this name, which would else be read as a path.
	/// What else is not allowed is Dropbox's to say.
	fn is_name(name: &str) -> bool {
		!matches!(name, "" | "." | "..") && !name.contains(['/', '\\'])
	}

	fn check_name(name: &str) -> Result {
		match Self::is_name(name) {
			true => OK,
			false => Err(DropboxClient::failure(
				"name file",
				ApiFailureKind::Invalid,
				format!("Dropbox takes no name `{name}`"),
			)),
		}
	}

	/// What a folder is addressed by, the root being empty.
	fn folder(folder: &FileFolder) -> &str {
		match folder {
			FileFolder::Root => "",
			FileFolder::Id(id) => id.as_str(),
		}
	}

	/// What `folder` holds by `name`, from its id, so one moved meanwhile is
	/// still the one meant
	/// ([Path formats](https://docs.dropboxapi.com/dropbox-api/docs/technical-reference/request-response-formats#path-formats)).
	fn child(folder: &FileFolder, name: &str) -> String {
		format!("{}/{name}", Self::folder(folder))
	}

	/// The folder at a path, by its id. `None` where this account cannot see it.
	async fn folder_at(&self, path: &str) -> Result<Option<FileFolder>> {
		if path.is_empty() {
			return FileFolder::Root.xsome().xok();
		}
		self.client
			.find(path)
			.await?
			.as_ref()
			.and_then(WireItem::id)
			.map(|id| FileId::parse(id).map(FileFolder::Id))
			.transpose()
	}

	/// Items with the folder of each, which Dropbox tells by its path alone:
	/// one lookup for each folder they are in.
	async fn entries(&self, items: Vec<WireItem>) -> Result<Vec<FileEntry>> {
		let mut paths = items
			.iter()
			.filter_map(WireItem::folder_path)
			.collect::<Vec<_>>();
		paths.sort_unstable();
		paths.dedup();
		let lookups = paths.iter().map(|path| async move {
			(*path, self.folder_at(path).await?).xok::<BevyError>()
		});
		let folders =
			async_ext::try_join_all_bounded(DropboxClient::AT_ONCE, lookups)
				.await?
				.into_iter()
				.collect::<HashMap<_, _>>();
		items
			.iter()
			.filter_map(|item| {
				let folder = item
					.folder_path()
					.and_then(|path| folders.get(path).cloned())
					.flatten();
				item.entry(folder).transpose()
			})
			.collect()
	}

	async fn entry(&self, item: WireItem) -> Result<Option<FileEntry>> {
		self.entries(vec![item]).await?.into_iter().next().xok()
	}

	async fn write(&self, write: &DropboxWrite) -> Result<WireItem> {
		match write {
			DropboxWrite::Upload(upload) => {
				upload.send(&self.client).await.map(WireItem::File)
			}
			DropboxWrite::Folder(path) => self
				.client
				.ask(
					"create folder",
					"files/create_folder_v2",
					&json!({ "path": path, "autorename": false }),
					Resend::Once {
						look: DropboxUpload::LOOK,
					},
				)
				.await?
				.json::<WireMade<WireFolder>>()
				.map(|made| WireItem::Folder(made.metadata)),
		}
	}

	/// What `write` made, asked for at `asked`, where it did.
	async fn made(
		&self,
		write: &DropboxWrite,
		asked: Timestamp,
	) -> Result<Option<WireItem>> {
		let path = match write {
			DropboxWrite::Upload(upload) => &upload.path,
			DropboxWrite::Folder(path) => path,
		};
		let Some(item) = self.client.find(path).await? else {
			return None.xok();
		};
		let is_its = match (write, &item) {
			// there was none before
			(DropboxWrite::Folder(_), WireItem::Folder(_)) => true,
			(DropboxWrite::Upload(upload), WireItem::File(file)) => {
				let is_new = upload.over != UploadOver::Nothing
					|| file
						.modified()
						.is_some_and(|modified| modified >= asked - Self::SKEW);
				let hash = ContentHash::new(upload.body.bytes())?;
				is_new && file.content_hash.as_deref() == Some(hash.as_str())
			}
			_ => false,
		};
		is_its.then_some(item).xok()
	}

	/// Make `write`, looking for it and asking again where its answer is lost.
	async fn settled(&self, write: &DropboxWrite) -> Result<WireItem> {
		let asked = Timestamp::now();
		let mut lost = None::<BevyError>;
		for _ in 0..Self::TRIES {
			let err = match self.write(write).await {
				Ok(item) => return item.xok(),
				Err(err) => err,
			};
			let is_lost =
				DropboxClient::is(&err, ApiFailureKind::OutcomeUnknown);
			let is_taken = DropboxClient::is(&err, ApiFailureKind::Conflict);
			// a refusal after a lost answer may be of our own
			if (is_lost || (is_taken && lost.is_some()))
				&& let Ok(Some(item)) = self.made(write, asked).await
			{
				return item.xok();
			}
			if !is_lost {
				return Err(lost.unwrap_or(err));
			}
			lost = Some(err);
			DropboxClient::sleep(Duration::from_millis(500)).await;
		}
		Err(lost.unwrap_or_else(|| bevyhow!("a write was never asked for")))
	}

	/// What was written in `folder`.
	fn written(item: WireItem, folder: FileFolder) -> Result<FileEntry> {
		item.entry(Some(folder))?
			.ok_or_else(|| bevyhow!("Dropbox wrote what is neither kind"))
	}

	/// A refusal of a name taken as what it is.
	fn or_taken<T>(answer: Result<T>, name: &SmolStr) -> Result<T> {
		answer.map_err(|err| {
			match DropboxClient::is(&err, ApiFailureKind::Conflict) {
				true => FileDriveError::NameTaken { name: name.clone() }.into(),
				false => err,
			}
		})
	}

	fn moved(id: &FileId) -> BevyError {
		FileDriveError::VersionMoved { id: id.clone() }.into()
	}

	/// The file of this id, at this version where one is given.
	async fn expect_file(
		&self,
		id: &FileId,
		expected: Option<&FileVersion>,
	) -> Result<WireItem> {
		let item = self.client.get(id.as_str()).await?;
		match &item {
			WireItem::File(file) if !file.is_downloadable => {
				Err(FileDriveError::NoBytes { id: id.clone() }.into())
			}
			WireItem::File(file)
				if expected.is_some_and(|version| {
					version.as_str() != file.rev.as_str()
				}) =>
			{
				Err(Self::moved(id))
			}
			WireItem::File(_) => item.xok(),
			_ => bevybail!("`{id}` is a folder: it has no bytes of its own"),
		}
	}

	/// Move an item, asking again where the answer is lost. Where it is says
	/// whether it was moved.
	async fn place(
		&self,
		id: &FileId,
		folder: &FileFolder,
		name: &SmolStr,
	) -> Result<FileEntry> {
		let mut lost = None::<BevyError>;
		for _ in 0..Self::TRIES {
			let item = self.client.get(id.as_str()).await?;
			if let Some(entry) = self.entry(item).await?
				&& entry.name == *name
				&& entry.parent.as_ref() == Some(folder)
			{
				return entry.xok();
			}
			let moved = self
				.client
				.ask(
					"move file",
					"files/move_v2",
					&json!({
						"from_path": id.as_str(),
						"to_path": Self::child(folder, name),
						"autorename": false,
					}),
					Resend::Once {
						look: "look where it was and where it was to be",
					},
				)
				.await
				.and_then(|moved| moved.json::<WireMade<WireItem>>());
			match moved {
				Ok(moved) => {
					return Self::written(moved.metadata, folder.clone());
				}
				Err(err)
					if DropboxClient::is(
						&err,
						ApiFailureKind::OutcomeUnknown,
					) =>
				{
					lost = Some(err);
					DropboxClient::sleep(Duration::from_millis(500)).await;
				}
				Err(err) => return Self::or_taken(Err(err), name),
			}
		}
		Err(lost.unwrap_or_else(|| bevyhow!("a move was never asked for")))
	}

	/// ([download](https://docs.dropboxapi.com/dropbox-api/api-reference/user-endpoints/files/download)).
	async fn download(&self, id: &FileId) -> Result<MediaBytes> {
		let answer = self
			.client
			.content(
				"read file",
				"files/download",
				&json!({ "path": id.as_str() }),
				None,
				Resend::Safe,
			)
			.await
			.map_err(|err| match DropboxClient::code(&err) {
				code if code.starts_with("unsupported_file") => {
					FileDriveError::NoBytes { id: id.clone() }.into()
				}
				code if code.starts_with("path/not_file") => {
					bevyhow!("`{id}` is a folder: list it")
				}
				_ => err,
			})?;
		// what it is of is in a header, its bytes being the body
		let media_type = answer
			.headers
			.first_raw("Dropbox-API-Result")
			.and_then(|file| serde_json::from_str::<WireFile>(file).ok())
			.map(|file| file.media_type())
			.unwrap_or(MediaType::Bytes);
		MediaBytes::new(media_type, answer.body).xok()
	}
}

impl ProductProvider for DropboxFiles {
	fn id(&self) -> &'static str { Dropbox::ID }
	fn describe(&self) -> String { self.client.describe() }
}

impl FileDriveProvider for DropboxFiles {
	fn lacks(&self, ability: FileAbility) -> Option<&'static str> {
		match ability {
			FileAbility::UniqueNames
			| FileAbility::Export
			| FileAbility::Keyed => None,
		}
	}

	fn guard(&self) -> WriteGuard { WriteGuard::Atomic }

	fn get(&self, id: FileId) -> Reply<Option<FileEntry>> {
		let this = self.clone();
		Box::pin(async move {
			match this.client.find(id.as_str()).await? {
				Some(item) => this.entry(item).await,
				None => None.xok(),
			}
		})
	}

	fn list(
		&self,
		folder: FileFolder,
		page: Option<PageCursor>,
	) -> Reply<Paged<FileEntry>> {
		let client = self.client.clone();
		Box::pin(async move {
			let (route, arg) = match &page {
				Some(page) => (
					"files/list_folder/continue",
					json!({ "cursor": page.as_str() }),
				),
				None => (
					"files/list_folder",
					json!({
						"path": Self::folder(&folder),
						"limit": Self::PAGE,
					}),
				),
			};
			let found = client
				.read::<WireList<WireItem>>("list folder", route, arg)
				.await?;
			Paged {
				// one that went since the first page is told of as deleted
				items: found
					.entries
					.iter()
					.filter_map(|item| {
						item.entry(Some(folder.clone())).transpose()
					})
					.collect::<Result<_>>()?,
				next: found.has_more.then(|| PageCursor::new(found.cursor)),
			}
			.xok()
		})
	}

	/// In either case, as Dropbox tells names apart.
	fn find(&self, folder: FileFolder, name: SmolStr) -> Reply<Vec<FileEntry>> {
		let client = self.client.clone();
		Box::pin(async move {
			if !Self::is_name(&name) {
				return Vec::new().xok();
			}
			client
				.find(&Self::child(&folder, &name))
				.await?
				.and_then(|item| item.entry(Some(folder)).transpose())
				.into_iter()
				.collect()
		})
	}

	/// By name and what is in it, of which Dropbox gives 10,000 at most.
	fn search(
		&self,
		text: SmolStr,
		page: Option<PageCursor>,
	) -> Reply<Paged<FileEntry>> {
		let this = self.clone();
		Box::pin(async move {
			let (route, arg) = match page {
				Some(page) => (
					"files/search/continue_v2",
					json!({ "cursor": page.as_str() }),
				),
				None => (
					"files/search_v2",
					json!({
						"query": text,
						"options": { "file_status": "active" },
					}),
				),
			};
			let found = this
				.client
				.read::<WireFound>("search files", route, arg)
				.await?;
			let items = found
				.matches
				.into_iter()
				.filter_map(|found| match found.metadata {
					WireMatched::Metadata { metadata } => Some(metadata),
					WireMatched::Other => None,
				})
				.collect();
			Paged {
				items: this.entries(items).await?,
				next: found
					.cursor
					.filter(|_| found.has_more)
					.map(PageCursor::new),
			}
			.xok()
		})
	}

	fn read(&self, id: FileId) -> Reply<MediaBytes> {
		let this = self.clone();
		Box::pin(async move { this.download(&id).await })
	}

	/// Dropbox takes no key. A name can be taken once, so one refused after a
	/// lost answer and holding these bytes is the one asked for.
	fn create(
		&self,
		folder: FileFolder,
		name: SmolStr,
		body: MediaBytes,
		_token: CallToken,
	) -> Reply<FileEntry> {
		let this = self.clone();
		Box::pin(async move {
			Self::check_name(&name)?;
			let write = DropboxWrite::Upload(DropboxUpload {
				path: Self::child(&folder, &name),
				body,
				over: UploadOver::Nothing,
			});
			let item = Self::or_taken(this.settled(&write).await, &name)?;
			Self::written(item, folder)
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
			Self::check_name(&name)?;
			// 1. a folder says nothing of when it was made, so one there after
			// a lost answer is told from one there before by looking first
			let child = Self::child(&folder, &name);
			if this.client.find(&child).await?.is_some() {
				return Err(FileDriveError::NameTaken { name }.into());
			}
			// 2. made at a path alone, and in no folder by its id
			let path = match &folder {
				FileFolder::Root => String::new(),
				FileFolder::Id(id) => {
					match this.client.get(id.as_str()).await? {
						WireItem::Folder(WireFolder {
							path_lower: Some(path),
							..
						}) => path.into(),
						_ => bevybail!("`{id}` is no folder of this Dropbox"),
					}
				}
			};
			let write = DropboxWrite::Folder(format!("{path}/{name}"));
			let item = Self::or_taken(this.settled(&write).await, &name)?;
			Self::written(item, folder)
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
			let item = this.expect_file(&id, expected.as_ref()).await?;
			let is_same = matches!(&item, WireItem::File(file)
				if file.content_hash.as_deref()
					== Some(ContentHash::new(body.bytes())?.as_str()));
			// where it is stays, so nothing is left to ask once it is written
			let before =
				this.entry(item).await?.ok_or_else(|| Self::moved(&id))?;
			// the same bytes over themselves are refused as if it had moved
			if is_same {
				return before.xok();
			}
			let write = DropboxWrite::Upload(DropboxUpload {
				path: id.to_string(),
				body,
				over: expected.map_or(UploadOver::File, UploadOver::Version),
			});
			let item = this.settled(&write).await.map_err(|err| {
				match DropboxClient::is(&err, ApiFailureKind::Conflict) {
					true => Self::moved(&id),
					false => err,
				}
			})?;
			item.entry(before.parent)?.ok_or_else(|| Self::moved(&id))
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
			Self::check_name(&name)?;
			let item = this.client.get(id.as_str()).await?;
			let Some(entry) = this.entry(item).await? else {
				bevybail!("`{id}` is neither a file nor a folder");
			};
			// "we do not currently support case-only renaming", so by way of
			// another name, and back where that is as far as it gets
			let is_case_only = entry.parent.as_ref() == Some(&folder)
				&& entry.name != name
				&& entry.name.to_lowercase() == name.to_lowercase();
			if !is_case_only {
				return this.place(&id, &folder, &name).await;
			}
			let between = format!("{}-{name}", Tid::now()).into();
			this.place(&id, &folder, &between).await?;
			match this.place(&id, &folder, &name).await {
				Ok(entry) => entry.xok(),
				Err(err) => {
					this.place(&id, &folder, &entry.name).await?;
					Err(err)
				}
			}
		})
	}

	fn trash(&self, id: FileId, expected: Option<FileVersion>) -> Reply {
		let client = self.client.clone();
		let this = self.clone();
		Box::pin(async move {
			// 1. so an id that is none is not said to be in the trash
			let mut arg = json!({ "path": id.as_str() });
			match &expected {
				Some(version) => {
					this.expect_file(&id, Some(version)).await?;
					arg["parent_rev"] = Json::from(version.as_str());
				}
				None => {
					client.get(id.as_str()).await?;
				}
			}
			// 2. gone already is what was asked for
			let route = "files/delete_v2";
			match client.ask("trash file", route, &arg, Resend::Safe).await {
				Ok(_) => OK,
				Err(err)
					if DropboxClient::is(&err, ApiFailureKind::NotFound) =>
				{
					OK
				}
				Err(err)
					if expected.is_some()
						&& DropboxClient::is(
							&err,
							ApiFailureKind::Conflict,
						) =>
				{
					Err(Self::moved(&id))
				}
				Err(err) => Err(err),
			}
		})
	}

	/// ([export](https://docs.dropboxapi.com/dropbox-api/api-reference/user-endpoints/files/export)).
	fn export(&self, id: FileId, format: MediaType) -> Reply<MediaBytes> {
		let client = self.client.clone();
		Box::pin(async move {
			// 1. Dropbox's word for the format
			let item = client.get(id.as_str()).await?;
			let WireItem::File(file) = item else {
				bevybail!("`{id}` is a folder: list it");
			};
			if file.is_downloadable {
				bevybail!("`{id}` has bytes of its own: read it");
			}
			let exports = file.exports();
			let Some((_, word)) =
				exports.iter().find(|(export, _)| *export == format)
			else {
				bevybail!(
					"`{id}` is not exported as `{format}`: it is as {:?}",
					exports
						.iter()
						.map(|(export, _)| export)
						.collect::<Vec<_>>()
				);
			};
			// 2. the document as that
			let arg = json!({ "path": id.as_str(), "export_format": word });
			let route = "files/export";
			let answer = client
				.content("export file", route, &arg, None, Resend::Safe)
				.await?;
			MediaBytes::new(format, answer.body).xok()
		})
	}
}
