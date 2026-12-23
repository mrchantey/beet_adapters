//! [`OneDriveMock`], a drive as Graph's documentation has it, and the suites run
//! over it.
//!
//! Each reply cites its page under <https://learn.microsoft.com/en-us/graph/>.
//! What no page says is marked `assumed`.
use super::link::*;
use super::upload::*;
use crate::graph::*;
use crate::graph_mock::*;
use crate::prelude::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;

/// One drive in memory.
#[derive(Clone)]
pub(super) struct OneDriveMock {
	state: Arc<Mutex<DriveState>>,
	/// Whether it is the library of a SharePoint site, else a personal drive.
	is_site: bool,
}

#[derive(Default)]
struct DriveState {
	is_site: bool,
	items: Vec<StoredItem>,
	/// Each item that changed, in order.
	changes: Vec<String>,
	sessions: Vec<UploadSession>,
	/// How many ids and versions were given.
	made: u64,
	subscriptions: GraphSubscriptions,
}

#[derive(Clone)]
struct StoredItem {
	id: String,
	name: String,
	/// None for the root alone.
	parent: Option<String>,
	kind: StoredKind,
	/// Another for each change of it, and of its bytes.
	version: u64,
	content: u64,
	created: Timestamp,
	is_trashed: bool,
}

#[derive(Clone)]
enum StoredKind {
	Folder,
	File { bytes: Vec<u8>, media_type: String },
	Notebook,
	Shortcut,
}

#[derive(Clone)]
struct UploadSession {
	place: Place,
	conflict: String,
	bytes: Vec<u8>,
	is_done: bool,
}

/// What a path names: an item, or a name that is free in a folder.
#[derive(Debug, Clone)]
enum Place {
	Item(String),
	Free { parent: String, name: String },
}

/// What a request is answered with.
enum Told {
	Json(u16, Json),
	Bytes(Vec<u8>),
	Nothing(u16),
}

type Answered = Result<Told, GraphRefusal>;

/// The codes of <https://learn.microsoft.com/en-us/onedrive/developer/rest-api/concepts/errors>.
const MISSING: GraphRefusal =
	GraphRefusal::new(404, "itemNotFound", "The resource could not be found.");
const TAKEN: GraphRefusal = GraphRefusal::new(
	409,
	"nameAlreadyExists",
	"The specified item name already exists.",
);
const MOVED: GraphRefusal = GraphRefusal::new(
	412,
	"resourceModified",
	"The resource being updated has changed since the caller last read it.",
);
const RANGE: GraphRefusal = GraphRefusal::new(
	416,
	"invalidRange",
	"Uploaded fragment overlaps with existing data.",
);

impl OneDriveMock {
	const GRAPH: &'static str = "https://graph.microsoft.com/v1.0";
	/// By the example of `api/subscriptions-socketio`.
	pub const SOCKET: &'static str = "https://f3hb0mpua.svc.ms/zbaehwg/callback?snthgk=1ff3-2345672zz831837523";
	/// By the example of `api/driveitem-createuploadsession`.
	const UPLOADS: &'static str = "https://sn3302.up.1drv.com/up";
	const ADDRESS: &'static str = "https://contoso.sharepoint.com/sites/garden";
	/// By the example of `api/site-getbypath`.
	const SITE: &'static str = "contoso.sharepoint.com,2C712604-1370-44E7-A1F5-426573FDA80A,2D2244C3-251A-49EA-93A8-39E1C3A060FE";
	const DRIVE: &'static str = "b!t18F8ybsHUq1z3LTz8xvZqP8zaSWjkFNhsME";
	/// The most on a page, however many more are asked for.
	const PAGE: usize = 2;

