//! [`MockDropbox`], a Dropbox as its documentation has it, and the suites run
//! over it.
//!
//! Each reply is by the route's page under
//! <https://docs.dropboxapi.com/dropbox-api/api-reference/user-endpoints/files/>
//! and its errors by <https://github.com/dropbox/dropbox-api-spec>. What no page
//! says is marked `assumed`.
use crate::content_hash::*;
use crate::prelude::*;
use crate::upload::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;

/// One Dropbox in memory.
#[derive(Clone)]
struct MockDropbox {
	state: Arc<Mutex<DropboxState>>,
	/// Whether the person is of a team with a space of its own.
	is_team: bool,
}

#[derive(Default)]
struct DropboxState {
	/// The namespace of the team's space.
	team_root: Option<String>,
	items: Vec<StoredItem>,
	/// Each path where something changed, in order: a cursor tells of paths.
	changes: Vec<String>,
	/// Each path a file was at, and its id.
	revisions: Vec<(String, String)>,
	/// What each cursor given goes on with.
	cursors: Vec<Listing>,
	searches: Vec<Vec<Json>>,
	sessions: Vec<Vec<u8>>,
	/// How many ids and versions were given.
	made: u64,
	/// What the next wait asks to be left alone for.
	backoff: Option<u64>,
	/// Whether the next finish of a session meets other writes.
	is_busy: bool,
}

#[derive(Clone)]
struct StoredItem {
	id: String,
	name: String,
	/// None at the root.
	parent: Option<String>,
	kind: StoredKind,
	version: u64,
	modified: Timestamp,
	is_deleted: bool,
}

#[derive(Clone)]
enum StoredKind {
	Folder,
	File(Vec<u8>),
	/// One of Dropbox's own, with no bytes.
	Paper,
}

/// Where a cursor is: in a listing, then after a change.
#[derive(Clone)]
struct Listing {
	folder: String,
	is_recursive: bool,
	waiting: Vec<Json>,
	since: usize,
}

/// What a path names: an item, or a name that is free in a folder.
#[derive(Clone)]
enum Place {
	Item(String),
	Free {
		parent: Option<String>,
		name: String,
	},
	Nowhere,
}

/// What a request is answered with.
enum Told {
	Json(Json),
	/// Bytes, and what they are of.
	File(Vec<u8>, Json),
}

/// A status, and the tags of an error from the outermost in.
struct MockError(u16, &'static str);

type Answered = Result<Told, MockError>;

const MALFORMED: MockError = MockError(400, "");

impl MockError {
	/// By `docs/error-handling`, "409 - Conflict".
	fn respond(self) -> Response {
		let Self(status, tags) = self;
		if status == 400 {
			return Response::from_status_body(
				StatusCode::BAD_REQUEST,
				"Error in call to API function: request body: could not decode",
				MediaType::Text,
			);
		}
		// each tag in the one before, by its own name
		let error = tags.split('/').rev().fold(Json::Null, |inner, tag| {
			match inner.is_null() {
				true => json!({ ".tag": tag }),
				false => json!({ ".tag": tag, tag: inner }),
			}
		});
		let summary = format!("{tags}/..");
		Response::with_json(
			&json!({ "error_summary": summary, "error": error }),
		)
		.unwrap()
		.with_status(StatusCode::new(status))
	}
}

impl MockDropbox {
	/// By the example of `users/get_current_account`.
	const ACCOUNT: &'static str = "dbid:AAH4f99T0taONIb-OurWxbNQ6ywGRopQngc";
	const GARDEN: &'static str = "id:a4ayc_80_OEAAAAAAAAAXa";
	const BEDS: &'static str = "id:a4ayc_80_OEAAAAAAAAAXb";
	const NOTES: &'static str = "id:a4ayc_80_OEAAAAAAAAAXc";
	const ONE: &'static str = "id:a4ayc_80_OEAAAAAAAAAXh";
	/// The most on a page, however many more are asked for.
	const PAGE: usize = 2;

	/// `Garden`, holding a folder, files and a document, beside a file that was
	/// deleted.
	fn new(is_team: bool) -> Self {
		let mut state = DropboxState {
			team_root: is_team.then(|| "7".into()),
			..default()
		};
		let id = |last: &str| format!("id:a4ayc_80_OEAAAAAAAAAX{last}");
		let garden = Some(Self::GARDEN.to_string());
		let beds = Some(Self::BEDS.to_string());
		let file = |text: &str| StoredKind::File(text.as_bytes().to_vec());
		for (last, parent, name, kind) in [
			("a", None, "Garden", StoredKind::Folder),
			("b", garden.clone(), "Beds", StoredKind::Folder),
			(
				"c",
				garden.clone(),
				"Notes.txt",
				file("Sow the harvest peas"),
			),
			("d", garden.clone(), "Plan #1.txt", file("harvest first")),
			("e", garden.clone(), "Diary.paper", StoredKind::Paper),
			("f", garden.clone(), "Blé 🌻.md", file("# Wheat")),
			("g", garden, "Old.txt", file("harvest of last year")),
			("h", beds.clone(), "One.txt", file("harvest one")),
			("i", beds.clone(), "Two.txt", file("harvest two")),
			("j", beds, "Three.txt", file("harvest three")),
		] {
			state.add_as(id(last), parent, name, kind);
		}
		state.items[6].is_deleted = true;
		Self {
			state: Arc::new(Mutex::new(state)),
			is_team,
		}
	}

	fn ids() -> FileMockIds {
		let id = |last: &str| {
			FileId::parse(&format!("id:a4ayc_80_OEAAAAAAAAAX{last}")).unwrap()
		};
		let ids =
			|lasts: [&str; 5]| lasts.iter().map(|last| id(last)).collect();
		FileMockIds {
			folder: id("a"),
			name: "Garden".into(),
			items: ids(["b", "c", "d", "e", "f"]),
			file: id("c"),
			bytes: Bytes::from_static(b"Sow the harvest peas"),
			trashed: id("g"),
			document: Some(id("e")),
			twins: None,
			text: "harvest".into(),
			found: ids(["c", "d", "h", "i", "j"]),
		}
	}

	fn state(&self) -> std::sync::MutexGuard<'_, DropboxState> {
		self.state.lock().unwrap()
	}
}

