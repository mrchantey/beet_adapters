//! [`OneDriveFiles`], a drive on the contract.
use super::link::*;
use super::types::*;
use super::upload::*;
use crate::graph::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

#[derive(Clone)]
pub(super) struct OneDriveFiles {
	pub link: DriveLink,
	pub uploads: DriveUploads,
}

/// A write that is refused where it was made already.
enum DriveWrite {
	File {
		folder: FileFolder,
		name: SmolStr,
		body: MediaBytes,
	},
	Folder {
		folder: FileFolder,
		name: SmolStr,
	},
	Bytes {
		id: FileId,
		body: MediaBytes,
		over: DriveOver,
	},
}

impl OneDriveFiles {
	/// How often a write whose answer was lost is asked for in all.
	const TRIES: usize = 3;
	/// How far this clock may be behind Microsoft's.
	const SKEW: Duration = Duration::from_secs(5 * 60);
	/// Never in a name, in either kind of drive
	/// ([Reserved characters](https://learn.microsoft.com/en-us/graph/onedrive-addressing-driveitems#onedrive-reserved-characters)).
	const RESERVED: [char; 8] = ['/', '\\', '*', '<', '>', '?', ':', '|'];

	/// Whether an item may have this name, which would else be read as a path.
	fn is_name(name: &str) -> bool {
		!matches!(name, "" | "." | "..") && !name.contains(Self::RESERVED)
	}

	fn check_name(&self, name: &str) -> Result {
		match Self::is_name(name) {
			true => OK,
			false => Err(self.link.api.failure(
				"name file",
				ApiFailureKind::Invalid,
				format!(
					"OneDrive takes no name `{name}`: it may hold none of {}",
					Self::RESERVED.iter().collect::<String>()
				),
			)),
		}
	}

	/// What an item is, read again where it was told in part. `None` where it
	/// is gone since.
	async fn entry(&self, item: DriveItem) -> Result<Option<FileEntry>> {
		match item.is_partial() {
			true => {
				let path = self.link.item(&FileId::parse(&item.id)?).await?;
				self.link.find(path).await?
			}
			false => Some(item),
		}
		.map(DriveItem::entry)
		.transpose()
	}

	async fn page(
		&self,
		action: &'static str,
		path: Url,
		page: Option<PageCursor>,
	) -> Result<Paged<FileEntry>> {
		let request = match page {
			Some(page) => GraphApi::follow(page.as_str())?,
			None => Request::get(path)
				.with_param("$top", DriveLink::PAGE)
				.with_param("$select", DriveItem::FIELDS),
		};
		let found = self
			.link
			.api
			.read::<GraphPage<DriveItem>>(action, request)
			.await?;
		let entries = found.value.into_iter().map(|item| self.entry(item));
		Paged {
			items: async_ext::try_join_all_bounded(GraphApi::AT_ONCE, entries)
				.await?
				.into_iter()
				.flatten()
				.collect(),
			next: found.next.map(PageCursor::new),
		}
		.xok()
	}

	async fn write(&self, write: &DriveWrite) -> Result<DriveItem> {
		match write {
			DriveWrite::File { folder, name, body } => {
				let path = format!("{name}:");
				let path = self.link.child(folder, &path).await?;
				self.uploads.put(path, body, &DriveOver::Nothing).await
			}
			DriveWrite::Folder { folder, name } => {
				let path = self.link.folder(folder).await?.push("children");
				// in the body, as the method's own example has it
				// (https://learn.microsoft.com/en-us/graph/api/driveitem-post-children)
				let mut about = json!({ "name": name, "folder": {} });
				about[DriveUploads::CONFLICT] = "fail".into();
				let request = Request::post(path).with_json_body(&about)?;
				let api = &self.link.api;
				api.act("create folder", request, DriveUploads::LOOK).await
			}
			DriveWrite::Bytes { id, body, over } => {
				let path = self.link.item(id).await?;
				self.uploads.put(path, body, over).await
			}
		}
	}

	/// What `write` made, asked for at `asked`, where it did.
	async fn made(
		&self,
		write: &DriveWrite,
		asked: Timestamp,
	) -> Result<Option<DriveItem>> {
		// 1. what there is in its place
		let path = match write {
			DriveWrite::File { folder, name, .. }
			| DriveWrite::Folder { folder, name } => {
				self.link.child(folder, name).await?
			}
			DriveWrite::Bytes { id, .. } => self.link.item(id).await?,
		};
		let Some(item) = self.link.find(path).await? else {
			return None.xok();
		};
		// 2. new since, and holding the same
		let is_new = item
			.created()
			.is_some_and(|created| created >= asked - Self::SKEW);
		let is_its = match write {
			DriveWrite::Folder { .. } => is_new && item.folder.is_some(),
			DriveWrite::File { body, .. } => {
				is_new && self.holds(&item, body).await?
			}
			DriveWrite::Bytes { body, .. } => self.holds(&item, body).await?,
		};
		is_its.then_some(item).xok()
	}