	/// `Garden`, holding a folder, files, a notebook and a shortcut, beside a
	/// file in the recycle bin.
	pub fn new(is_site: bool) -> Self {
		let mut state = DriveState {
			is_site,
			..default()
		};
		let mut add =
			|id: &str, parent: Option<&str>, name: &str, kind: StoredKind| {
				state.made += 1;
				state.items.push(StoredItem {
					id: id.into(),
					name: name.into(),
					parent: parent.map(str::to_string),
					kind,
					version: state.made,
					content: state.made,
					created: Timestamp::parse_rfc3339("2026-05-01T09:00:00Z")
						.unwrap(),
					is_trashed: false,
				});
			};
		let garden = Some("G!2");
		let text = |text: &str| StoredKind::File {
			bytes: text.as_bytes().to_vec(),
			media_type: "text/plain".into(),
		};
		add("R!1", None, "root", StoredKind::Folder);
		add("G!2", Some("R!1"), "Garden", StoredKind::Folder);
		add("B!3", garden, "Beds", StoredKind::Folder);
		add("N!4", garden, "Notes.txt", text("Sow the harvest peas"));
		add("P!5", garden, "Plan #1.txt", text("harvest first"));
		add("D!6", garden, "Diary", StoredKind::Notebook);
		add("S!7", garden, "To the shed", StoredKind::Shortcut);
		add("O!8", garden, "Old.txt", text("harvest of last year"));
		add("1!9", Some("B!3"), "One.txt", text("harvest one"));
		add("2!10", Some("B!3"), "Two.txt", text("harvest two"));
		add("3!11", Some("B!3"), "Three.txt", text("harvest three"));
		state
			.items
			.iter_mut()
			.find(|item| item.id == "O!8")
			.unwrap()
			.is_trashed = true;
		// no name in a library holds a `#`
		if is_site {
			state
				.items
				.iter_mut()
				.find(|item| item.id == "P!5")
				.unwrap()
				.name = "Plan 1.txt".into();
		}
		Self {
			state: Arc::new(Mutex::new(state)),
			is_site,
		}
	}

	fn ids() -> FileMockIds {
		let id = |id: &str| FileId::parse(id).unwrap();
		let ids = |ids: &[&str]| ids.iter().map(|one| id(one)).collect();
		FileMockIds {
			folder: id("G!2"),
			name: "Garden".into(),
			items: ids(&["B!3", "N!4", "P!5", "D!6", "S!7"]),
			file: id("N!4"),
			bytes: Bytes::from_static(b"Sow the harvest peas"),
			trashed: id("O!8"),
			document: None,
			twins: None,
			text: "harvest".into(),
			found: ids(&["N!4", "P!5", "1!9", "2!10", "3!11"]),
		}
	}

	fn state(&self) -> std::sync::MutexGuard<'_, DriveState> {
		self.state.lock().unwrap()
	}

	/// A link asked over this alone, with no scene.
	pub fn link(&self) -> DriveLink {
		let api = ApiClient::new(
			OneDrive::ID,
			Url::parse(Self::GRAPH).unwrap(),
			Arc::new(NoAuth),
			MicrosoftReader,
		)
		.with_transport(MockTransport::new(self.clone()).transport())
		.with_header("authorization", MockTransport::CREDENTIAL);
		let site = self.is_site.then_some(Self::ADDRESS);
		DriveLink::new(GraphApi { api }, site).unwrap()
	}
}

impl DriveState {
	/// `onedrive-addressing-driveitems`, "OneDrive reserved characters".
	fn is_name(&self, name: &str) -> bool {
		let reserved: &[char] = match self.is_site {
			true => &['/', '\\', '*', '<', '>', '?', ':', '|', '#', '%'],
			false => &['/', '\\', '*', '<', '>', '?', ':', '|'],
		};
		!name.is_empty()
			&& !name.contains(reserved)
			&& !name.starts_with('~')
			&& !name.ends_with('.')
	}

	fn is_gone(&self, item: &StoredItem) -> bool {
		item.is_trashed
			|| item.parent.as_ref().is_some_and(|parent| {
				self.items
					.iter()
					.find(|item| &item.id == parent)
					.is_none_or(|parent| self.is_gone(parent))
			})
	}

	/// The item of an id that is not in the recycle bin.
	fn item(&self, id: &str) -> Result<&StoredItem, GraphRefusal> {
		let id = match id {
			"root" => "R!1",
			id => id,
		};
		self.items
			.iter()
			.find(|item| item.id == id && !self.is_gone(item))
			.ok_or(MISSING)
	}

	fn child(&self, parent: &str, name: &str) -> Option<&StoredItem> {
		self.items.iter().find(|item| {
			item.parent.as_deref() == Some(parent)
				&& !self.is_gone(item)
				&& item.name.to_lowercase() == name.to_lowercase()
		})
	}

	fn tags(&self, item: &StoredItem) -> (String, String) {
		let (version, content) = (item.version, item.content);
		match self.is_site {
			true => (
				format!(
					"\"{{153FA47D-18C9-4179-BE08-{}}},{version}\"",
					item.id
				),
				format!(
					"\"c:{{153FA47D-18C9-4179-BE08-{}}},{content}\"",
					item.id
				),
			),
			// base64, which may hold a slash
			false => (
				format!("aRUFENjg2/Q{version}=="),
				format!("aYzpFQUQ2/D{content}=="),
			),
		}
	}