impl DropboxState {
	fn add_as(
		&mut self,
		id: String,
		parent: Option<String>,
		name: &str,
		kind: StoredKind,
	) -> String {
		self.made += 1;
		self.items.push(StoredItem {
			id: id.clone(),
			name: name.into(),
			parent,
			kind,
			version: self.made,
			modified: Timestamp::now(),
			is_deleted: false,
		});
		self.tell(&id);
		id
	}

	fn add(
		&mut self,
		parent: Option<String>,
		name: &str,
		kind: StoredKind,
	) -> String {
		let id = format!("id:new_{}_OEAAAAAAAAAXw", self.made);
		self.add_as(id, parent, name, kind)
	}

	/// Note that something is where `id` is now.
	fn tell(&mut self, id: &str) {
		let item = self.item(id).unwrap().clone();
		let path = self.path(&item).to_lowercase();
		if !matches!(item.kind, StoredKind::Folder) {
			self.revisions.push((path.clone(), item.id));
		}
		self.changes.push(path);
	}

	fn is_gone(&self, item: &StoredItem) -> bool {
		item.is_deleted
			|| item.parent.as_ref().is_some_and(|parent| {
				self.items
					.iter()
					.find(|item| &item.id == parent)
					.is_none_or(|parent| self.is_gone(parent))
			})
	}

	fn item(&self, id: &str) -> Option<&StoredItem> {
		self.items
			.iter()
			.find(|item| item.id == id && !self.is_gone(item))
	}

	/// The path to show, whose lower case is the one to compare.
	fn path(&self, item: &StoredItem) -> String {
		let parent = item
			.parent
			.as_ref()
			.and_then(|parent| {
				self.items.iter().find(|item| &item.id == parent)
			})
			.map(|parent| self.path(parent))
			.unwrap_or_default();
		format!("{parent}/{}", item.name)
	}

	/// By `docs/technical-reference/request-response-formats`, "Path formats"
	/// and "Path case insensitivity".
	fn place(&self, path: &str) -> Result<Place, MockError> {
		let (mut place, names) = match path.strip_prefix('/') {
			Some(names) => (None, Some(names)),
			None if path.starts_with("id:") => {
				let (id, names) = match path.split_once('/') {
					Some((id, names)) => (id, Some(names)),
					None => (path, None),
				};
				match self.item(id) {
					Some(item) => (Some(item.id.clone()), names),
					None => return Ok(Place::Nowhere),
				}
			}
			None => return Err(MALFORMED),
		};
		let Some(names) = names else {
			return Ok(Place::Item(place.unwrap()));
		};
		let mut names = names.split('/').peekable();
		while let Some(name) = names.next() {
			if name.is_empty() || name.ends_with(' ') {
				return Err(MockError(409, "path/malformed_path"));
			}
			let held = self.items.iter().find(|item| {
				item.parent == place
					&& !self.is_gone(item)
					&& item.name.to_lowercase() == name.to_lowercase()
			});
			match (held, names.peek()) {
				(Some(held), _) => place = Some(held.id.clone()),
				(None, None) => {
					return Ok(Place::Free {
						parent: place,
						name: name.into(),
					});
				}
				(None, Some(_)) => return Ok(Place::Nowhere),
			}
		}
		Ok(Place::Item(place.unwrap()))
	}

	fn find(&self, path: &str) -> Result<&StoredItem, MockError> {
		match self.place(path)? {
			Place::Item(id) => Ok(self.item(&id).unwrap()),
			_ => Err(MockError(409, "path/not_found")),
		}
	}

	fn rev(version: u64) -> String { format!("015a01044acb{version:09x}") }

