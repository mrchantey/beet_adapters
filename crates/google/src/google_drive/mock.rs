//! [`GoogleDriveMock`], Google Drive as its documentation has it, and the suites
//! run over it.
use super::lock::*;
use crate::prelude::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;

/// One person's drive in memory.
#[derive(Clone)]
struct GoogleDriveMock(Arc<Mutex<DriveState>>);

#[derive(Default)]
struct DriveState {
	/// In the order they were made
	/// (<https://developers.google.com/workspace/drive/api/reference/rest/v3/files>).
	files: Vec<StoredFile>,
	/// Every id given, by
	/// <https://developers.google.com/workspace/drive/api/reference/rest/v3/files/generateIds>.
	reserved: Vec<String>,
	/// The method, file, metadata and type of each upload opened, by its id.
	sessions: Vec<UploadSession>,
	/// How many ids, revisions and times were given.
	made: u64,
	/// Each file that changed, in order.
	changes: Vec<String>,
	/// The id, resource, address and token of each that is open.
	channels: Vec<[String; 4]>,
	/// Whether a search of every drive leaves some unsearched, by
	/// <https://developers.google.com/workspace/drive/api/reference/rest/v3/files/list>.
	is_incomplete: bool,
}

#[derive(Clone)]
struct UploadSession {
	/// None for a new file.
	replaces: Option<String>,
	about: Json,
	media_type: String,
	length: usize,
}

#[derive(Clone, Default)]
struct StoredFile {
	id: String,
	name: String,
	mime_type: String,
	parent: Option<String>,
	is_trashed: bool,
	/// Another account's, which this one may write to and not put in the trash.
	is_anothers: bool,
	/// Of a shared drive the person is in, and never opened by them.
	is_unopened: bool,
	/// None for a folder and a document.
	bytes: Option<Vec<u8>>,
	revision: u64,
	created: String,
	modified: String,
	properties: serde_json::Map<String, Json>,
}