	/// `resources/driveitem`, and what of it a search and a delta query leave
	/// out in part.
	fn json(&self, item: &StoredItem, is_whole: bool) -> Json {
		let (tag, content) = self.tags(item);
		let time = item.created.format_iso8601_secs();
		let mut json = json!({
			"id": item.id,
			"name": item.name,
			"eTag": tag,
			"createdDateTime": time,
			"lastModifiedDateTime": time,
			"webUrl": format!("https://onedrive.example.com/?id={}", item.id),
			"parentReference": {"driveId": OneDriveMock::DRIVE},
			"size": 0,
		});
		if let Some(parent) = &item.parent {
			json["parentReference"]["id"] = parent.as_str().into();
		} else {
			json["root"] = json!({});
		}
		match &item.kind {
			StoredKind::Folder => {
				json["folder"] = json!({"childCount": 0});
				if !self.is_site {
					json["cTag"] = content.into();
				}
			}
			StoredKind::File { bytes, media_type } => {
				json["size"] = bytes.len().into();
				json["file"] = json!({"mimeType": media_type});
				if is_whole || !self.is_site {
					json["cTag"] = content.into();
				}
			}
			StoredKind::Notebook => {
				json["package"] = json!({"type": "oneNote"});
			}
			StoredKind::Shortcut => {
				json["remoteItem"] =
					json!({"id": "F!77", "folder": {"childCount": 1}});
			}
		}
		json
	}

	fn whole(&self, id: &str) -> Answered {
		Ok(Told::Json(200, self.json(self.item(id)?, true)))
	}