	/// `FileMetadata` and `FolderMetadata`, by the example of
	/// `docs/file-access`.
	fn json(&self, item: &StoredItem) -> Json {
		let path = self.path(item);
		let mut json = json!({
			"name": item.name,
			"id": item.id,
			"path_lower": path.to_lowercase(),
			"path_display": path,
		});
		let bytes = match &item.kind {
			StoredKind::Folder => {
				json[".tag"] = "folder".into();
				return json;
			}
			StoredKind::File(bytes) => bytes.as_slice(),
			StoredKind::Paper => {
				json["is_downloadable"] = false.into();
				json["export_info"] = json!({
					"export_as": "markdown",
					"export_options": ["markdown", "html", "plain_text", "pages"],
				});
				b""
			}
		};
		let time = item.modified.format_iso8601_secs();
		json[".tag"] = "file".into();
		json["client_modified"] = time.clone().into();
		json["server_modified"] = time.into();
		json["rev"] = Self::rev(item.version).into();
		json["size"] = bytes.len().into();
		json["content_hash"] = ContentHash::new(bytes).unwrap().as_str().into();
		json
	}

	/// A file as a route answering no other kind tells of it, with no tag.
	fn file_json(&self, id: &str) -> Json {
		let mut json = self.json(self.item(id).unwrap());
		json.as_object_mut().unwrap().remove(".tag");
		json
	}

	/// `files/list_folder/continue`: what is left of the listing, then what is
	/// at each path that changed since, one that is empty being `deleted`.
	fn page(&mut self, mut listing: Listing) -> Told {
		if listing.waiting.is_empty() {
			let folder = format!("{}/", listing.folder);
			let changed = &self.changes[listing.since..];
			listing.waiting = changed
				.iter()
				.enumerate()
				.filter(|(index, path)| !changed[index + 1..].contains(path))
				.map(|(_, path)| path)
				.filter(|path| {
					path.strip_prefix(&folder).is_some_and(|rest| {
						listing.is_recursive || !rest.contains('/')
					})
				})
				.map(|path| match self.find(path) {
					Ok(item) => self.json(item),
					Err(_) => json!({
						".tag": "deleted",
						"name": path.rsplit('/').next(),
						"path_lower": path,
						"path_display": path,
					}),
				})
				.collect();
			listing.since = self.changes.len();
		}
		let count = listing.waiting.len().min(MockDropbox::PAGE);
		let entries = listing.waiting.drain(..count).collect::<Vec<_>>();
		let has_more = !listing.waiting.is_empty();
		Told::Json(json!({
			"entries": entries,
			"cursor": self.cursor(listing),
			"has_more": has_more,
		}))
	}

	fn cursor(&mut self, listing: Listing) -> String {
		self.cursors.push(listing);
		format!(
			"ZtkX9_EHj3x7PMkVuFIhwKYXEpwpLwyxp9vMK{}",
			self.cursors.len()
		)
	}

	fn listing(&self, arg: &Json) -> Result<Listing, MockError> {
		let cursor = arg["cursor"].as_str().ok_or(MALFORMED)?;
		cursor
			.strip_prefix("ZtkX9_EHj3x7PMkVuFIhwKYXEpwpLwyxp9vMK")
			.and_then(|index| index.parse::<usize>().ok())
			.and_then(|index| self.cursors.get(index - 1))
			.cloned()
			.ok_or(MockError(409, "reset"))
	}

	/// `files/list_folder` and `files/list_folder/get_latest_cursor`.
	fn list(&self, arg: &Json) -> Result<Listing, MockError> {
		let path = arg["path"].as_str().ok_or(MALFORMED)?;
		if arg["limit"].as_u64().is_some_and(|limit| limit > 2000) {
			return Err(MALFORMED);
		}
		let folder = match path {
			// "The empty string represents the root folder"
			"" => String::new(),
			path => {
				let item = self.find(path)?;
				if !matches!(item.kind, StoredKind::Folder) {
					return Err(MockError(409, "path/not_folder"));
				}
				self.path(item).to_lowercase()
			}
		};
		let is_recursive = arg["recursive"].as_bool().unwrap_or_default();
		let inside = format!("{folder}/");
		Ok(Listing {
			waiting: self
				.items
				.iter()
				.filter(|item| !self.is_gone(item))
				.filter(|item| {
					let path = self.path(item).to_lowercase();
					path.strip_prefix(&inside)
						.is_some_and(|rest| is_recursive || !rest.contains('/'))
				})
				.map(|item| self.json(item))
				.collect(),
			folder,
			is_recursive,
			since: self.changes.len(),
		})
	}

	fn found(&mut self, mut found: Vec<Json>) -> Told {
		let count = found.len().min(MockDropbox::PAGE);
		let matches = found
			.drain(..count)
			.map(
				|item| json!({ "metadata": { ".tag": "metadata", "metadata": item } }),
			)
			.collect::<Vec<_>>();
		let mut json =
			json!({ "matches": matches, "has_more": !found.is_empty() });
		if !found.is_empty() {
			self.searches.push(found);
			json["cursor"] = format!("search{}", self.searches.len()).into();
		}
		Told::Json(json)
	}