/// A refusal as <https://developers.google.com/workspace/drive/api/guides/handle-errors>
/// has it: its status, domain, reason and message.
#[derive(Debug, Clone, Copy)]
struct DriveRefusal(u16, &'static str, &'static str, &'static str);

type Answered = Result<Response, DriveRefusal>;

impl DriveRefusal {
	const NOT_FOUND: Self =
		Self(404, "global", "notFound", "File not found: FILE_ID.");
	const INVALID: Self = Self(400, "global", "badRequest", "Bad Request");
	/// A `409`, by
	/// <https://developers.google.com/workspace/drive/api/guides/manage-uploads>,
	/// its reason in no page.
	const TAKEN: Self = Self(
		409,
		"global",
		"fileIdInUse",
		"A file already exists with the provided ID.",
	);
	const NO_BYTES: Self = Self(
		403,
		"global",
		"fileNotDownloadable",
		"Only files with binary content can be downloaded. Use Export with \
		 Docs Editors files.",
	);
	/// By <https://developers.google.com/workspace/drive/api/guides/delete>.
	const NOT_OWNER: Self = Self(
		403,
		"global",
		"insufficientFilePermissions",
		"The user does not have sufficient permissions for file {fileId}.",
	);
	const NO_EXPORT: Self = Self(
		403,
		"global",
		"fileNotExportable",
		"Export only supports Docs Editors files.",
	);

	fn respond(&self) -> Response {
		let Self(status, domain, reason, message) = self;
		let body = json!({"error": {
			"code": status,
			"message": message,
			"errors": [
				{"domain": domain, "reason": reason, "message": message},
			],
		}});
		Response::with_json(&body)
			.unwrap()
			.with_status(StatusCode::new(*status))
	}
}

impl GoogleDriveMock {
	const ROOT: &'static str = "0ARootOfAnn";
	const FOLDER: &'static str = "application/vnd.google-apps.folder";
	const DOCUMENT: &'static str = "application/vnd.google-apps.document";
	/// Two of those a document may be had as, by
	/// <https://developers.google.com/workspace/drive/api/guides/ref-export-formats>.
	const EXPORTS: [&'static str; 2] = ["application/pdf", "text/markdown"];
	/// The most on a page, however many more are asked for, `pageSize` being
	/// the most there may be.
	const PAGE: usize = 2;

	/// `Garden`, beside a trashed file, twins, a document, a shortcut and two
	/// copies a person made of a lock's marker, which fill a page.
	fn new() -> Self {
		let mut state = DriveState::default();
		let mut add = |id: &str,
		               parent: Option<&str>,
		               name: &str,
		               mime_type: &str,
		               bytes: Option<&str>| {
			let time = state.tick();
			state.files.push(StoredFile {
				id: id.into(),
				name: name.into(),
				mime_type: mime_type.into(),
				parent: parent.map(str::to_string),
				bytes: bytes.map(|bytes| bytes.as_bytes().to_vec()),
				revision: state.made,
				created: time.clone(),
				modified: time,
				..default()
			});
		};
		let garden = Some("garden");
		let text = "text/plain";
		add(Self::ROOT, None, "My Drive", Self::FOLDER, None);
		add("garden", Some(Self::ROOT), "Garden", Self::FOLDER, None);
		add("beds", garden, "Beds", Self::FOLDER, None);
		add(
			"notes",
			garden,
			"Notes.txt",
			text,
			Some("Sow the harvest peas"),
		);
		add("copy1", garden, ".beet-lock", text, Some(""));
		add("copy2", garden, ".beet-lock", text, Some(""));
		add("twin1", garden, "Plan.txt", text, Some("harvest first"));
		add("twin2", garden, "Plan.txt", text, Some("harvest second"));
		add("diary", garden, "Diary", Self::DOCUMENT, None);
		add(
			"short",
			garden,
			"To the shed",
			"application/vnd.google-apps.shortcut",
			None,
		);
		add("old", garden, "Old.txt", text, Some("harvest of last year"));
		add("one", Some("beds"), "One.txt", text, Some("harvest one"));
		add("two", Some("beds"), "Two.txt", text, Some("harvest two"));
		state.file("old").unwrap().is_trashed = true;
		Self(Arc::new(Mutex::new(state)))
	}

	fn ids() -> FileMockIds {
		let id = |id: &str| FileId::parse(id).unwrap();
		let ids = |ids: &[&str]| ids.iter().map(|one| id(one)).collect();
		FileMockIds {
			folder: id("garden"),
			name: "Garden".into(),
			items: ids(&["beds", "notes", "twin1", "twin2", "diary", "short"]),
			file: id("notes"),
			bytes: Bytes::from_static(b"Sow the harvest peas"),
			trashed: id("old"),
			document: Some(id("diary")),
			twins: Some([id("twin1"), id("twin2")]),
			text: "harvest".into(),
			found: ids(&["notes", "twin1", "twin2", "one", "two"]),
		}
	}

	fn state(&self) -> std::sync::MutexGuard<'_, DriveState> {
		self.0.lock().unwrap()
	}
}

impl StoredFile {
	fn is_folder(&self) -> bool { self.mime_type == GoogleDriveMock::FOLDER }

	/// As a `fields` of every one asks for it.
	fn json(&self, is_trashed: bool) -> Json {
		let mut json = json!({
			"id": self.id,
			"name": self.name,
			"mimeType": self.mime_type,
			"trashed": is_trashed,
			"createdTime": self.created,
			"modifiedTime": self.modified,
			"webViewLink": format!("https://drive.google.com/file/d/{}/view", self.id),
		});
		if let Some(parent) = &self.parent {
			json["parents"] = json!([parent]);
		}
		if !self.properties.is_empty() {
			json["properties"] = Json::Object(self.properties.clone());
		}
		if let Some(bytes) = &self.bytes {
			json["size"] = bytes.len().to_string().into();
			json["headRevisionId"] = format!("rev-{}", self.revision).into();
		}
		if self.mime_type == GoogleDriveMock::DOCUMENT {
			json["size"] = "1024".into();
			json["exportLinks"] = GoogleDriveMock::EXPORTS
				.iter()
				.map(|format| {
					let link = format!(
						"https://docs.google.com/feeds/download/{}",
						self.id
					);
					(format.to_string(), Json::from(link))
				})
				.collect::<serde_json::Map<_, _>>()
				.into();
		}
		json
	}
}

impl DriveState {
	/// The next moment, to the millisecond.
	fn tick(&mut self) -> String {
		self.made += 1;
		// from now, since a lock is as old as Drive says
		Timestamp::now().format_iso8601()
	}

	fn file(&mut self, id: &str) -> Result<&mut StoredFile, DriveRefusal> {
		let id = match id {
			"root" => GoogleDriveMock::ROOT,
			id => id,
		};
		self.files
			.iter_mut()
			.find(|file| file.id == id)
			.ok_or(DriveRefusal::NOT_FOUND)
	}

	/// Whether it or a folder it is in was put in the trash.
	fn is_trashed(&self, file: &StoredFile) -> bool {
		file.is_trashed
			|| file.parent.as_ref().is_some_and(|parent| {
				self.files
					.iter()
					.find(|file| &file.id == parent)
					.is_some_and(|parent| self.is_trashed(parent))
			})
	}

	fn json(&self, file: &StoredFile) -> Json {
		file.json(self.is_trashed(file))
	}

	/// A metadata of `create` or `update`, onto a file.
	fn describe(
		&mut self,
		file: &mut StoredFile,
		about: &Json,
	) -> Result<(), DriveRefusal> {
		for (field, value) in about.as_object().ok_or(DriveRefusal::INVALID)? {
			let text = || {
				value
					.as_str()
					.map(str::to_string)
					.ok_or(DriveRefusal::INVALID)
			};
			match field.as_str() {
				"name" => file.name = text()?,
				"mimeType" => file.mime_type = text()?,
				"trashed" => {
					file.is_trashed =
						value.as_bool().ok_or(DriveRefusal::INVALID)?;
				}
				// each kept but those given
				"properties" => {
					for (name, value) in value.as_object().unwrap() {
						// by <https://developers.google.com/workspace/drive/api/guides/properties>
						let value = value.as_str().unwrap();
						assert!(name.len() + value.len() <= 124);
						file.properties.insert(name.clone(), value.into());
					}
				}
				"id" | "parents" | "description" => {}
				_ => return Err(DriveRefusal::INVALID),
			}
		}
		Ok(())
	}

	fn create(
		&mut self,
		about: &Json,
		media_type: &str,
		bytes: Vec<u8>,
	) -> Result<Json, DriveRefusal> {
		// 1. under an id given for it, once
		let id = match about["id"].as_str() {
			Some(id) => id.to_string(),
			None => {
				self.made += 1;
				format!("made-{}", self.made)
			}
		};
		if about["id"].is_string() && !self.reserved.contains(&id) {
			return Err(DriveRefusal::INVALID);
		}
		if self.files.iter().any(|file| file.id == id) {
			return Err(DriveRefusal::TAKEN);
		}
		// 2. in one folder
		let parent = match about["parents"].as_array().map(Vec::as_slice) {
			None => "root",
			Some([parent]) => parent.as_str().ok_or(DriveRefusal::INVALID)?,
			Some(_) => return Err(DriveRefusal::INVALID),
		};
		let parent = self.file(parent)?;
		if !parent.is_folder() {
			return Err(DriveRefusal::INVALID);
		}
		let parent = parent.id.clone();
		// 3. as it is said to be
		let time = self.tick();
		let mut file = StoredFile {
			id,
			name: "Untitled".into(),
			mime_type: media_type.into(),
			parent: Some(parent),
			revision: self.made,
			created: time.clone(),
			modified: time,
			..default()
		};
		self.describe(&mut file, about)?;
		file.bytes = (!file.is_folder()).then_some(bytes);
		self.changes.push(file.id.clone());
		let json = self.json(&file);
		self.files.push(file);
		Ok(json)
	}

	fn update(
		&mut self,
		id: &str,
		parts: &RequestParts,
		about: &Json,
		bytes: Option<Vec<u8>>,
	) -> Result<Json, DriveRefusal> {
		let mut file = self.file(id)?.clone();
		// only its owner may
		if file.is_anothers && about["trashed"] == true {
			return Err(DriveRefusal::NOT_OWNER);
		}
		self.describe(&mut file, about)?;
		if let Some(parent) = parts.get_param("removeParents") {
			if file.parent.as_deref() != Some(parent) {
				return Err(DriveRefusal::INVALID);
			}
			file.parent = None;
		}
		if let Some(parent) = parts.get_param("addParents") {
			let parent = self.file(parent)?.id.clone();
			// "A file can only have one parent folder"
			if file.parent.replace(parent).is_some() {
				return Err(DriveRefusal::INVALID);
			}
		}
		file.modified = self.tick();
		if let Some(bytes) = bytes {
			file.bytes = Some(bytes);
			file.revision = self.made;
		}
		self.changes.push(file.id.clone());
		let json = self.json(&file);
		*self.file(id)? = file;
		Ok(json)
	}

	/// By <https://developers.google.com/workspace/drive/api/guides/ref-search-terms>.
	fn meets(
		&self,
		file: &StoredFile,
		query: &str,
	) -> Result<bool, DriveRefusal> {
		// one that asks for nothing is met by all
		if query.is_empty() {
			return Ok(true);
		}
		// 1. each quoted text by its number
		let mut texts = Vec::new();
		let mut terms = String::new();
		let mut chars = query.chars();
		while let Some(char) = chars.next() {
			if char != '\'' {
				terms.push(char);
				continue;
			}
			let mut text = String::new();
			loop {
				match chars.next().ok_or(DriveRefusal::INVALID)? {
					'\'' => break,
					'\\' => {
						text.push(chars.next().ok_or(DriveRefusal::INVALID)?);
					}
					char => text.push(char),
				}
			}
			terms.push_str(&format!("#{}", texts.len()));
			texts.push(text);
		}
		let text = |number: &str| {
			number
				.strip_prefix('#')
				.and_then(|number| number.parse::<usize>().ok())
				.map(|number| texts[number].clone())
				.ok_or(DriveRefusal::INVALID)
		};
		// 2. whole words of a name or what is in it
		let words = |text: &str| {
			let words = text
				.to_lowercase()
				.split(|char: char| !char.is_alphanumeric())
				.filter(|word| !word.is_empty())
				.collect::<Vec<_>>()
				.join(" ");
			format!(" {words} ")
		};
		for term in terms.split(" and ") {
			let term = term.split(' ').collect::<Vec<_>>();
			let is_met = match term.as_slice() {
				[parent, "in", "parents"] => {
					let parent = match text(parent)?.as_str() {
						"root" => GoogleDriveMock::ROOT.to_string(),
						parent => parent.to_string(),
					};
					if !self.files.iter().any(|file| file.id == parent) {
						return Err(DriveRefusal::NOT_FOUND);
					}
					file.parent == Some(parent)
				}
				["name", "=", name] => file.name == text(name)?,
				["fullText", "contains", sought] => {
					let held = String::from_utf8_lossy(
						file.bytes.as_deref().unwrap_or_default(),
					);
					words(&format!("{} {held}", file.name))
						.contains(&words(&text(sought)?))
				}
				["trashed", "=", "false"] => !self.is_trashed(file),
				_ => return Err(DriveRefusal::INVALID),
			};
			if !is_met {
				return Ok(false);
			}
		}
		Ok(true)
	}

	fn list(&self, parts: &RequestParts) -> Answered {
		// the default corpus, `user`, holds only what the person has opened, by
		// <https://developers.google.com/workspace/drive/api/guides/enable-shareddrives>
		let is_every = parts.get_param("corpora") == Some("allDrives");
		let mut files = Vec::new();
		for file in &self.files {
			// the root folder itself is in no listing
			if file.id != GoogleDriveMock::ROOT
				&& (is_every || !file.is_unopened)
				&& self.meets(file, parts.get_param("q").unwrap_or_default())?
			{
				files.push(self.json(file));
			}
		}
		let first = Self::first(parts)?;
		let size = Self::page_size(parts)?;
		let mut page = json!({
			"files": files.iter().skip(first).take(size).collect::<Vec<_>>(),
		});
		if files.len() > first + size {
			page["nextPageToken"] = (first + size).to_string().into();
		}
		if is_every && self.is_incomplete {
			page["incompleteSearch"] = true.into();
		}
		Self::respond(&page)
	}

	fn first(parts: &RequestParts) -> Result<usize, DriveRefusal> {
		parts
			.get_param("pageToken")
			.unwrap_or("0")
			.parse()
			.map_err(|_| DriveRefusal::INVALID)
	}

	fn page_size(parts: &RequestParts) -> Result<usize, DriveRefusal> {
		let asked = parts
			.get_param("pageSize")
			.unwrap_or("100")
			.parse::<usize>()
			.map_err(|_| DriveRefusal::INVALID)?;
		Ok(asked.min(GoogleDriveMock::PAGE))
	}

	/// By <https://developers.google.com/workspace/drive/api/guides/manage-changes>,
	/// a file that changed often being told of once, when it last did.
	fn changes(&self, parts: &RequestParts) -> Answered {
		let first = Self::first(parts)?;
		if parts.get_param("pageToken").is_none() {
			return Err(DriveRefusal::INVALID);
		}
		let last = (first + Self::page_size(parts)?).min(self.changes.len());
		let changes = (first..last)
			.filter(|index| {
				!self.changes[index + 1..].contains(&self.changes[*index])
			})
			.map(|index| {
				let id = &self.changes[index];
				let file = self.files.iter().find(|file| &file.id == id);
				let mut change = json!({
					"kind": "drive#change",
					"changeType": "file",
					"fileId": id,
					"removed": file.is_none(),
					"time": format!("2027-01-01T00:00:{index:02}.000Z"),
				});
				if let Some(file) = file {
					change["file"] = self.json(file);
				}
				change
			})
			.collect::<Vec<_>>();
		let mut page = json!({ "changes": changes });
		let next = match last < self.changes.len() {
			true => "nextPageToken",
			false => "newStartPageToken",
		};
		page[next] = last.to_string().into();
		Self::respond(&page)
	}

	fn respond(json: &Json) -> Answered {
		Ok(Response::with_json(json).unwrap())
	}

	/// The JSON and the file of a `multipart/related`.
	fn split(
		parts: &RequestParts,
		body: &[u8],
	) -> Result<(Json, String, Vec<u8>), DriveRefusal> {
		let boundary = parts
			.headers
			.first_raw("content-type")
			.and_then(|sent| {
				sent.strip_prefix("multipart/related; boundary=\"")
			})
			.and_then(|sent| sent.strip_suffix('"'))
			.ok_or(DriveRefusal::INVALID)?;
		let find = |bytes: &[u8], sought: &str| {
			bytes
				.windows(sought.len())
				.position(|window| window == sought.as_bytes())
				.ok_or(DriveRefusal::INVALID)
		};
		let part = |bytes: &[u8]| {
			let head = find(bytes, "\r\n\r\n")?;
			let tail = find(bytes, &format!("\r\n--{boundary}"))?;
			let media_type = core::str::from_utf8(&bytes[..head])
				.unwrap()
				.split("\r\n")
				.find_map(|line| line.strip_prefix("content-type: "))
				.unwrap_or_default()
				.to_string();
			Ok((media_type, bytes[head + 4..tail].to_vec(), tail + 2))
		};
		let (_, about, end) = part(body)?;
		let (media_type, bytes, _) = part(&body[end..])?;
		let about = serde_json::from_slice(&about)
			.map_err(|_| DriveRefusal::INVALID)?;
		Ok((about, media_type, bytes))
	}

	/// By <https://developers.google.com/workspace/drive/api/guides/manage-uploads>.
	fn upload(
		&mut self,
		parts: &RequestParts,
		body: &[u8],
		replaces: Option<&str>,
	) -> Answered {
		// 1. the bytes of a session
		if let Some(id) = parts.get_param("upload_id") {
			let session = id
				.parse::<usize>()
				.ok()
				.and_then(|index| self.sessions.get(index))
				.cloned()
				.ok_or(DriveRefusal::NOT_FOUND)?;
			if body.len() != session.length {
				return Err(DriveRefusal::INVALID);
			}
			let file = match &session.replaces {
				Some(id) => {
					self.update(id, parts, &session.about, Some(body.to_vec()))
				}
				None => self.create(
					&session.about,
					&session.media_type,
					body.to_vec(),
				),
			};
			return Self::respond(&file?);
		}
		match parts.get_param("uploadType") {
			// 2. a session opened, its address in a header and nothing else
			Some("resumable") => {
				let header = |name: &str| {
					parts
						.headers
						.first_raw(name)
						.map(str::to_string)
						.ok_or(DriveRefusal::INVALID)
				};
				self.sessions.push(UploadSession {
					replaces: replaces.map(str::to_string),
					about: serde_json::from_slice(body)
						.map_err(|_| DriveRefusal::INVALID)?,
					media_type: header("x-upload-content-type")?,
					length: header("x-upload-content-length")?
						.parse()
						.map_err(|_| DriveRefusal::INVALID)?,
				});
				let location = format!(
					"https://www.googleapis.com/upload/drive/v3/files?\
					 uploadType=resumable&upload_id={}",
					self.sessions.len() - 1
				);
				Ok(Response::ok().with_header("location", &location))
			}
			// 3. both at once, 5 MB and no more
			Some("multipart") => {
				let (about, media_type, bytes) = Self::split(parts, body)?;
				if bytes.len() > 5 * 1024 * 1024 {
					return Err(DriveRefusal::INVALID);
				}
				let file = match replaces {
					Some(id) => self.update(id, parts, &about, Some(bytes)),
					None => self.create(&about, &media_type, bytes),
				};
				Self::respond(&file?)
			}
			_ => Err(DriveRefusal::INVALID),
		}
	}

	/// By <https://developers.google.com/workspace/drive/api/guides/push>.
	fn watch(&mut self, parts: &RequestParts, asked: &Json) -> Answered {
		Self::first(parts)?;
		let text = |field: &str| {
			asked[field]
				.as_str()
				.map(str::to_string)
				.ok_or(DriveRefusal::INVALID)
		};
		let id = text("id")?;
		if parts.get_param("pageToken").is_none()
			|| text("type")? != "web_hook"
			|| !text("address")?.starts_with("https://")
		{
			return Err(DriveRefusal::INVALID);
		}
		if self.channels.iter().any(|[open, ..]| open == &id) {
			return Err(DriveRefusal(
				400,
				"global",
				"channelIdNotUnique",
				"Channel id not unique",
			));
		}
		let resource = "o3hgv1538sdjfh".to_string();
		let expiration = text("expiration")?;
		self.channels.push([
			id.clone(),
			resource.clone(),
			text("address")?,
			text("token")?,
		]);
		Self::respond(&json!({
			"kind": "api#channel",
			"id": id,
			"resourceId": resource,
			"resourceUri": "https://www.googleapis.com/drive/v3/changes",
			"expiration": expiration,
		}))
	}

	fn answer(&mut self, parts: &RequestParts, body: &[u8]) -> Answered {
		let path = parts.url().path().clone();
		let path = path.iter().map(|part| part.as_str()).collect::<Vec<_>>();
		let json = || {
			serde_json::from_slice::<Json>(body)
				.map_err(|_| DriveRefusal::INVALID)
		};
		match (parts.method(), path.as_slice()) {
			(_, ["upload", "drive", "v3", "files"]) => {
				self.upload(parts, body, None)
			}
			(HttpMethod::Patch, ["upload", "drive", "v3", "files", id]) => {
				self.upload(parts, body, Some(id))
			}
			(HttpMethod::Get, ["oauth2", "v2", "userinfo"]) => Self::respond(
				&json!({"id": "1100", "email": "ann@example.com"}),
			),
			(HttpMethod::Get, ["drive", "v3", "files", "generateIds"]) => {
				let count = parts.get_param("count").unwrap_or("10");
				let count = count.parse::<u64>().unwrap();
				let ids = (0..count)
					.map(|_| {
						self.made += 1;
						format!("reserved-{}", self.made)
					})
					.collect::<Vec<_>>();
				self.reserved.extend(ids.clone());
				Self::respond(&json!({ "ids": ids, "space": "drive" }))
			}
			(HttpMethod::Get, ["drive", "v3", "files"]) => self.list(parts),
			(HttpMethod::Post, ["drive", "v3", "files"]) => {
				let file = self.create(&json()?, "text/plain", Vec::new())?;
				Self::respond(&file)
			}
			(HttpMethod::Get, ["drive", "v3", "files", id, "export"]) => {
				let file = self.file(id)?;
				if file.mime_type != GoogleDriveMock::DOCUMENT {
					return Err(DriveRefusal::NO_EXPORT);
				}
				let format = parts.get_param("mimeType").unwrap_or_default();
				if !GoogleDriveMock::EXPORTS.contains(&format) {
					return Err(DriveRefusal::INVALID);
				}
				Ok(Response::ok_text("Sowed the peas")
					.with_header("content-type", format))
			}
			(HttpMethod::Get, ["drive", "v3", "files", id]) => {
				let file = self.file(id)?.clone();
				if parts.get_param("alt") != Some("media") {
					return Self::respond(&self.json(&file)).map(|answer| {
						answer.with_header(
							"date",
							&Timestamp::now().format_rfc2822(),
						)
					});
				}
				let bytes = file.bytes.ok_or(DriveRefusal::NO_BYTES)?;
				Ok(Response::ok_body(
					bytes,
					MediaType::from_content_type(&file.mime_type),
				))
			}
			(HttpMethod::Patch, ["drive", "v3", "files", id]) => {
				let file = self.update(id, parts, &json()?, None)?;
				Self::respond(&file)
			}
			(HttpMethod::Get, ["drive", "v3", "changes", "startPageToken"]) => {
				let token = self.changes.len().to_string();
				Self::respond(&json!({ "startPageToken": token }))
			}
			(HttpMethod::Get, ["drive", "v3", "changes"]) => {
				self.changes(parts)
			}
			(HttpMethod::Post, ["drive", "v3", "changes", "watch"]) => {
				self.watch(parts, &json()?)
			}
			(HttpMethod::Post, ["drive", "v3", "channels", "stop"]) => {
				let asked = json()?;
				let open = self.channels.len();
				self.channels.retain(|[id, resource, ..]| {
					asked["id"] != *id || asked["resourceId"] != *resource
				});
				match self.channels.len() < open {
					true => Ok(Response::from_status(StatusCode::NO_CONTENT)),
					false => Err(DriveRefusal::NOT_FOUND),
				}
			}
			_ => Err(DriveRefusal::NOT_FOUND),
		}
	}
}

impl VendorMock for GoogleDriveMock {
	fn install(&self, app: &mut App) { app.add_plugins(GooglePlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let is_known = parts
				.headers
				.first_raw("authorization")
				.is_some_and(|sent| sent.contains(MockTransport::CREDENTIAL));
			if !is_known {
				return this
					.refuse(
						&Request::from_parts(parts, body),
						MockRefusal::LapsedToken,
					)
					.unwrap()
					.xok();
			}
			let body = body.into_bytes().await?;
			let answer = this.state().answer(&parts, &body);
			answer.unwrap_or_else(|refusal| refusal.respond()).xok()
		})
	}

	/// By <https://developers.google.com/workspace/drive/api/guides/handle-errors>,
	/// which names no time to wait and no page token refused. A refused scope is
	/// as <https://github.com/googleapis/googleapis/blob/master/google/api/error_reason.proto>
	/// has it, the reason beside it assumed.
	fn refuse(
		&self,
		_request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		match refusal {
			MockRefusal::LapsedToken => {
				DriveRefusal(401, "global", "authError", "Invalid Credentials")
			}
			MockRefusal::RefusedScope => DriveRefusal(
				403,
				"global",
				"insufficientPermissions",
				"Request had insufficient authentication scopes.",
			),
			MockRefusal::Forbidden => DriveRefusal::NOT_OWNER,
			MockRefusal::Throttled { .. } => DriveRefusal(
				403,
				"usageLimits",
				"userRateLimitExceeded",
				"User Rate Limit Exceeded",
			),
			MockRefusal::QuotaSpent => DriveRefusal(
				403,
				"usageLimits",
				"dailyLimitExceeded",
				"Daily Limit Exceeded",
			),
			MockRefusal::NotFound => DriveRefusal::NOT_FOUND,
			MockRefusal::CursorExpired => return None,
			MockRefusal::Unavailable => {
				DriveRefusal(500, "global", "backendError", "Backend Error")
			}
		}
		.respond()
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut state = self.state();
		match event {
			MockEvent::Arrives { .. } => {
				let about = json!({"name": "New.txt", "parents": ["garden"]});
				state.create(&about, "text/plain", b"new".to_vec()).ok();
			}
			MockEvent::Changes { .. } => {
				state.file("notes").ok().unwrap().name = "Renamed.txt".into();
				state.changes.push("notes".into());
			}
			MockEvent::Vanishes { .. } => {
				let last = state.files.pop().unwrap();
				state.changes.push(last.id);
			}
		}
	}
}