	/// The place `path` names within the drive, and what follows it
	/// (`onedrive-addressing-driveitems`).
	fn place<'a, 'b>(
		&self,
		path: &'a [&'b str],
	) -> Result<(Place, &'a [&'b str]), GraphRefusal> {
		let (id, rest) = match path {
			["root", rest @ ..] => ("root", rest),
			["root:", rest @ ..] => ("root:", rest),
			["items", id, rest @ ..] => (*id, rest),
			_ => return Err(GraphRefusal::INVALID),
		};
		let Some(parent) = id.strip_suffix(':') else {
			return Ok((Place::Item(self.item(id)?.id.clone()), rest));
		};
		let parent = self.item(parent)?.id.clone();
		let [name, rest @ ..] = rest else {
			return Err(GraphRefusal::INVALID);
		};
		// a colon ends the name where more follows
		let name = match (rest.is_empty(), name.strip_suffix(':')) {
			(true, None) => *name,
			(false, Some(name)) => name,
			_ => return Err(GraphRefusal::INVALID),
		};
		if !self.is_name(name) {
			return Err(GraphRefusal::INVALID);
		}
		let place = match self.child(&parent, name) {
			Some(item) => Place::Item(item.id.clone()),
			None => Place::Free {
				parent,
				name: name.into(),
			},
		};
		Ok((place, rest))
	}

	/// Whether `tag` is still one of the item's
	/// (`api/driveitem-update`, "the eTag (or cTag) provided"). That a `PUT` of
	/// content heeds it is assumed.
	fn meets(&self, id: &str, tag: Option<&str>) -> Result<(), GraphRefusal> {
		let (own, content) = self.tags(self.item(id)?);
		match tag.is_none_or(|tag| tag == own || tag == content) {
			true => Ok(()),
			false => Err(MOVED),
		}
	}

	fn add(&mut self, parent: &str, name: &str, kind: StoredKind) -> String {
		self.made += 1;
		let id = format!("M!{}", self.made + 100);
		self.items.push(StoredItem {
			id: id.clone(),
			name: name.into(),
			parent: Some(parent.into()),
			kind,
			version: self.made,
			content: self.made,
			created: Timestamp::now(),
			is_trashed: false,
		});
		self.changes.push(id.clone());
		id
	}

	fn change(
		&mut self,
		id: &str,
		change: impl FnOnce(&mut StoredItem, u64),
	) -> Answered {
		let id = self.item(id)?.id.clone();
		self.made += 1;
		let made = self.made;
		let item = self.items.iter_mut().find(|item| item.id == id).unwrap();
		item.version = made;
		change(item, made);
		self.changes.push(id.clone());
		self.whole(&id)
	}

	/// `api/driveitem-put-content`, and a session at its end. The default of a
	/// conflict is by `resources/driveitem`, "The default for PUT is replace".
	fn put(
		&mut self,
		place: Place,
		conflict: &str,
		if_match: Option<&str>,
		bytes: Vec<u8>,
		media_type: &str,
	) -> Answered {
		match (place, conflict) {
			(Place::Free { parent, name }, _) => {
				let media_type = media_type.to_string();
				let id = self.add(&parent, &name, StoredKind::File {
					bytes,
					media_type,
				});
				let made = self.json(self.item(&id)?, true);
				Ok(Told::Json(201, made))
			}
			(Place::Item(_), "fail") => Err(TAKEN),
			(Place::Item(id), "replace") => {
				self.meets(&id, if_match)?;
				if !matches!(self.item(&id)?.kind, StoredKind::File { .. }) {
					return Err(GraphRefusal::INVALID);
				}
				let written = bytes;
				self.change(&id, |item, made| {
					if let StoredKind::File { bytes, .. } = &mut item.kind {
						*bytes = written;
					}
					item.content = made;
				})
			}
			_ => Err(GraphRefusal::INVALID),
		}
	}

	/// The bytes sent to a session
	/// (`api/driveitem-createuploadsession`, "Upload bytes").
	fn upload(&mut self, parts: &RequestParts, body: &[u8]) -> Answered {
		const PART: usize = 320 * 1024;
		const MOST: usize = 60 * 1024 * 1024;
		// "it might result in an HTTP 401 Unauthorized response"
		if parts.headers.first_raw("authorization").is_some() {
			return Err(GraphRefusal::new(
				401,
				"unauthenticated",
				"The caller is not authenticated.",
			));
		}
		let index = parts.url().path()[1].parse::<usize>().unwrap();
		let session = self
			.sessions
			.get(index)
			.filter(|session| !session.is_done)
			.cloned()
			.ok_or(MISSING)?;
		let range = parts.headers.first_raw("content-range").unwrap();
		let (range, length) = range
			.strip_prefix("bytes ")
			.unwrap()
			.split_once('/')
			.unwrap();
		let (start, end) = range.split_once('-').unwrap();
		let number = |text: &str| text.parse::<usize>().unwrap();
		let (start, end) = (number(start), number(end) + 1);
		let length = number(length);
		if start != session.bytes.len() {
			return Err(RANGE);
		}
		let is_last = end == length;
		if end - start != body.len()
			|| body.is_empty()
			|| body.len() >= MOST
			|| (!is_last && body.len() % PART != 0)
		{
			return Err(GraphRefusal::INVALID);
		}
		self.sessions[index].bytes.extend(body);
		if !is_last {
			return Ok(Told::Json(
				202,
				json!({
					"expirationDateTime": "2027-01-29T09:21:55.523Z",
					"nextExpectedRanges": [format!("{end}-")],
				}),
			));
		}
		// a name may have been taken since
		let place = match session.place {
			Place::Free { parent, name } => match self.child(&parent, &name) {
				Some(item) => Place::Item(item.id.clone()),
				None => Place::Free { parent, name },
			},
			place => place,
		};
		self.sessions[index].is_done = true;
		let bytes = core::mem::take(&mut self.sessions[index].bytes);
		self.put(
			place,
			&session.conflict,
			None,
			bytes,
			"application/octet-stream",
		)
	}

	/// A page of `values`, the next by a link that holds everything asked.
	fn page(
		&self,
		parts: &RequestParts,
		values: Vec<Json>,
	) -> Result<(Json, usize), GraphRefusal> {
		let first = parts.get_param("$skiptoken").unwrap_or("0");
		let first =
			first.parse::<usize>().map_err(|_| GraphRefusal::INVALID)?;
		let last = (first + OneDriveMock::PAGE).min(values.len());
		let mut page = json!({
			"value": values.iter().skip(first).take(OneDriveMock::PAGE)
				.collect::<Vec<_>>(),
		});
		if last < values.len() {
			let mut url = parts.url().clone();
			url.params_mut().remove("$skiptoken");
			page["@odata.nextLink"] = url
				.with_param("$skiptoken", &last.to_string())
				.to_string()
				.into();
		}
		Ok((page, last))
	}

	/// `api/driveitem-delta`: all there is with no token, nothing by `latest`,
	/// else each item that changed since once, as it is now.
	fn delta(&self, parts: &RequestParts) -> Answered {
		let link = |token: usize| {
			let mut url = parts.url().clone();
			url.params_mut().remove("$skiptoken");
			url.params_mut().remove("token");
			url.with_param("token", &format!("Mzs{token}")).to_string()
		};
		let now = self.changes.len();
		let tell = |id: &String| {
			let item = self.items.iter().find(|item| &item.id == id).unwrap();
			let mut json = self.json(item, false);
			if self.is_gone(item) {
				json["deleted"] = json!({"state": "deleted"});
				// "Delete", of each kind of drive under "Remarks"
				let omitted = match self.is_site {
					true => ["cTag", "name"],
					false => ["cTag", "size"],
				};
				for field in omitted {
					json.as_object_mut().unwrap().remove(field);
				}
			}
			json
		};
		let told = match parts.get_param("token") {
			Some("latest") => Vec::new(),
			None => self
				.items
				.iter()
				.filter(|item| !self.is_gone(item))
				.map(|item| tell(&item.id))
				.collect(),
			Some(token) => {
				let since = token
					.strip_prefix("Mzs")
					.and_then(|token| token.parse::<usize>().ok())
					.ok_or(GraphRefusal::INVALID)?;
				let changed = &self.changes[since..];
				let mut told = changed
					.iter()
					.enumerate()
					.filter(|(index, id)| !changed[index + 1..].contains(id))
					.map(|(_, id)| tell(id))
					.collect::<Vec<_>>();
				// "the parent items in the hierarchy", unless told not to
				let is_alone =
					parts.headers.first_raw("deltaexcludeparent").is_some();
				if !told.is_empty() {
					told.push(tell(&"R!1".into()));
					if !is_alone {
						told.push(tell(&"G!2".into()));
					}
				}
				told
			}
		};
		let (mut page, _) = self.page(parts, told)?;
		if page["@odata.nextLink"].is_null() {
			page["@odata.deltaLink"] = link(now).into();
		}
		Ok(Told::Json(200, page))
	}

	/// `api/driveitem-search`, by whole words of a name or what is in it.
	fn search(&self, parts: &RequestParts, call: &str) -> Answered {
		let text = call
			.strip_prefix("search(q='")
			.and_then(|call| call.strip_suffix("')"))
			.ok_or(GraphRefusal::INVALID)?
			.replace("''", "'")
			.to_lowercase();
		let found = self
			.items
			.iter()
			.filter(|item| !self.is_gone(item))
			.filter(|item| {
				let held = match &item.kind {
					StoredKind::File { bytes, .. } => {
						String::from_utf8_lossy(bytes).to_lowercase()
					}
					_ => String::new(),
				};
				item.name.to_lowercase().contains(&text) || held.contains(&text)
			})
			.map(|item| self.json(item, false))
			.collect();
		Ok(Told::Json(200, self.page(parts, found)?.0))
	}

	fn answer(&mut self, parts: &RequestParts, body: &[u8]) -> Answered {
		if parts.url().host() == Some("sn3302.up.1drv.com") {
			return self.upload(parts, body);
		}
		let path = parts.url().path().clone();
		let path = path.iter().map(SmolStr::as_str).collect::<Vec<_>>();
		let ["v1.0", path @ ..] = path.as_slice() else {
			return Err(MISSING);
		};
		if let Some(answer) =
			self.subscriptions.reply(*parts.method(), path, body)
		{
			return answer.map(|(status, json)| match json.is_null() {
				true => Told::Nothing(status),
				false => Told::Json(status, json),
			});
		}
		let is_get = *parts.method() == HttpMethod::Get;
		match path {
			["me"] if is_get => Ok(Told::Json(
				200,
				json!({"id": "1", "userPrincipalName": "ann@example.com"}),
			)),
			// api/site-getbypath
			["sites", "contoso.sharepoint.com:", "sites", "garden"]
				if is_get && self.is_site =>
			{
				Ok(Told::Json(200, json!({"id": OneDriveMock::SITE})))
			}
			["sites", OneDriveMock::SITE, "drive"]
				if is_get && self.is_site =>
			{
				Ok(Told::Json(200, json!({"id": OneDriveMock::DRIVE})))
			}
			["drives", OneDriveMock::DRIVE, rest @ ..] if self.is_site => {
				self.drive(parts, rest, body)
			}
			["me", "drive", rest @ ..] if !self.is_site => {
				self.drive(parts, rest, body)
			}
			_ => Err(MISSING),
		}
	}

	fn drive(
		&mut self,
		parts: &RequestParts,
		path: &[&str],
		body: &[u8],
	) -> Answered {
		if path.is_empty() {
			return Ok(Told::Json(200, json!({"id": OneDriveMock::DRIVE})));
		}
		let json = || {
			serde_json::from_slice::<Json>(body)
				.map_err(|_| GraphRefusal::INVALID)
		};
		let conflict = parts.get_param(DriveUploads::CONFLICT);
		let if_match = parts.headers.first_raw("if-match");
		let (place, rest) = self.place(path)?;
		// 1. what may be put where nothing is
		match (parts.method(), rest) {
			(HttpMethod::Put, ["content"]) => {
				if body.len() > 250_000_000 {
					return Err(GraphRefusal::INVALID);
				}
				let media_type =
					parts.headers.first_raw("content-type").unwrap();
				return self.put(
					place,
					conflict.unwrap_or("replace"),
					if_match,
					body.to_vec(),
					media_type,
				);
			}
			// api/driveitem-createuploadsession
			(HttpMethod::Post, ["createUploadSession"]) => {
				if let Place::Item(id) = &place {
					self.meets(id, if_match)?;
				}
				self.sessions.push(UploadSession {
					place,
					conflict: json()?["item"][DriveUploads::CONFLICT]
						.as_str()
						.unwrap_or("fail")
						.into(),
					bytes: Vec::new(),
					is_done: false,
				});
				let index = self.sessions.len() - 1;
				return Ok(Told::Json(
					200,
					json!({
						"uploadUrl": format!("{}/{index}", OneDriveMock::UPLOADS),
						"expirationDateTime": "2027-01-29T09:21:55.523Z",
					}),
				));
			}
			_ => {}
		}
		// 2. what is of an item
		let Place::Item(id) = place else {
			return Err(MISSING);
		};
		match (parts.method(), rest) {
			(HttpMethod::Get, []) => self.whole(&id),
			(HttpMethod::Get, ["children"]) => {
				let held = self
					.items
					.iter()
					.filter(|item| {
						item.parent.as_ref() == Some(&id) && !self.is_gone(item)
					})
					.map(|item| self.json(item, true))
					.collect();
				Ok(Told::Json(200, self.page(parts, held)?.0))
			}
			// api/driveitem-post-children
			(HttpMethod::Post, ["children"]) => {
				let asked = json()?;
				let name = asked["name"].as_str().unwrap_or_default();
				if !self.is_name(name) || !asked["folder"].is_object() {
					return Err(GraphRefusal::INVALID);
				}
				if self.child(&id, name).is_some() {
					// "rename" is what its example asks for
					return match asked[DriveUploads::CONFLICT].as_str() {
						Some("fail") => Err(TAKEN),
						_ => Err(GraphRefusal::INVALID),
					};
				}
				let made = self.add(&id, name, StoredKind::Folder);
				let made = self.json(self.item(&made)?, true);
				Ok(Told::Json(201, made))
			}
			// the bytes, as where the 302 leads has them, which need not say
			// what they are
			(HttpMethod::Get, ["content"]) => match &self.item(&id)?.kind {
				StoredKind::File { bytes, .. } => {
					Ok(Told::Bytes(bytes.clone()))
				}
				_ => Err(GraphRefusal::INVALID),
			},
			(HttpMethod::Patch, []) => self.patch(&id, conflict, &json()?),
			// api/driveitem-delete
			(HttpMethod::Delete, []) => {
				self.meets(&id, if_match)?;
				let inside = self
					.items
					.iter()
					.filter(|item| self.is_within(item, &id))
					.map(|item| item.id.clone())
					.collect::<Vec<_>>();
				self.made += 1;
				let made = self.made;
				for item in &mut self.items {
					if item.id == id {
						item.is_trashed = true;
						item.version = made;
					}
				}
				self.changes.push(id);
				self.changes.extend(inside);
				Ok(Told::Nothing(204))
			}
			(HttpMethod::Get, ["delta"]) if id == "R!1" => self.delta(parts),
			(HttpMethod::Get, [call])
				if id == "R!1" && call.starts_with("search(") =>
			{
				self.search(parts, call)
			}
			(HttpMethod::Get, ["subscriptions", "socketIo"]) if id == "R!1" => {
				Ok(Told::Json(
					200,
					json!({
						"id": "opaqueId-fj3hd7yf283jfk193726nvc2w3i2diemdu8",
						"notificationUrl": OneDriveMock::SOCKET,
					}),
				))
			}
			_ => Err(GraphRefusal::INVALID),
		}
	}

	fn is_within(&self, item: &StoredItem, folder: &str) -> bool {
		item.parent.as_ref().is_some_and(|parent| {
			parent == folder
				|| self
					.items
					.iter()
					.find(|item| &item.id == parent)
					.is_some_and(|parent| self.is_within(parent, folder))
		})
	}

	/// `api/driveitem-update` and `api/driveitem-move`. A name taken is written
	/// over unless it is said to fail, assumed.
	fn patch(
		&mut self,
		id: &str,
		conflict: Option<&str>,
		asked: &Json,
	) -> Answered {
		let name = asked["name"].as_str().ok_or(GraphRefusal::INVALID)?;
		let into = asked["parentReference"]["id"]
			.as_str()
			.ok_or(GraphRefusal::INVALID)?;
		// "your app can't use the "id:" "root" syntax"
		if into == "root" || !self.is_name(name) {
			return Err(GraphRefusal::INVALID);
		}
		let into = self.item(into)?.id.clone();
		if self.child(&into, name).is_some_and(|there| there.id != id) {
			return match conflict {
				Some("fail") => Err(TAKEN),
				_ => panic!("`{name}` would be written over"),
			};
		}
		self.change(id, |item, _| {
			item.name = name.into();
			item.parent = Some(into);
		})
	}
}