	/// The conflicts of `WriteMode`, and of `strict_conflict`, in `CommitInfo`.
	fn commit(&mut self, commit: &Json, bytes: Vec<u8>) -> Answered {
		let path = commit["path"].as_str().ok_or(MALFORMED)?;
		if commit["autorename"].as_bool().unwrap_or_default() {
			panic!("`{path}` would be written under another name");
		}
		let is_strict = commit["strict_conflict"].as_bool().unwrap_or_default();
		let id = match self.place(path)? {
			Place::Free { parent, name } => {
				self.add(parent, &name, StoredKind::File(bytes))
			}
			// assumed of an id that is none
			Place::Nowhere => return Err(MockError(409, "path/not_found")),
			Place::Item(id) => {
				let item = self.item(&id).unwrap().clone();
				let StoredKind::File(held) = &item.kind else {
					return Err(MockError(409, "path/conflict/folder"));
				};
				let is_same = *held == bytes;
				let mode = &commit["mode"];
				let tag = mode[".tag"].as_str().or(mode.as_str());
				let is_met = match tag {
					Some("overwrite") => true,
					Some("update") => {
						let rev = mode["update"].as_str().ok_or(MALFORMED)?;
						rev == Self::rev(item.version)
							&& !(is_same && is_strict)
					}
					Some("add") | None => false,
					_ => return Err(MALFORMED),
				};
				match (is_met, is_same) {
					(false, true) if is_strict => {
						return Err(MockError(409, "path/conflict/file"));
					}
					(false, false) => {
						return Err(MockError(409, "path/conflict/file"));
					}
					// "nothing gets written; no conflict"
					(_, true) => {}
					(true, false) => {
						self.made += 1;
						let made = self.made;
						let item = self.stored(&id);
						item.kind = StoredKind::File(bytes);
						item.version = made;
						item.modified = Timestamp::now();
						self.tell(&id);
					}
				}
				id
			}
		};
		Ok(Told::Json(self.file_json(&id)))
	}

	fn stored(&mut self, id: &str) -> &mut StoredItem {
		self.items.iter_mut().find(|item| item.id == id).unwrap()
	}

	/// Whether the body is what its `content_hash` says, and may be sent.
	fn check_part(arg: &Json, body: &[u8]) -> Result<(), MockError> {
		if body.len() > 150 * 1024 * 1024 {
			return Err(MockError(409, "payload_too_large"));
		}
		match arg["content_hash"].as_str() {
			Some(hash) if hash != ContentHash::new(body).unwrap().as_str() => {
				Err(MockError(409, "content_hash_mismatch"))
			}
			_ => Ok(()),
		}
	}

	/// The session a cursor is of, where its offset is what it has.
	fn session(
		&mut self,
		arg: &Json,
		wrong: &'static str,
	) -> Result<&mut Vec<u8>, MockError> {
		let cursor = &arg["cursor"];
		let index = cursor["session_id"]
			.as_str()
			.and_then(|id| id.strip_prefix("pid_upload_session:"))
			.and_then(|index| index.parse::<usize>().ok())
			.ok_or(MALFORMED)?;
		let session = &mut self.sessions[index];
		match cursor["offset"].as_u64() == Some(session.len() as u64) {
			true => Ok(session),
			false => Err(MockError(409, wrong)),
		}
	}

	/// `files/move_v2`.
	fn relocate(&mut self, arg: &Json) -> Answered {
		let path = |field: &str| arg[field].as_str().ok_or(MALFORMED);
		let Place::Item(id) = self.place(path("from_path")?)? else {
			return Err(MockError(409, "from_lookup/not_found"));
		};
		let (parent, name) = match self.place(path("to_path")?)? {
			Place::Free { parent, name } => (parent, name),
			Place::Nowhere => return Err(MockError(409, "to/malformed_path")),
			// "we do not currently support case-only renaming", assumed to be
			// refused as any name taken is
			Place::Item(held) => {
				let held = self.item(&held).unwrap();
				return Err(match held.kind {
					StoredKind::Folder => MockError(409, "to/conflict/folder"),
					_ => MockError(409, "to/conflict/file"),
				});
			}
		};
		let within = self.within(&id);
		let before = self.path(self.item(&id).unwrap()).to_lowercase();
		self.changes.push(before);
		let item = self.stored(&id);
		(item.parent, item.name) = (parent, name);
		for id in within {
			self.tell(&id);
		}
		let moved = self.json(self.item(&id).unwrap());
		Ok(Told::Json(json!({ "metadata": moved })))
	}

	/// An item, and all it holds.
	fn within(&self, id: &str) -> Vec<String> {
		let path = self.path(self.item(id).unwrap());
		self.items
			.iter()
			.filter(|item| !self.is_gone(item))
			.filter(|item| {
				item.id == id
					|| self.path(item).starts_with(&format!("{path}/"))
			})
			.map(|item| item.id.clone())
			.collect()
	}

	/// `files/delete_v2`. A folder is told of alone, "remove it and all its
	/// children" being left to who reads that.
	fn delete(&mut self, arg: &Json) -> Answered {
		let path = arg["path"].as_str().ok_or(MALFORMED)?;
		let Place::Item(id) = self.place(path)? else {
			return Err(MockError(409, "path_lookup/not_found"));
		};
		let item = self.item(&id).unwrap().clone();
		if let Some(rev) = arg["parent_rev"].as_str() {
			// "This field does not support deleting a folder"
			if matches!(item.kind, StoredKind::Folder) {
				return Err(MALFORMED);
			}
			if rev != Self::rev(item.version) {
				// assumed, no page saying which
				return Err(MockError(409, "path_write/conflict/file"));
			}
		}
		let metadata = self.json(&item);
		self.changes.push(self.path(&item).to_lowercase());
		self.stored(&id).is_deleted = true;
		Ok(Told::Json(json!({ "metadata": metadata })))
	}