	async fn holds(&self, item: &DriveItem, body: &MediaBytes) -> Result<bool> {
		let is_alike = item.file.is_some()
			&& item.size.is_none_or(|size| size == body.len() as u64);
		match is_alike {
			true => {
				(self.link.bytes(item).await?.bytes() == body.bytes()).xok()
			}
			false => false.xok(),
		}
	}

	/// Make `write`, asking again where its answer is lost. A refusal after that
	/// may be of our own, which is looked for.
	async fn settled(&self, write: DriveWrite) -> Result<FileEntry> {
		let asked = Timestamp::now();
		let mut lost = None::<BevyError>;
		let mut tries = 0;
		loop {
			tries += 1;
			let item = match (self.write(&write).await, lost.take()) {
				(Ok(item), _) => item,
				(Err(err), _)
					if DriveLink::is(&err, ApiFailureKind::OutcomeUnknown) =>
				{
					if tries == Self::TRIES {
						return Err(err);
					}
					lost = Some(err);
					Self::pause().await;
					continue;
				}
				(Err(err), None) => return Err(err),
				(Err(err), Some(lost)) => {
					let is_made = DriveLink::is(&err, ApiFailureKind::Conflict);
					match (is_made, self.made(&write, asked).await) {
						(true, Ok(Some(item))) => item,
						_ => return Err(lost),
					}
				}
			};
			let name = item.name.clone();
			return match self.entry(item).await {
				Ok(Some(entry)) => entry.xok(),
				_ => Err(self.link.api.failure(
					"read file",
					ApiFailureKind::OutcomeUnknown,
					format!(
						"`{name}` was written and does not read: {}",
						DriveUploads::LOOK
					),
				)),
			};
		}
	}

	async fn pause() {
		let wait = time_ext::sleep_millis(500);
		// a js timer is polled only on the thread that made it
		#[cfg(target_arch = "wasm32")]
		let wait = beet::exports::SendWrapper::new(wait);
		wait.await;
	}

	/// A refusal of a name taken as what it is
	/// ([Errors](https://learn.microsoft.com/en-us/onedrive/developer/rest-api/concepts/errors)).
	fn or_taken<T>(answer: Result<T>, name: &SmolStr) -> Result<T> {
		answer.map_err(|err| {
			let refusal = DriveLink::refusal(&err);
			match refusal.is_some_and(|err| err.code == "nameAlreadyExists") {
				true => FileDriveError::NameTaken { name: name.clone() }.into(),
				false => err,
			}
		})
	}

	/// A refusal of the version of the file `id`, `None` where none was named, as
	/// what it is.
	fn or_moved<T>(answer: Result<T>, id: Option<&FileId>) -> Result<T> {
		answer.map_err(|err| {
			let refusal = DriveLink::refusal(&err);
			match (id, refusal.is_some_and(|err| err.status == 412)) {
				(Some(id), true) => {
					FileDriveError::VersionMoved { id: id.clone() }.into()
				}
				_ => err,
			}
		})
	}

	/// The file of this id, at this version where one is given.
	async fn expect_file(
		&self,
		id: &FileId,
		expected: Option<FileVersion>,
	) -> Result<DriveOver> {
		let item = self.link.get(id).await?;
		Self::check_file(id, &item)?;
		let Some(version) = expected else {
			return DriveOver::File.xok();
		};
		match item.version()?.as_ref() == Some(&version) {
			true => DriveOver::Version(id.clone(), version).xok(),
			false => {
				Err(FileDriveError::VersionMoved { id: id.clone() }.into())
			}
		}
	}

	fn check_file(id: &FileId, item: &DriveItem) -> Result {
		match item.kind()? {
			FileKind::File { .. } => OK,
			FileKind::Folder => bevybail!("`{id}` is a folder: list it"),
			FileKind::Unknown(kind) if kind == "shortcut" => bevybail!(
				"`{id}` is a shortcut to what is in another drive, which is \
				 not reached from this one"
			),
			kind => bevybail!("`{id}` has no bytes of its own: it is {kind:?}"),
		}
	}
}