/// Run `test` with the drive, its account and its tag declaring `tag` too.
async fn with_scene<Fut>(
	mock: &GoogleDriveMock,
	tag: &str,
	test: impl 'static + FnOnce(MockScene) -> Fut,
) where
	Fut: 'static + Future<Output = Result>,
{
	let scene = format!(
		r#"
<GoogleAccount bx:ref="office" name="office"
	client_id="1234.apps.googleusercontent.com" secret="OFFICE_GOOGLE"/>
<Router>
	<GoogleDrive account=$entity:office {tag}/>
</Router>
"#
	);
	MockTransport::new(mock.clone())
		.run(&scene, test)
		.await
		.unwrap();
}

fn text(text: &str) -> MediaBytes {
	MediaBytes::new(MediaType::Text, text.as_bytes().to_vec())
}

fn version(entry: &FileEntry) -> FileVersion {
	match &entry.kind {
		FileKind::File { version, .. } => version.clone(),
		kind => panic!("{kind:?}"),
	}
}

#[beet::test(timeout_ms = 120_000)]
async fn conforms() {
	with_scene(&GoogleDriveMock::new(), "", |scene| async move {
		let drive = scene.handle::<FileDrive>().await?;
		let ids = GoogleDriveMock::ids();
		FileDrive::run(drive, scene.mock.clone(), ids).await
	})
	.await;
}