	/// `files/list_revisions`, of the file last at a path. A folder has none,
	/// which is assumed to be said as `not_file`.
	fn list_revisions(&self, arg: &Json) -> Answered {
		let path = arg["path"].as_str().ok_or(MALFORMED)?;
		let last = self.revisions.iter().rev().find(|(at, _)| at == path);
		let Some((_, id)) = last else {
			return Err(MockError(409, "path/not_file"));
		};
		let is_there = self.find(path).is_ok_and(|item| &item.id == id);
		let item = self.items.iter().find(|item| &item.id == id).unwrap();
		let mut json = self.json(item);
		json.as_object_mut().unwrap().remove(".tag");
		Ok(Told::Json(json!({
			"is_deleted": !is_there,
			"entries": [json],
			"has_more": false,
		})))
	}

	fn account(&self) -> Json {
		let root = self.team_root.as_deref().unwrap_or("3235641");
		json!({
			"account_id": MockDropbox::ACCOUNT,
			"name": { "display_name": "Ann Wren" },
			"email": "ann@example.com",
			"root_info": {
				".tag": if self.team_root.is_some() { "team" } else { "user" },
				"root_namespace_id": root,
				"home_namespace_id": "3235641",
			},
		})
	}

	/// The routes of `api.dropboxapi.com`.
	fn answer(&mut self, route: &str, arg: &Json) -> Answered {
		let path = || arg["path"].as_str().ok_or(MALFORMED);
		match route {
			"users/get_current_account" if arg.is_null() => {
				Ok(Told::Json(self.account()))
			}
			// "Metadata for the root folder is unsupported"
			"files/get_metadata" => {
				Ok(Told::Json(self.json(self.find(path()?)?)))
			}
			"files/list_folder" => {
				let listing = self.list(arg)?;
				// one empty goes on to what changes, which nothing has
				Ok(self.page(listing))
			}
			"files/list_folder/get_latest_cursor" => {
				let mut listing = self.list(arg)?;
				listing.waiting.clear();
				Ok(Told::Json(json!({ "cursor": self.cursor(listing) })))
			}
			"files/list_folder/continue" => {
				let listing = self.listing(arg)?;
				Ok(self.page(listing))
			}
			"files/list_revisions" => self.list_revisions(arg),
			"files/search_v2" => {
				let text = arg["query"].as_str().ok_or(MALFORMED)?;
				let text = text.to_lowercase();
				let found = self
					.items
					.iter()
					.filter(|item| !self.is_gone(item))
					.filter(|item| {
						let held = match &item.kind {
							StoredKind::File(bytes) => {
								String::from_utf8_lossy(bytes).to_lowercase()
							}
							_ => String::new(),
						};
						item.name.to_lowercase().contains(&text)
							|| held.contains(&text)
					})
					.map(|item| self.json(item))
					.collect();
				Ok(self.found(found))
			}
			"files/search/continue_v2" => {
				let found = arg["cursor"]
					.as_str()
					.and_then(|cursor| cursor.strip_prefix("search"))
					.and_then(|index| index.parse::<usize>().ok())
					.and_then(|index| self.searches.get(index - 1).cloned())
					.ok_or(MockError(409, "reset"))?;
				Ok(self.found(found))
			}
			// `WritePath`, which no id is
			"files/create_folder_v2" if !path()?.starts_with('/') => {
				Err(MALFORMED)
			}
			"files/create_folder_v2" => match self.place(path()?)? {
				Place::Free { parent, name } => {
					let id = self.add(parent, &name, StoredKind::Folder);
					Ok(Told::Json(json!({ "metadata": self.file_json(&id) })))
				}
				Place::Nowhere => panic!("a folder above it would be made"),
				Place::Item(id) => Err(match self.item(&id).unwrap().kind {
					StoredKind::Folder => {
						MockError(409, "path/conflict/folder")
					}
					_ => MockError(409, "path/conflict/file"),
				}),
			},
			"files/move_v2" => self.relocate(arg),
			"files/delete_v2" => self.delete(arg),
			_ => Err(MockError(404, "")),
		}
	}