impl ProductProvider for OneDriveFiles {
	fn id(&self) -> &'static str { "onedrive" }
	fn describe(&self) -> String { self.link.describe() }
}

impl FileDriveProvider for OneDriveFiles {
	fn lacks(&self, ability: FileAbility) -> Option<&'static str> {
		match ability {
			FileAbility::Export => Some(
				"every document in it is a file with bytes of its own, and a \
				 notebook has no form Graph gives as one",
			),
			FileAbility::UniqueNames | FileAbility::Keyed => None,
		}
	}

	fn guard(&self) -> WriteGuard { WriteGuard::Atomic }

	fn get(&self, id: FileId) -> Reply<Option<FileEntry>> {
		let link = self.link.clone();
		Box::pin(async move {
			link.find(link.item(&id).await?)
				.await?
				.map(DriveItem::entry)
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
			let path = this.link.folder(&folder).await?.push("children");
			this.page("list folder", path, page).await
		})
	}

	/// In either case, as OneDrive tells names apart.
	fn find(&self, folder: FileFolder, name: SmolStr) -> Reply<Vec<FileEntry>> {
		let link = self.link.clone();
		Box::pin(async move {
			if !Self::is_name(&name) {
				return Vec::new().xok();
			}
			link.find(link.child(&folder, &name).await?)
				.await?
				.map(DriveItem::entry)
				.into_iter()
				.collect()
		})
	}

	/// By name, metadata and the text of its contents.
	fn search(
		&self,
		text: SmolStr,
		page: Option<PageCursor>,
	) -> Reply<Paged<FileEntry>> {
		let this = self.clone();
		Box::pin(async move {
			let search = format!("search(q={})", GraphApi::quoted(&text));
			let path = this.link.folder(&FileFolder::Root).await?.push(search);
			this.page("search files", path, page).await
		})
	}

	fn read(&self, id: FileId) -> Reply<MediaBytes> {
		let link = self.link.clone();
		Box::pin(async move {
			let item = link.get(&id).await?;
			Self::check_file(&id, &item)?;
			link.bytes(&item).await
		})
	}

	/// Graph takes no key. A name can be taken once, so one refused after a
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
			this.check_name(&name)?;
			let write = DriveWrite::File {
				folder,
				name: name.clone(),
				body,
			};
			Self::or_taken(this.settled(write).await, &name)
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
			this.check_name(&name)?;
			let write = DriveWrite::Folder {
				folder,
				name: name.clone(),
			};
			Self::or_taken(this.settled(write).await, &name)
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
			let moved = expected.is_some().then(|| id.clone());
			let over = this.expect_file(&id, expected).await?;
			let write = DriveWrite::Bytes { id, body, over };
			let answer = this.settled(write).await;
			Self::or_moved(answer, moved.as_ref())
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
			this.check_name(&name)?;
			// 1. a parent is named by its own id, the root's too
			// (https://learn.microsoft.com/en-us/graph/api/driveitem-move)
			let into = match folder {
				FileFolder::Id(folder) => folder.as_str().into(),
				FileFolder::Root => {
					let path = this.link.folder(&FileFolder::Root).await?;
					let request =
						Request::get(path).with_param("$select", "id");
					let api = &this.link.api;
					api.read::<GraphId>("get root", request).await?.id
				}
			};
			// 2. which lands on the same however often it is asked
			let request =
				Request::new(HttpMethod::Patch, this.link.item(&id).await?)
					.with_param(DriveUploads::CONFLICT, "fail")
					.with_json_body(&json!({
						"name": name,
						"parentReference": { "id": into },
					}))?;
			let write = this
				.link
				.api
				.change::<DriveItem>("move file", request)
				.await;
			let item = Self::or_taken(write, &name)?;
			this.entry(item)
				.await?
				.ok_or_else(|| bevyhow!("`{id}` was moved and is gone since"))
		})
	}

	fn trash(&self, id: FileId, expected: Option<FileVersion>) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let moved = expected.is_some().then(|| id.clone());
			// 1. so an id that is none is not said to be in the trash
			let over = match expected.is_some() {
				true => this.expect_file(&id, expected).await?,
				false => this.link.get(&id).await.map(|_| DriveOver::File)?,
			};
			// 2. gone already is what was asked for
			let request = Request::delete(this.link.item(&id).await?);
			let trashed =
				this.link.api.ask("trash file", over.guarded(request)).await;
			Self::or_moved(GraphApi::found(trashed), moved.as_ref()).map(drop)
		})
	}
}