#[beet::test(timeout_ms = 30_000)]
async fn its_feed_conforms() {
	let watch = r#"watch=["files"]"#;
	with_scene(&GoogleDriveMock::new(), watch, |scene| async move {
		let feed = scene.feed("files").await?;
		ChangeChecks::new(&scene.mock).feed(&feed).await
	})
	.await;
}

/// A file put in the trash is told of as gone, and a lock not at all.
#[beet::test(timeout_ms = 30_000)]
async fn tells_what_changes() {
	let watch = r#"watch=["files"]"#;
	with_scene(&GoogleDriveMock::new(), watch, |scene| async move {
		let feed = scene.feed("files").await?;
		feed.pass().await?.landed.xpect_eq(0);
		let drive = scene.handle::<FileDrive>().await?;
		let ids = GoogleDriveMock::ids();
		let lock = drive.lock(FileFolder::Id(ids.folder)).await?;
		feed.pass().await?.landed.xpect_eq(0);
		drive.trash(ids.file, None).await?;
		lock.release().await?;
		feed.pass().await?.landed.xpect_eq(1);
		OK
	})
	.await;
}

/// Its channel begins where changes are now, and ends with nothing kept of it.
#[beet::test]
async fn its_hook_conforms() {
	let mock = GoogleDriveMock::new();
	let open = mock.clone();
	with_scene(&mock, r#"watch=["files"]"#, |scene| async move {
		let hook = scene.hook().await?;
		hook.register(Url::parse("https://example.com/")?).await?;
		let channels = open.state().channels.clone();
		let [[id, resource, address, token]] = channels.as_slice() else {
			panic!("{channels:?}");
		};
		let good = Request::post(address.as_str())
			.with_header_raw("x-goog-channel-id", id)
			.with_header_raw("x-goog-channel-token", token)
			.with_header_raw("x-goog-resource-id", resource)
			.with_header_raw("x-goog-resource-state", "change")
			.with_header_raw("x-goog-message-number", "10");
		ChangeChecks::new(&scene.mock)
			.hook(&hook, MockDeliveries { good, old: None })
			.await?;
		hook.unregister().await?.xpect_true();
		open.state().channels.len().xpect_eq(0);
		OK
	})
	.await;
}