	/// The routes of `content.dropboxapi.com`.
	fn content(&mut self, route: &str, arg: &Json, body: &[u8]) -> Answered {
		let path = || arg["path"].as_str().ok_or(MALFORMED);
		match route {
			"files/download" => {
				let item = self.find(path()?)?;
				match &item.kind {
					StoredKind::File(bytes) => {
						Ok(Told::File(bytes.clone(), self.file_json(&item.id)))
					}
					StoredKind::Folder => Err(MockError(409, "path/not_file")),
					StoredKind::Paper => {
						Err(MockError(409, "unsupported_file"))
					}
				}
			}
			"files/export" => {
				let item = self.find(path()?)?;
				if !matches!(item.kind, StoredKind::Paper) {
					return Err(MockError(409, "non_exportable"));
				}
				let format =
					arg["export_format"].as_str().unwrap_or("markdown");
				if !["markdown", "html", "plain_text", "pages"]
					.contains(&format)
				{
					return Err(MockError(409, "invalid_export_format"));
				}
				let bytes = format!("today, as {format}").into_bytes();
				Ok(Told::File(
					bytes,
					json!({ "file_metadata": self.file_json(&item.id) }),
				))
			}
			"files/upload" => {
				Self::check_part(arg, body)?;
				self.commit(arg, body.to_vec())
			}
			"files/upload_session/start" => {
				Self::check_part(arg, body)?;
				self.sessions.push(body.to_vec());
				let index = self.sessions.len() - 1;
				Ok(Told::Json(json!({
					"session_id": format!("pid_upload_session:{index}"),
				})))
			}
			"files/upload_session/append_v2" => {
				Self::check_part(arg, body)?;
				self.session(arg, "incorrect_offset")?.extend(body);
				Ok(Told::Json(Json::Null))
			}
			"files/upload_session/finish" => {
				Self::check_part(arg, body)?;
				let session =
					self.session(arg, "lookup_failed/incorrect_offset")?;
				session.extend(body);
				let bytes = session.clone();
				// "Data has already been appended to the upload session.
				// Please retry with empty data body and updated offset"
				// (`upload-session-finish`, `UploadSessionFinishError.path`)
				if core::mem::take(&mut self.is_busy) {
					return Err(MockError(
						409,
						"path/too_many_write_operations",
					));
				}
				self.commit(&arg["commit"], bytes)
			}
			_ => Err(MockError(404, "")),
		}
	}
}

impl VendorMock for MockDropbox {
	fn install(&self, app: &mut App) { app.add_plugins(DropboxPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			assert_eq!(*parts.method(), HttpMethod::Post);
			let header = |name: &str| parts.headers.first_raw(name);
			let json = |text: &[u8]| serde_json::from_slice::<Json>(text);
			let route = parts.url().path_string();
			let route = route.trim_start_matches('/');
			let route = route.strip_prefix("2/").unwrap();
			let is_known = header("authorization")
				.is_some_and(|sent| sent.contains(MockTransport::CREDENTIAL));
			let mut state = this.state();
			// 1. the one host that asks for no token
			if parts.url().host() == Some("notify.dropboxapi.com") {
				assert_eq!(route, "files/list_folder/longpoll");
				assert!(!is_known, "it needs no token");
				let listing = match state.listing(&json(&body)?) {
					Ok(listing) => listing,
					Err(refusal) => return refusal.respond().xok(),
				};
				let mut told =
					json!({ "changes": listing.since < state.changes.len() });
				if let Some(backoff) = state.backoff.take() {
					told["backoff"] = backoff.into();
				}
				return Response::with_json(&told);
			}
			if !is_known {
				return MockError(401, "invalid_access_token").respond().xok();
			}
			// 2. where paths are from
			if let Some(root) = state.team_root.clone()
				&& route.starts_with("files/")
			{
				let sent = header("dropbox-api-path-root")
					.map(|root| json(root.as_bytes()))
					.transpose()?;
				let Some(sent) = sent else {
					// their own folder, which holds none of this
					return MockError(409, "path/not_found").respond().xok();
				};
				if sent != json!({ ".tag": "root", "root": root }) {
					return MockError(422, "invalid_root").respond().xok();
				}
			}
			// 3. its argument in the body, or in a header beside a file
			let answer = match parts.url().host() {
				Some("api.dropboxapi.com") => {
					assert_eq!(
						header("content-type"),
						Some("application/json")
					);
					state.answer(route, &json(&body)?)
				}
				Some("content.dropboxapi.com") => {
					let arg = header("dropbox-api-arg").unwrap();
					assert!(
						arg.bytes().all(|byte| (b' '..=b'~').contains(&byte))
					);
					if route.contains("upload") {
						assert_eq!(
							header("content-type"),
							Some("application/octet-stream")
						);
					} else {
						assert!(body.is_empty());
					}
					state.content(route, &json(arg.as_bytes())?, &body)
				}
				host => panic!("nothing is asked of {host:?}"),
			};
			match answer {
				Ok(Told::Json(json)) => Response::with_json(&json),
				Ok(Told::File(bytes, about)) => {
					let about = about
						.to_string()
						.chars()
						.map(|letter| match letter.is_ascii() {
							true => letter,
							false => '?',
						})
						.collect::<String>();
					Response::ok_body(bytes, MediaType::Bytes)
						.with_header("Dropbox-API-Result", &about)
						.xok()
				}
				Err(refusal) => refusal.respond().xok(),
			}
		})
	}

	fn refuse(
		&self,
		request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		let is_cursor = {
			let path = request.path_string();
			path.ends_with("list_folder/continue") || path.ends_with("longpoll")
		};
		match refusal {
			MockRefusal::LapsedToken => MockError(401, "expired_access_token"),
			// `TokenScopeError`
			MockRefusal::RefusedScope => {
				return Response::with_json(&json!({
					"error_summary": "missing_scope/.",
					"error": {
						".tag": "missing_scope",
						"required_scope": "files.metadata.read",
					},
				}))
				.unwrap()
				.with_status(StatusCode::UNAUTHORIZED)
				.xsome();
			}
			MockRefusal::Forbidden => MockError(403, "no_permission"),
			MockRefusal::Throttled { wait } => {
				return MockError(429, "too_many_requests")
					.respond()
					.with_header("Retry-After", &wait.as_secs().to_string())
					.xsome();
			}
			MockRefusal::NotFound => MockError(409, "path/not_found"),
			MockRefusal::QuotaSpent => {
				MockError(409, "path/insufficient_space")
			}
			MockRefusal::CursorExpired if is_cursor => MockError(409, "reset"),
			MockRefusal::CursorExpired => return None,
			MockRefusal::Unavailable => MockError(500, "internal_error"),
		}
		.respond()
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut state = self.state();
		match event {
			MockEvent::Arrives { .. } => {
				let name = format!("New {}.txt", state.made);
				state.add(
					Some(Self::GARDEN.into()),
					&name,
					StoredKind::File(b"new".to_vec()),
				);
			}
			MockEvent::Changes { .. } => {
				state.made += 1;
				let made = state.made;
				let item = state.stored(Self::NOTES);
				item.version = made;
				item.kind = StoredKind::File(b"changed".to_vec());
				state.tell(Self::NOTES);
			}
			MockEvent::Vanishes { .. } => {
				let id = state.items.last().unwrap().id.clone();
				state.delete(&json!({ "path": id })).ok().unwrap();
			}
		}
	}
}