impl VendorMock for OneDriveMock {
	fn install(&self, app: &mut App) { app.add_plugins(MicrosoftPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			let is_known = parts
				.headers
				.first_raw("authorization")
				.is_some_and(|sent| sent.contains(MockTransport::CREDENTIAL))
				|| parts.url().host() == Some("sn3302.up.1drv.com");
			if !is_known {
				return this
					.refuse(
						&Request::from_parts(parts, body.into()),
						MockRefusal::LapsedToken,
					)
					.unwrap()
					.xok();
			}
			match this.state().answer(&parts, &body) {
				Ok(Told::Json(status, json)) => Response::with_json(&json)?
					.with_status(StatusCode::new(status))
					.xok(),
				Ok(Told::Bytes(bytes)) => {
					Response::ok_body(bytes, MediaType::Bytes).xok()
				}
				Ok(Told::Nothing(status)) => {
					Response::from_status(StatusCode::new(status)).xok()
				}
				Err(refusal) => refusal.respond().xok(),
			}
		})
	}

	/// By <https://learn.microsoft.com/en-us/onedrive/developer/rest-api/concepts/errors>,
	/// and what it leaves out as any of Graph's.
	fn refuse(
		&self,
		request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		match refusal {
			MockRefusal::RefusedScope | MockRefusal::Forbidden => {
				GraphRefusal::new(
					403,
					"accessDenied",
					"The caller doesn't have permission to perform the action.",
				)
				.respond()
				.xsome()
			}
			MockRefusal::NotFound => MISSING.respond().xsome(),
			MockRefusal::Throttled { wait } => GraphRefusal::new(
				429,
				"activityLimitReached",
				"The app or user has been throttled.",
			)
			.respond()
			.with_header("Retry-After", &wait.as_secs().to_string())
			.xsome(),
			MockRefusal::QuotaSpent => GraphRefusal::new(
				507,
				"quotaLimitReached",
				"The user has reached their quota limit.",
			)
			.respond()
			.xsome(),
			// api/driveitem-delta, "an HTTP 410 Gone error"
			MockRefusal::CursorExpired => {
				GraphRefusal::answer(request, refusal).map(|_| {
					GraphRefusal::new(
						410,
						"resyncChangesApplyDifferences",
						"Resync required.",
					)
					.respond()
				})
			}
			refusal => GraphRefusal::answer(request, refusal),
		}
	}

	fn happen(&self, event: MockEvent) {
		let mut state = self.state();
		match event {
			MockEvent::Arrives { .. } => {
				let name = format!("New {}.txt", state.made);
				state.add("G!2", &name, StoredKind::File {
					bytes: b"new".to_vec(),
					media_type: "text/plain".into(),
				});
			}
			MockEvent::Changes { .. } => {
				state
					.change("N!4", |item, _| item.name = "Renamed.txt".into())
					.ok()
					.unwrap();
			}
			MockEvent::Vanishes { .. } => {
				let last = state.items.last_mut().unwrap();
				last.is_trashed = true;
				let id = last.id.clone();
				state.changes.push(id);
			}
		}
	}
}