/// Another runtime holding `Garden`, by a link lapsing in two seconds.
fn held_by_another() -> GoogleDriveMock {
	let mock = GoogleDriveMock::new();
	{
		let mut state = mock.state();
		state
			.reserved
			.extend(["marker", "link1", "link2"].map(String::from));
		for (id, name, properties) in [
			("marker", ".beet-lock", json!({"next": "link1"})),
			(
				"link1",
				".beet-lock-link",
				json!({"next": "link2", "by": "another", "seconds": "2"}),
			),
		] {
			let about = json!({
				"id": id,
				"name": name,
				"parents": ["garden"],
				"properties": properties,
			});
			state.create(&about, "text/plain", Vec::new()).ok().unwrap();
		}
	}
	mock
}

/// What another runtime holds is waited for until it lapses by Drive's clock,
/// and what it left is put in the trash.
#[beet::test(timeout_ms = 30_000)]
async fn waits_for_another_runtime() {
	let mock = held_by_another();
	let held = mock.clone();
	with_scene(&mock, "", |scene| async move {
		let drive = scene.handle::<FileDrive>().await?;
		let ids = GoogleDriveMock::ids();
		let entry = drive.get(ids.file.clone()).await?.unwrap();
		let asked = Timestamp::now();
		drive
			.replace(ids.file, text("second"), Some(version(&entry)))
			.await?;
		(Timestamp::now().millis() - asked.millis() >= 1_000).xpect_true();
		let mut state = held.state();
		state.file("link1").ok().unwrap().is_trashed.xpect_true();
		state.file("link2").ok().unwrap().is_trashed.xpect_true();
		state.file("marker").ok().unwrap().is_trashed.xpect_false();
		let is_moved = state.file("marker").ok().unwrap().properties["next"]
			!= json!("link1");
		is_moved.xpect_true();
		// the marker is left to be seen, beside the two files of its name that
		// are none of the lock's
		state
			.files
			.iter()
			.filter(|file| DriveLock::is_name(&file.name) && !file.is_trashed)
			.count()
			.xpect_eq(3);
		OK
	})
	.await;
}