/// Run `test` with the Dropbox, its account and its tag declaring `tag` too.
async fn with_scene<Fut>(
	mock: &MockDropbox,
	tag: &str,
	test: impl 'static + FnOnce(MockScene) -> Fut,
) where
	Fut: 'static + Future<Output = Result>,
{
	let team = match mock.is_team {
		true => "team_space=true",
		false => "",
	};
	let scene = format!(
		r#"
<DropboxAccount bx:ref="office" name="office" client_id="YOUR_APP_KEY"
	secret="OFFICE_DROPBOX"/>
<Router>
	<Dropbox account=$entity:office {team} {tag}/>
</Router>
"#
	);
	MockTransport::new(mock.clone())
		.run(&scene, test)
		.await
		.unwrap();
}

async fn conforms_as(is_team: bool) {
	with_scene(&MockDropbox::new(is_team), "", |scene| async move {
		let drive = scene.handle::<FileDrive>().await?;
		let ids = MockDropbox::ids();
		FileDrive::run(drive, scene.mock.clone(), ids).await
	})
	.await;
}

#[beet::test(timeout_ms = 120_000)]
async fn conforms() { conforms_as(false).await; }

#[beet::test(timeout_ms = 120_000)]
async fn a_team_space_conforms() { conforms_as(true).await; }

#[beet::test(timeout_ms = 60_000)]
async fn its_feed_conforms() {
	for is_team in [false, true] {
		let mock = MockDropbox::new(is_team);
		with_scene(&mock, r#"watch=["files"]"#, |scene| async move {
			let feed = scene.feed("files").await?;
			ChangeChecks::new(&scene.mock).feed(&feed).await
		})
		.await;
	}
}

fn id(id: &str) -> FileId { FileId::parse(id).unwrap() }

/// A file is told of by its id however it changed, one moved as changed and one
/// deleted as removed. A folder deleted tells nothing.
#[beet::test(timeout_ms = 30_000)]
async fn tells_what_changes() {
	let mock = MockDropbox::new(false);
	with_scene(&mock, r#"watch=["files"]"#, |scene| async move {
		let drive = scene.handle::<FileDrive>().await?;
		let feed = scene.feed("files").await?;
		feed.pass().await?.landed.xpect_eq(0);
		// 1. there and back, each told of
		for name in ["Another.txt", "Notes.txt"] {
			drive
				.relocate(
					id(MockDropbox::NOTES),
					FileFolder::Id(id(MockDropbox::GARDEN)),
					name.into(),
				)
				.await?;
			feed.pass().await?;
		}
		feed.pass().await?.landed.xpect_eq(2);
		// 2. a file, by its revisions
		drive.trash(id(MockDropbox::ONE), None).await?;
		feed.pass().await?.landed.xpect_eq(3);
		// 3. a folder, moved with the two left in it, then deleted
		drive
			.relocate(id(MockDropbox::BEDS), FileFolder::Root, "Plots".into())
			.await?;
		feed.pass().await?.landed.xpect_eq(6);
		drive.trash(id(MockDropbox::BEDS), None).await?;
		feed.pass().await?.landed.xpect_eq(6);
		OK
	})
	.await;
}