/// Run `test` with the drive, its account and its tag declaring `tag` too.
pub(super) async fn with_scene<Fut>(
	mock: &OneDriveMock,
	tag: &str,
	test: impl 'static + FnOnce(MockScene) -> Fut,
) where
	Fut: 'static + Future<Output = Result>,
{
	let site = match mock.is_site {
		true => format!(r#"site="{}""#, OneDriveMock::ADDRESS),
		false => String::new(),
	};
	let scene = format!(
		r#"
<MicrosoftAccount bx:ref="office" name="office"
	client_id="00001111-aaaa-2222-bbbb-3333cccc4444"
	secret="OFFICE_MICROSOFT"/>
<Router>
	<OneDrive account=$entity:office {site} {tag}/>
</Router>
"#
	);
	MockTransport::new(mock.clone())
		.run(&scene, test)
		.await
		.unwrap();
}

async fn conforms_as(is_site: bool) {
	with_scene(&OneDriveMock::new(is_site), "", |scene| async move {
		let drive = scene.handle::<FileDrive>().await?;
		let ids = OneDriveMock::ids();
		FileDrive::run(drive, scene.mock.clone(), ids).await
	})
	.await;
}

#[beet::test(timeout_ms = 120_000)]
async fn conforms() { conforms_as(false).await; }

#[beet::test(timeout_ms = 120_000)]
async fn a_site_conforms() { conforms_as(true).await; }

#[beet::test(timeout_ms = 30_000)]
async fn its_feed_conforms() {
	for is_site in [false, true] {
		let mock = OneDriveMock::new(is_site);
		with_scene(&mock, r#"watch=["files"]"#, |scene| async move {
			let feed = scene.feed("files").await?;
			ChangeChecks::new(&scene.mock).feed(&feed).await
		})
		.await;
	}
}