/// A link another account left stays, only its owner being allowed to put it
/// in the trash, and the folder is given up all the same.
#[beet::test(timeout_ms = 30_000)]
async fn gives_up_past_a_link_of_anothers() {
	let mock = held_by_another();
	mock.state().file("link1").ok().unwrap().is_anothers = true;
	let held = mock.clone();
	with_scene(&mock, "", |scene| async move {
		let drive = scene.handle::<FileDrive>().await?;
		let ids = GoogleDriveMock::ids();
		let lock = drive.lock(FileFolder::Id(ids.folder)).await?;
		lock.release().await?;
		let mut state = held.state();
		state.file("link1").ok().unwrap().is_trashed.xpect_false();
		state.file("link2").ok().unwrap().is_trashed.xpect_true();
		OK
	})
	.await;
}

/// A move sent again is refused as a parent added twice, and was made.
#[beet::test(timeout_ms = 30_000)]
async fn moves_where_the_reply_is_lost() {
	with_scene(&GoogleDriveMock::new(), "", |scene| async move {
		let drive = scene.handle::<FileDrive>().await?;
		let ids = GoogleDriveMock::ids();
		let beds = FileFolder::Id(FileId::parse("beds")?);
		// the move follows asking after the file and the marker
		scene.mock.fail_after(2, MockFault::LoseReply);
		let moved = drive
			.relocate(ids.file, beds.clone(), "Notes.txt".into())
			.await?;
		moved.parent.xpect_eq(Some(beds));
		OK
	})
	.await;
}