/// More than one part goes by a session: refused over another of its name, and
/// whole whichever answer of it is lost or where its commit is asked twice.
#[beet::test(timeout_ms = 120_000)]
async fn uploads_what_is_large() {
	const LARGE: usize = 2 * DropboxUpload::PART + 5;
	let mock = MockDropbox::new(false);
	let seen = mock.clone();
	with_scene(&mock, "", |scene| async move {
		let drive = scene.handle::<FileDrive>().await?;
		let body =
			|byte: u8| MediaBytes::new(MediaType::Bytes, vec![byte; LARGE]);
		let create = |byte: u8| {
			drive.create(
				FileFolder::Root,
				"Large.bin".into(),
				body(byte),
				CallToken::mint(),
			)
		};
		// 1. in three parts
		let entry = create(1).await?;
		seen.state().sessions.len().xpect_eq(1);
		create(2)
			.await
			.unwrap_err()
			.downcast_ref::<FileDriveError>()
			.unwrap()
			.clone()
			.xpect_eq(FileDriveError::NameTaken {
				name: "Large.bin".into(),
			});
		// 2. whichever answer is lost, it is there once and whole
		for (lost, byte) in [(1, 3), (2, 4), (3, 5), (4, 6)] {
			scene.mock.fail_after(lost, MockFault::LoseReply);
			drive.replace(entry.id.clone(), body(byte), None).await?;
			let read = drive.read(entry.id.clone()).await?;
			read.bytes().len().xpect_eq(LARGE);
			read.bytes().iter().all(|read| *read == byte).xpect_true();
		}
		// 3. a commit refused for other writes is asked again
		seen.state().is_busy = true;
		drive.replace(entry.id.clone(), body(7), None).await?;
		let read = drive.read(entry.id.clone()).await?;
		read.bytes().len().xpect_eq(LARGE);
		read.bytes().iter().all(|read| *read == 7).xpect_true();
		OK
	})
	.await;
}

/// A name is checked before it is read as a path, any other goes through a
/// header, and one is changed in case alone.
#[beet::test(timeout_ms = 30_000)]
async fn a_name_is_no_path() {
	with_scene(&MockDropbox::new(false), "", |scene| async move {
		let drive = scene.handle::<FileDrive>().await?;
		let garden = || FileFolder::Id(id(MockDropbox::GARDEN));
		let create = |name: &str| {
			drive.create(
				garden(),
				name.into(),
				MediaBytes::new_text("yes"),
				CallToken::mint(),
			)
		};
		for name in ["../Plan.txt", "a\\b", "", ".."] {
			create(name)
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("takes no name");
			drive.find(garden(), name.into()).await?.xpect_empty();
		}
		let entry = create("Ann's 50% & \"more\" ü🌻.txt").await?;
		drive
			.find(garden(), "ann's 50% & \"more\" Ü🌻.TXT".into())
			.await?
			.xpect_eq(vec![entry.clone()]);
		let name = SmolStr::new("ANN's 50% & \"more\" ü🌻.txt");
		let renamed = drive
			.relocate(entry.id.clone(), garden(), name.clone())
			.await?;
		renamed.name.xpect_eq(name);
		renamed.id.xpect_eq(entry.id);
		OK
	})
	.await;
}

/// The same bytes over themselves are no change, at the version they are and at
/// no other.
#[beet::test(timeout_ms = 30_000)]
async fn the_same_bytes_are_no_change() {
	with_scene(&MockDropbox::new(false), "", |scene| async move {
		let drive = scene.handle::<FileDrive>().await?;
		let notes = id(MockDropbox::NOTES);
		let before = drive.get(notes.clone()).await?.unwrap();
		let FileKind::File { version, .. } = before.kind.clone() else {
			bevybail!("the notes are a file");
		};
		let body = drive.read(notes.clone()).await?;
		drive
			.replace(notes.clone(), body.clone(), Some(version))
			.await?
			.xpect_eq(before);
		let other = FileVersion::parse("a1c10ce0dd78")?;
		drive
			.replace(notes.clone(), body, Some(other))
			.await
			.unwrap_err()
			.downcast_ref::<FileDriveError>()
			.unwrap()
			.clone()
			.xpect_eq(FileDriveError::VersionMoved { id: notes });
		OK
	})
	.await;
}

/// A person who changed teams is asked where they are again.
#[beet::test(timeout_ms = 30_000)]
async fn follows_its_team() {
	let mock = MockDropbox::new(true);
	let team = mock.clone();
	with_scene(&mock, "", |scene| async move {
		let drive = scene.handle::<FileDrive>().await?;
		let notes = || drive.get(id(MockDropbox::NOTES));
		notes().await?.is_some().xpect_true();
		team.state().team_root = Some("8".into());
		notes()
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("root");
		notes().await?.is_some().xpect_true();
		OK
	})
	.await;
}

/// A wait ends at an answer, and the next leaves Dropbox alone for as long as
/// that said.
#[beet::test(timeout_ms = 30_000)]
async fn waits_as_it_is_told() {
	let mock = MockDropbox::new(false);
	let told = mock.clone();
	with_scene(&mock, r#"watch=["files"]"#, |scene| async move {
		let feed = scene.feed("files").await?;
		feed.pass().await?;
		told.state().backoff = Some(2);
		feed.wait().await?;
		let began = Instant::now();
		feed.wait().await?;
		(began.elapsed() >= Duration::from_millis(1_500)).xpect_true();
		// one that lapsed is for the next poll to say
		scene
			.mock
			.fail_next(MockFault::Refuse(MockRefusal::CursorExpired));
		feed.wait().await
	})
	.await;
}