/// One moved is told once, as what it is now, and a folder put in the recycle
/// bin with all it holds. The folders above are not told.
#[beet::test(timeout_ms = 30_000)]
async fn tells_what_changes() {
	let mock = OneDriveMock::new(true);
	with_scene(&mock, r#"watch=["files"]"#, |scene| async move {
		let feed = scene.feed("files").await?;
		feed.pass().await?.landed.xpect_eq(0);
		let drive = scene.handle::<FileDrive>().await?;
		let ids = OneDriveMock::ids();
		for name in ["One.txt", "Another.txt"] {
			drive
				.relocate(ids.file.clone(), FileFolder::Root, name.into())
				.await?;
		}
		feed.pass().await?.landed.xpect_eq(1);
		// `Beds` and the three files in it
		drive.trash(FileId::parse("B!3")?, None).await?;
		feed.pass().await?.landed.xpect_eq(5);
		OK
	})
	.await;
}

#[beet::test(timeout_ms = 30_000)]
async fn its_hook_conforms() {
	for (is_site, resource) in [
		(false, "me/drive/root".to_string()),
		(true, format!("drives/{}/root", OneDriveMock::DRIVE)),
	] {
		let mock = OneDriveMock::new(is_site);
		let subscribed = mock.clone();
		with_scene(&mock, r#"watch=["files"]"#, move |scene| async move {
			let hook = scene.hook().await?;
			let base = Url::parse("https://us.example.com")?;
			hook.register(base).await?.lapses.is_some().xpect_true();
			let subscription = subscribed.state().subscriptions.open[0].clone();
			subscription["resource"].clone().xpect_eq(json!(resource));
			// "support only the updated changeType"
			subscription["changeType"]
				.clone()
				.xpect_eq(json!("updated"));
			let url = subscription["notificationUrl"].as_str().unwrap();
			let delivery = json!({"value": [{
				"subscriptionId": subscription["id"],
				"clientState": subscription["clientState"],
				"changeType": "updated",
				"resource": resource,
			}]});
			ChangeChecks::new(&scene.mock)
				.hook(&hook, MockDeliveries {
					good: Request::post(url).with_json_body(&delivery)?,
					old: None,
				})
				.await?;
			hook.unregister().await?.xpect_true();
			subscribed.state().subscriptions.open.len().xpect_eq(0);
			OK
		})
		.await;
	}
}