/// A file of a shared drive is found before the person ever opens it, and a
/// search that left a drive out is refused.
#[beet::test]
async fn searches_every_shared_drive() {
	let mock = GoogleDriveMock::new();
	{
		let mut state = mock.state();
		let time = state.tick();
		state.files.push(StoredFile {
			id: "minutes".into(),
			name: "Minutes.txt".into(),
			mime_type: "text/plain".into(),
			parent: Some("club".into()),
			bytes: Some(b"quorum".to_vec()),
			created: time.clone(),
			modified: time,
			is_unopened: true,
			..default()
		});
	}
	let seen = mock.clone();
	with_scene(&mock, "", |scene| async move {
		let drive = scene.handle::<FileDrive>().await?;
		let found = drive.search("quorum".into(), None).await?;
		found.items.len().xpect_eq(1);
		seen.state().is_incomplete = true;
		drive.search("quorum".into(), None).await.xpect_err();
		OK
	})
	.await;
}

/// More than Drive takes in one request is uploaded by a session.
#[beet::test(timeout_ms = 30_000)]
async fn uploads_what_is_large() {
	let mock = GoogleDriveMock::new();
	let seen = mock.clone();
	with_scene(&mock, "", |scene| async move {
		let drive = scene.handle::<FileDrive>().await?;
		let body = |byte: u8| {
			MediaBytes::new(MediaType::Bytes, vec![byte; 6 * 1024 * 1024])
		};
		let entry = drive
			.create(
				FileFolder::Root,
				"Large.bin".into(),
				body(1),
				CallToken::mint(),
			)
			.await?;
		seen.state().sessions.len().xpect_eq(1);
		let replaced = drive.replace(entry.id.clone(), body(2), None).await?;
		seen.state().sessions.len().xpect_eq(2);
		(version(&entry) != version(&replaced)).xpect_true();
		let read = drive.read(entry.id).await?;
		read.bytes().iter().all(|byte| *byte == 2).xpect_true();
		read.bytes().len().xpect_eq(6 * 1024 * 1024);
		OK
	})
	.await;
}