/// More than one part goes by a session: refused over another of its name, and
/// whole whichever answer of it is lost.
#[beet::test(timeout_ms = 60_000)]
async fn uploads_what_is_large() {
	let mock = OneDriveMock::new(true);
	let seen = mock.clone();
	with_scene(&mock, "", |scene| async move {
		let drive = scene.handle::<FileDrive>().await?;
		let body = |byte: u8| {
			MediaBytes::new(MediaType::Bytes, vec![
				byte;
				2 * DriveUploads::PART + 5
			])
		};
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
		let id = entry.id;
		for (lost, byte) in [(1, 3), (2, 4), (3, 5), (4, 6)] {
			scene.mock.fail_after(lost, MockFault::LoseReply);
			drive.replace(id.clone(), body(byte), None).await?;
			let read = drive.read(id.clone()).await?;
			read.bytes().len().xpect_eq(2 * DriveUploads::PART + 5);
			read.bytes().iter().all(|read| *read == byte).xpect_true();
		}
		OK
	})
	.await;
}

/// A name is checked before it is read as a path, and none is found by one.
#[beet::test(timeout_ms = 30_000)]
async fn a_name_is_no_path() {
	with_scene(&OneDriveMock::new(false), "", |scene| async move {
		let drive = scene.handle::<FileDrive>().await?;
		let garden = || FileFolder::Id(OneDriveMock::ids().folder);
		for name in ["../Plan.txt", "a:b", "", ".."] {
			drive
				.create(
					garden(),
					name.into(),
					MediaBytes::new_text("no"),
					CallToken::mint(),
				)
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("takes no name");
			drive.find(garden(), name.into()).await?.xpect_empty();
		}
		// one with what a url and a query keep for themselves
		let name = "Ann's 50% & more #2.txt";
		let entry = drive
			.create(
				garden(),
				name.into(),
				MediaBytes::new_text("yes"),
				CallToken::mint(),
			)
			.await?;
		drive
			.find(garden(), name.into())
			.await?
			.xpect_eq(vec![entry.clone()]);
		drive
			.search("Ann's 50%".into(), None)
			.await?
			.items
			.xpect_eq(vec![entry]);
		OK
	})
	.await;
}
