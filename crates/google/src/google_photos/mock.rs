//! [`GooglePhotosMock`], answering as the
//! [picker's reference](https://developers.google.com/photos/picker/reference/rest)
//! and the [library's](https://developers.google.com/photos/library/reference/rest)
//! have each method. `assumed`, no page saying: the form of a refusal's body,
//! that a `false`, a zero or an empty list is left out of a reply, that a
//! parameter out of range is refused where its page says only how large it may
//! be, what an address answers without what must come after it, and that a
//! picked video has a still before it is ready.
use super::client::*;
use super::product::*;
use super::verbs::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;

/// A potter's library: what they picked, and what was uploaded.
#[derive(Clone)]
struct GooglePhotosMock(Arc<Mutex<PhotosState>>);

struct PhotosState {
	sessions: Vec<Json>,
	/// What was sent to `uploads`, by its token less `token-`.
	sent: Vec<(String, Vec<u8>)>,
	/// The tokens an item was made of, the worst one could do being to be
	/// refused after.
	spent: Vec<String>,
	/// The latest first.
	uploads: Vec<Json>,
	/// What each of `uploads` was made from.
	made_from: HashMap<String, Vec<u8>>,
	albums: Vec<Json>,
	/// What is in each, by its id.
	within: HashMap<String, Vec<String>>,
	/// Each `path=wanted` asked of the files' host.
	fetched: Vec<String>,
}

/// A status, its name and its message.
#[derive(Debug, Clone, Copy)]
struct PhotosRefusal(u16, &'static str, &'static str);

type Answered = Result<Response, PhotosRefusal>;

impl PhotosRefusal {
	const INVALID: Self = Self(
		400,
		"INVALID_ARGUMENT",
		"Request contains an invalid argument.",
	);
	const NOT_FOUND: Self =
		Self(404, "NOT_FOUND", "Requested entity was not found.");
	const FORBIDDEN: Self = Self(
		403,
		"PERMISSION_DENIED",
		"The caller does not have permission",
	);

	fn respond(&self, reason: Option<&str>) -> Response {
		let Self(code, status, message) = self;
		let details = reason.map(|reason| {
			json!({
				"@type": "type.googleapis.com/google.rpc.ErrorInfo",
				"reason": reason, "domain": "googleapis.com",
			})
		});
		Response::with_json(&json!({"error": {
			"code": code, "message": message, "status": status,
			"details": details.into_iter().collect::<Vec<_>>(),
		}}))
		.unwrap()
		.with_status(StatusCode::new(*code))
	}
}

impl GooglePhotosMock {
	/// A session its owner is done with.
	const PICKED: &'static str = "session-picked";
	/// One they are not.
	const OPEN: &'static str = "session-open";
	/// One whose time is up.
	const EXPIRED: &'static str = "session-expired";
	/// An album of three pages.
	const FULL: &'static str = "album-full";
	/// One of none, so with no count.
	const EMPTY: &'static str = "album-empty";
	/// Bytes Google fails at.
	const BROKEN: &'static [u8] = b"broken";
	const HOST: &'static str = "https://lh3.googleusercontent.com/p";

	fn new() -> Self {
		let session = |id: &str| {
			json!({
				"id": id,
				"pickerUri": format!("https://photos.google.com/picker/{id}"),
				"expireTime": "2026-12-26T09:00:00Z",
				"pickingConfig": {"maxItemCount": "2000"},
			})
		};
		let mut picked = session(Self::PICKED);
		picked["mediaItemsSet"] = true.into();
		let mut open = session(Self::OPEN);
		open["pollingConfig"] =
			json!({"pollInterval": "5s", "timeoutIn": "1799.5s"});
		let uploads = (0..230)
			.map(|number| match number {
				0 => json!({
					"id": "up-0",
					"productUrl": "https://photos.google.com/lr/photo/up-0",
					"baseUrl": format!("{}/up-0", Self::HOST),
					"mimeType": "video/mp4",
					"mediaMetadata": {
						"creationTime": "2026-12-01T09:00:00Z",
						"width": "1920", "height": "1080",
						"video": {"fps": 30, "status": "READY"},
					},
					"filename": "wheel.mp4",
				}),
				_ => Self::uploaded(
					&format!("up-{number}"),
					"image/jpeg",
					&format!("pot-{number}.jpg"),
				),
			})
			.collect::<Vec<_>>();
		let mut albums = (0..118)
			.map(|number| {
				Self::album(
					&format!("album-{number}"),
					&format!("Firing {number}"),
				)
			})
			.collect::<Vec<_>>();
		albums.insert(0, Self::album(Self::FULL, "Kiln openings"));
		albums.push(Self::album(Self::EMPTY, "Glazes"));
		let full = (0..230).map(|number| format!("up-{number}")).collect();
		Self(Arc::new(Mutex::new(PhotosState {
			sessions: vec![picked, open],
			sent: default(),
			spent: default(),
			uploads,
			made_from: default(),
			albums,
			within: [(Self::FULL.to_string(), full)].into_iter().collect(),
			fetched: default(),
		})))
	}

	fn state(&self) -> MutexGuard<'_, PhotosState> { self.0.lock().unwrap() }

	/// `isWriteable` being by the scopes granted.
	fn album(id: &str, title: &str) -> Json {
		json!({
			"id": id,
			"title": title,
			"productUrl": format!("https://photos.google.com/lr/album/{id}"),
			"isWriteable": true,
		})
	}

	/// As <https://developers.google.com/photos/library/guides/upload-media>
	/// answers one, with the `baseUrl` a list has besides.
	fn uploaded(id: &str, mime: &str, name: &str) -> Json {
		json!({
			"id": id,
			"productUrl": format!("https://photos.google.com/lr/photo/{id}"),
			"baseUrl": format!("{}/{id}", Self::HOST),
			"mimeType": mime,
			"mediaMetadata": {
				"creationTime": "2026-11-30T09:00:00Z",
				"width": "4000", "height": "3000",
				"photo": {},
			},
			"filename": name,
		})
	}

	/// What was picked, 230 in all: a photo with every field, a video that is
	/// ready, one that is not, one that failed, one with nothing but where its
	/// bytes are, one whose bytes are elsewhere, and more photos.
	fn picked(number: usize) -> Json {
		let id = format!("pick-{number}");
		let video = |state: &str| {
			json!({
				"id": id, "createTime": "2026-05-02T03:04:05.123Z",
				"type": "VIDEO",
				"mediaFile": {
					"baseUrl": format!("{}/{id}", Self::HOST),
					"mimeType": "video/quicktime", "filename": "throwing.mov",
					"mediaFileMetadata": {
						"width": 1920, "height": 1080,
						"videoMetadata": {"fps": 30, "processingStatus": state},
					},
				},
			})
		};
		match number {
			1 => video("READY"),
			2 => video("PROCESSING"),
			3 => video("FAILED"),
			4 => json!({
				"id": id,
				"mediaFile": {"baseUrl": format!("{}/{id}", Self::HOST)},
			}),
			5 => json!({
				"id": id, "type": "PHOTO",
				"mediaFile": {"baseUrl": "https://pots.example.com/p/5"},
			}),
			_ => json!({
				"id": id, "createTime": "2026-05-01T03:04:05Z",
				"type": "PHOTO",
				"mediaFile": {
					"baseUrl": format!("{}/{id}", Self::HOST),
					"mimeType": "image/heic", "filename": "teapot.heic",
					"mediaFileMetadata": {
						"width": 4032, "height": 3024,
						"cameraMake": "Kiln", "cameraModel": "K1",
						"photoMetadata": {
							"focalLength": 4.2, "apertureFNumber": 1.8,
							"isoEquivalent": 50, "exposureTime": "0.008s",
						},
					},
				},
			}),
		}
	}

	/// Its owner picks in the last session begun, and is done.
	fn finish(&self) {
		let mut state = self.state();
		let session = state.sessions.last_mut().unwrap();
		session["mediaItemsSet"] = true.into();
		session.as_object_mut().unwrap().remove("pollingConfig");
	}

	/// `body`, having no field but `names`.
	fn body(body: &[u8], names: &[&str]) -> Result<Json, PhotosRefusal> {
		serde_json::from_slice::<Json>(body)
			.ok()
			.filter(|body| {
				body.as_object().is_some_and(|body| {
					body.keys().all(|name| names.contains(&name.as_str()))
				})
			})
			.ok_or(PhotosRefusal::INVALID)
	}

	/// A page of `items` under `name`, its token saying where to go on.
	fn page(
		name: &str,
		items: &[Json],
		size: Option<usize>,
		token: Option<String>,
		(usual, most): (usize, usize),
	) -> Answered {
		let size = size.unwrap_or(usual);
		if !(1..=most).contains(&size) {
			return Err(PhotosRefusal::INVALID);
		}
		let start = match token {
			None => 0,
			Some(token) => token
				.strip_prefix("page-")
				.and_then(|start| start.parse::<usize>().ok())
				.ok_or(PhotosRefusal::INVALID)?,
		};
		let end = items.len().min(start + size);
		let mut found = json!({});
		if start < end {
			found[name] = items[start..end].into();
		}
		if end < items.len() {
			found["nextPageToken"] = format!("page-{end}").into();
		}
		Self::json(&found)
	}

	fn json(body: &Json) -> Answered { Ok(Response::with_json(body).unwrap()) }

	fn reply(&self, parts: &RequestParts, body: &[u8]) -> Answered {
		let url = parts.url();
		let path = url.path().iter().map(SmolStr::as_str).collect::<Vec<_>>();
		let host = url.authority().map(ToString::to_string);
		if path == ["oauth2", "v2", "userinfo"] {
			return Self::json(&json!({"id": "1", "email": "ann@example.com"}));
		}
		match (host.as_deref(), path.as_slice()) {
			(Some("photospicker.googleapis.com"), ["v1", rest @ ..]) => {
				self.pick(parts, rest, body)
			}
			(Some("photoslibrary.googleapis.com"), ["v1", rest @ ..]) => {
				self.library(parts, rest, body)
			}
			(Some("lh3.googleusercontent.com"), ["p", file]) => self.file(file),
			_ => Err(PhotosRefusal::NOT_FOUND),
		}
	}

	fn params(
		parts: &RequestParts,
		names: &[&str],
	) -> Result<(Option<usize>, Option<String>), PhotosRefusal> {
		let is_known = parts
			.url()
			.params()
			.iter()
			.all(|param| names.contains(&param.key.as_str()));
		if !is_known {
			return Err(PhotosRefusal::INVALID);
		}
		let size = parts
			.get_param("pageSize")
			.map(|size| size.parse().map_err(|_| PhotosRefusal::INVALID))
			.transpose()?;
		Ok((size, parts.get_param("pageToken").map(ToString::to_string)))
	}

	/// <https://developers.google.com/photos/picker/reference/rest>.
	fn pick(
		&self,
		parts: &RequestParts,
		path: &[&str],
		body: &[u8],
	) -> Answered {
		let mut state = self.state();
		// "If the session exists but access to the session has expired"
		if let ["sessions", Self::EXPIRED] = path {
			return Err(PhotosRefusal::FORBIDDEN);
		}
		let find = |state: &PhotosState, id: &str| {
			state
				.sessions
				.iter()
				.position(|session| session["id"] == id)
				.ok_or(PhotosRefusal::NOT_FOUND)
		};
		match (*parts.method(), path) {
			(HttpMethod::Post, ["sessions"]) => {
				let body = Self::body(body, &["pickingConfig"])?;
				// text, as every `int64` is, a zero being the most there is
				let most = body["pickingConfig"]["maxItemCount"]
					.as_str()
					.and_then(|most| most.parse::<i64>().ok())
					.filter(|most| *most >= 0)
					.ok_or(PhotosRefusal::INVALID)?;
				let most = if most == 0 { 2000 } else { most.min(2000) };
				let id = format!("session-{}", state.sessions.len());
				let session = json!({
					"id": id,
					"pickerUri":
						format!("https://photos.google.com/picker/{id}"),
					"pollingConfig":
						{"pollInterval": "5s", "timeoutIn": "1800s"},
					"expireTime": "2026-12-26T09:00:00.5Z",
					"pickingConfig": {"maxItemCount": most.to_string()},
				});
				state.sessions.push(session.clone());
				Self::json(&session)
			}
			(HttpMethod::Get, ["sessions", id]) => {
				let place = find(&state, id)?;
				Self::json(&state.sessions[place])
			}
			(HttpMethod::Delete, ["sessions", id]) => {
				let place = find(&state, id)?;
				state.sessions.remove(place);
				Self::json(&json!({}))
			}
			(HttpMethod::Get, ["mediaItems"]) => {
				let (size, token) = Self::params(parts, &[
					"sessionId",
					"pageSize",
					"pageToken",
				])?;
				let id = parts
					.get_param("sessionId")
					.ok_or(PhotosRefusal::INVALID)?;
				let session = &state.sessions[find(&state, id)?];
				if session["mediaItemsSet"].is_null() {
					return Err(PhotosRefusal(
						400,
						"FAILED_PRECONDITION",
						"The user has not picked media items.",
					));
				}
				let count = match id {
					Self::PICKED => 230,
					_ => 2,
				};
				let items = (0..count).map(Self::picked).collect::<Vec<_>>();
				// "values above 100 will be coerced to 100"
				let size = size.filter(|size| *size > 0);
				let size = Some(size.unwrap_or(50).min(100));
				Self::page("mediaItems", &items, size, token, (50, 100))
			}
			_ => Err(PhotosRefusal::NOT_FOUND),
		}
	}

	/// <https://developers.google.com/photos/library/reference/rest>.
	fn library(
		&self,
		parts: &RequestParts,
		path: &[&str],
		body: &[u8],
	) -> Answered {
		let mut state = self.state();
		match (*parts.method(), path) {
			(HttpMethod::Post, ["uploads"]) => state.receive(parts, body),
			(HttpMethod::Post, ["mediaItems:batchCreate"]) => {
				state.create(body)
			}
			(HttpMethod::Get, ["mediaItems"]) => {
				let (size, token) =
					Self::params(parts, &["pageSize", "pageToken"])?;
				Self::page("mediaItems", &state.uploads, size, token, (25, 100))
			}
			(HttpMethod::Post, ["mediaItems:search"]) => {
				let body =
					Self::body(body, &["albumId", "pageSize", "pageToken"])?;
				let id = body["albumId"].as_str().unwrap_or_default();
				state.album(id)?;
				let items = state
					.within
					.get(id)
					.into_iter()
					.flatten()
					.filter_map(|id| state.upload(id).cloned())
					.collect::<Vec<_>>();
				let size = body["pageSize"].as_u64().map(|size| size as usize);
				let token = body["pageToken"].as_str().map(ToString::to_string);
				Self::page("mediaItems", &items, size, token, (25, 100))
			}
			(HttpMethod::Get, ["mediaItems", id]) => state
				.upload(id)
				.map(Self::json)
				.unwrap_or(Err(PhotosRefusal::NOT_FOUND)),
			(HttpMethod::Get, ["albums"]) => {
				let (size, token) =
					Self::params(parts, &["pageSize", "pageToken"])?;
				let albums = state
					.albums
					.iter()
					.map(|album| state.counted(album))
					.collect::<Vec<_>>();
				Self::page("albums", &albums, size, token, (20, 50))
			}
			(HttpMethod::Post, ["albums"]) => {
				let body = Self::body(body, &["album"])?;
				let title = body["album"]["title"]
					.as_str()
					.filter(|title| title.chars().count() <= 500)
					.ok_or(PhotosRefusal::INVALID)?;
				let id = format!("album-new-{}", state.albums.len());
				let album = Self::album(&id, title);
				state.albums.insert(0, album.clone());
				Self::json(&album)
			}
			(HttpMethod::Get, ["albums", id]) => {
				let album = state.album(id)?;
				Self::json(&state.counted(album))
			}
			(HttpMethod::Post, ["albums", method]) => {
				let id = method
					.strip_suffix(":batchAddMediaItems")
					.ok_or(PhotosRefusal::NOT_FOUND)?;
				state.add(id, body)
			}
			_ => Err(PhotosRefusal::NOT_FOUND),
		}
	}

	/// <https://developers.google.com/photos/picker/guides/media-items>, what
	/// is answered saying what was asked for.
	fn file(&self, file: &str) -> Answered {
		self.state().fetched.push(file.into());
		let (id, wanted) =
			file.split_once('=').ok_or(PhotosRefusal::FORBIDDEN)?;
		let is_video = matches!(id, "pick-1" | "up-0");
		let kind = match wanted {
			"dv" if is_video => "video/mp4",
			"dv" => return Err(PhotosRefusal::NOT_FOUND),
			// of a video too, being "the image base URL parameters"
			_ => "image/jpeg",
		};
		Response::ok()
			.with_header("content-type", kind)
			.with_body(format!("{id} as {wanted}"))
			.xmap(Ok)
	}
}

impl PhotosState {
	fn upload(&self, id: &str) -> Option<&Json> {
		self.uploads.iter().find(|item| item["id"] == id)
	}

	fn album(&self, id: &str) -> Result<&Json, PhotosRefusal> {
		self.albums
			.iter()
			.find(|album| album["id"] == id)
			.ok_or(PhotosRefusal::NOT_FOUND)
	}

	/// With how many are in it, "set to 0 by default" and "omitted" of an empty
	/// one (<https://developers.google.com/photos/library/guides/list>).
	fn counted(&self, album: &Json) -> Json {
		let mut album = album.clone();
		let id = album["id"].as_str().unwrap();
		if let Some(within) = self.within.get(id) {
			album["mediaItemsCount"] = within.len().to_string().into();
		}
		album
	}

	/// The headers of
	/// <https://developers.google.com/photos/library/guides/upload-media>.
	fn receive(&mut self, parts: &RequestParts, body: &[u8]) -> Answered {
		let header = |name| parts.headers.first_raw(name);
		if header("content-type") != Some("application/octet-stream")
			|| header("x-goog-upload-protocol") != Some("raw")
		{
			return Err(PhotosRefusal::INVALID);
		}
		let kind = header("x-goog-upload-content-type").unwrap_or_default();
		self.sent.push((kind.into(), body.to_vec()));
		Response::ok()
			.with_header("content-type", "text/plain")
			.with_body(format!("token-{}", self.sent.len() - 1))
			.xmap(Ok)
	}

	/// <https://developers.google.com/photos/library/guides/upload-media>, the
	/// same bytes being the same item.
	fn create(&mut self, body: &[u8]) -> Answered {
		let body = GooglePhotosMock::body(body, &["newMediaItems"])?;
		let items = body["newMediaItems"]
			.as_array()
			.filter(|items| (1..=50).contains(&items.len()))
			.ok_or(PhotosRefusal::INVALID)?;
		let mut results = Vec::new();
		let mut is_whole = true;
		for new in items {
			let simple = &new["simpleMediaItem"];
			let name = simple["fileName"].as_str().unwrap_or_default();
			let about = new["description"].as_str();
			if name.chars().count() > 255
				|| about.is_some_and(|about| about.chars().count() >= 1000)
			{
				return Err(PhotosRefusal::INVALID);
			}
			let token = simple["uploadToken"]
				.as_str()
				.ok_or(PhotosRefusal::INVALID)?;
			if self.spent.iter().any(|spent| spent == token) {
				return Err(PhotosRefusal::INVALID);
			}
			self.spent.push(token.into());
			let (kind, bytes) = token
				.strip_prefix("token-")
				.and_then(|place| place.parse::<usize>().ok())
				.and_then(|place| self.sent.get(place))
				.cloned()
				.ok_or(PhotosRefusal::INVALID)?;
			let refused = match kind.split('/').next() {
				_ if bytes == GooglePhotosMock::BROKEN => {
					Some((13, "Internal error"))
				}
				Some("image" | "video") => None,
				_ => Some((3, "Failed: the bytes are no media")),
			};
			if let Some((code, message)) = refused {
				is_whole = false;
				results.push(json!({
					"uploadToken": token,
					"status": {"code": code, "message": message},
				}));
				continue;
			}
			let known = self
				.made_from
				.iter()
				.find(|(_, made_from)| **made_from == bytes)
				.map(|(id, _)| id.clone());
			let id = known.unwrap_or_else(|| {
				let id = format!("up-new-{}", self.uploads.len());
				let mut item = GooglePhotosMock::uploaded(&id, &kind, name);
				// a new video is not yet worked through, and has no address
				// for its bytes until it is
				// (https://developers.google.com/photos/library/guides/access-media-items)
				if kind.starts_with("video/") {
					let about = item["mediaMetadata"].as_object_mut().unwrap();
					about.remove("photo");
					about.insert(
						"video".into(),
						json!({"status": "PROCESSING"}),
					);
					item.as_object_mut().unwrap().remove("baseUrl");
				}
				if let Some(about) = about {
					item["description"] = about.into();
				}
				self.uploads.insert(0, item);
				self.made_from.insert(id.clone(), bytes);
				id
			});
			let mut item = self.upload(&id).unwrap().clone();
			item.as_object_mut().unwrap().remove("baseUrl");
			results.push(json!({
				"uploadToken": token,
				"status": {"message": "Success"},
				"mediaItem": item,
			}));
		}
		let code = if is_whole { 200 } else { 207 };
		Response::with_json(&json!({ "newMediaItemResults": results }))
			.unwrap()
			.with_status(StatusCode::new(code))
			.xmap(Ok)
	}

	/// <https://developers.google.com/photos/library/reference/rest/v1/albums/batchAddMediaItems>,
	/// the worst that adding one twice could do being to have it twice.
	fn add(&mut self, album: &str, body: &[u8]) -> Answered {
		self.album(album)?;
		let body = GooglePhotosMock::body(body, &["mediaItemIds"])?;
		let ids = body["mediaItemIds"]
			.as_array()
			.filter(|ids| (1..=50).contains(&ids.len()))
			.ok_or(PhotosRefusal::INVALID)?
			.iter()
			.map(|id| id.as_str().map(ToString::to_string))
			.collect::<Option<Vec<_>>>()
			.ok_or(PhotosRefusal::INVALID)?;
		if ids.iter().any(|id| self.upload(id).is_none()) {
			return Err(PhotosRefusal::INVALID);
		}
		self.within.entry(album.into()).or_default().extend(ids);
		// "If successful, the response body is empty."
		Response::ok().xmap(Ok)
	}
}

impl VendorMock for GooglePhotosMock {
	fn install(&self, app: &mut App) { app.add_plugins(GooglePlugin); }

	/// Asked for a token by the files too, as
	/// <https://developers.google.com/photos/picker/guides/media-items#base-urls>
	/// has a picked one.
	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let mock = self.clone();
		Box::pin(async move {
			let is_known = request
				.headers
				.first_raw("authorization")
				.is_some_and(|sent| sent.contains(MockTransport::CREDENTIAL));
			if !is_known {
				return mock
					.refuse(&request, MockRefusal::LapsedToken)
					.unwrap()
					.xok();
			}
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			mock.reply(&parts, &body)
				.unwrap_or_else(|refusal| refusal.respond(None))
				.xok()
		})
	}

	/// A throttle is a `429` by
	/// <https://developers.google.com/photos/overview/api-limits-quotas>, and
	/// lasts thirty seconds with none named, which
	/// the reader's own test has. The rest are as
	/// <https://github.com/googleapis/googleapis/blob/master/google/api/error_reason.proto>
	/// has them.
	fn refuse(
		&self,
		_request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		match refusal {
			MockRefusal::LapsedToken => PhotosRefusal(
				401,
				"UNAUTHENTICATED",
				"Request had invalid authentication credentials.",
			)
			.respond(Some("ACCESS_TOKEN_EXPIRED")),
			MockRefusal::RefusedScope => PhotosRefusal(
				403,
				"PERMISSION_DENIED",
				"Request had insufficient authentication scopes.",
			)
			.respond(Some("ACCESS_TOKEN_SCOPE_INSUFFICIENT")),
			MockRefusal::Forbidden => PhotosRefusal::FORBIDDEN.respond(None),
			MockRefusal::NotFound => PhotosRefusal::NOT_FOUND.respond(None),
			MockRefusal::Unavailable => PhotosRefusal(
				503,
				"UNAVAILABLE",
				"The service is currently unavailable.",
			)
			.respond(None),
			MockRefusal::Throttled { .. }
			| MockRefusal::QuotaSpent
			| MockRefusal::CursorExpired => return None,
		}
		.xsome()
	}

	/// Google tells of nothing.
	fn happen(&self, _event: MockEvent) {}
}

/// Run `test` with the potter's library, every verb mounted.
async fn with_scene<Fut>(
	mock: &GooglePhotosMock,
	test: impl 'static + FnOnce(MockScene) -> Fut,
) where
	Fut: 'static + Future<Output = Result>,
{
	let scene = r#"
<GoogleAccount bx:ref="office" name="office"
	client_id="1234.apps.googleusercontent.com" secret="OFFICE_GOOGLE"/>
<Router>
	<GooglePhotos account=$entity:office verbs=[
		"google_photos/pick", "google_photos/session", "google_photos/picked",
		"google_photos/picked-file", "google_photos/end-session",
		"google_photos/upload", "google_photos/uploads",
		"google_photos/uploaded-file", "google_photos/albums",
		"google_photos/create-album", "google_photos/add-to-album"
	]/>
</Router>
"#;
	MockTransport::new(mock.clone())
		.run(scene, test)
		.await
		.unwrap();
}

/// Ask the scene's router, as its owner does.
async fn ask(scene: &MockScene, request: Request) -> Result<MediaBytes> {
	let router = scene
		.world()
		.with_state::<Query<Entity, With<Router>>, _>(|routers| {
			routers.iter().next()
		})
		.await
		.ok_or_else(|| bevyhow!("the scene has no router"))?;
	scene
		.world()
		.entity(router)
		.exchange(request)
		.await
		.into_result()
		.await?
		.into_media_bytes()
		.await
}

async fn get(scene: &MockScene, path: &str) -> Result<MediaBytes> {
	ask(scene, Request::get(path)).await
}

async fn post(scene: &MockScene, path: &str, body: Json) -> Result<Json> {
	ask(scene, Request::post(path).with_json_body(&body)?)
		.await
		.map(json_of)
}

fn json_of(answer: MediaBytes) -> Json {
	serde_json::from_slice(answer.bytes()).unwrap()
}

/// The failure `answer` is.
fn failed<T>(answer: Result<T>) -> ApiFailure {
	let Err(err) = answer else {
		panic!("it was answered");
	};
	err.downcast_ref::<ApiError>()
		.unwrap_or_else(|| panic!("no failure of Google's: {err}"))
		.failure
		.clone()
}

/// A picture of these bytes.
fn picture(bytes: &[u8]) -> PhotosUpload {
	let bytes = MediaBytes::new(MediaType::Jpeg, bytes.to_vec());
	PhotosUpload::new(Some("pot.jpg".into()), bytes, None).unwrap()
}

#[beet::test(timeout_ms = 30_000)]
async fn reads_conform() {
	with_scene(&GooglePhotosMock::new(), |scene| async move {
		let photos = scene.own::<GooglePhotosClient>().await?;
		let checks = ContractChecks::new(&scene.mock);
		let picked = GooglePhotosMock::PICKED;
		// 1. each way a thing is read
		checks
			.read("google_photos/pick", || {
				let photos = photos.clone();
				Box::pin(async move { photos.pick(5).await })
			})
			.await?;
		checks
			.read("google_photos/session", || {
				let photos = photos.clone();
				Box::pin(async move { photos.session(picked).await })
			})
			.await?;
		checks
			.read_bytes("google_photos/picked-file", || {
				let photos = photos.clone();
				Box::pin(async move {
					photos.picked_file(picked, "pick-0", None).await
				})
			})
			.await?;
		checks
			.read_bytes("google_photos/uploaded-file", || {
				let photos = photos.clone();
				Box::pin(
					async move { photos.uploaded_file("up-1", None).await },
				)
			})
			.await?;
		// 2. each listing to its end
		checks
			.pages("google_photos/picked", |page| {
				let photos = photos.clone();
				Box::pin(async move {
					photos.picked(picked, page).await?.map(|one| one.item).xok()
				})
			})
			.await?
			.len()
			.xpect_eq(230);
		for album in [None, Some(GooglePhotosMock::FULL)] {
			checks
				.pages("google_photos/uploads", |page| {
					let photos = photos.clone();
					Box::pin(async move { photos.uploads(album, page).await })
				})
				.await?
				.len()
				.xpect_eq(230);
		}
		checks
			.pages("google_photos/albums", |page| {
				let photos = photos.clone();
				Box::pin(async move { photos.albums(page).await })
			})
			.await?
			.len()
			.xpect_eq(120);
		// 3. what there is none of
		checks
			.missing_parent("google_photos/uploads", || {
				let photos = photos.clone();
				Box::pin(
					async move { photos.uploads(Some("album-x"), None).await },
				)
			})
			.await?;
		failed(photos.picked_file(picked, "pick-x", None).await)
			.kind
			.xpect_eq(ApiFailureKind::NotFound);
		OK
	})
	.await;
}

/// From the address they pick at to the pictures, and no further.
#[beet::test]
async fn picks_from_beginning_to_end() {
	let google = GooglePhotosMock::new();
	let mock = google.clone();
	with_scene(&mock, |scene| async move {
		// 1. a session, which nothing is read of while they pick
		let session =
			post(&scene, "google_photos/pick", json!({"most": 2})).await?;
		google.state().sessions.last().unwrap()["pickingConfig"]
			["maxItemCount"]
			.xpect_eq(json!("2"));
		let id = session["id"].as_str().unwrap().to_string();
		session.xpect_eq(json!({
			"id": id,
			"address": format!("https://photos.google.com/picker/{id}"),
			"is_picked": false,
			"ask_again_seconds": 5.0,
			"patience_seconds": 1800.0,
			"expiry": "2026-12-26T09:00:00.500Z",
		}));
		let list = format!("google_photos/picked/{id}");
		get(&scene, &list)
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("not finished picking");
		// 2. they are done
		google.finish();
		let session =
			json_of(get(&scene, &format!("google_photos/session/{id}")).await?);
		session["is_picked"].xpect_eq(json!(true));
		session["ask_again_seconds"].xpect_eq(Json::Null);
		let picked = json_of(get(&scene, &list).await?);
		picked["items"][0].xpect_eq(json!({
			"id": "pick-0", "kind": "photo", "name": "teapot.heic",
			"media_type": "image/heic", "taken": "2026-05-01T03:04:05.000Z",
			"width": 4032, "height": 3024, "video": null,
			"description": null, "address": null,
		}));
		picked["items"][1]["video"].xpect_eq(json!("ready"));
		// an address is good for an hour and wants the account's own token
		picked
			.to_string()
			.xnot()
			.xpect_contains("googleusercontent");
		// 3. its bytes, and then it is over
		let file = format!("google_photos/picked-file/{id}/pick-0?within=64");
		let file = get(&scene, &file).await?;
		file.media_type().xpect_eq(MediaType::Jpeg);
		file.bytes().xpect_eq(b"pick-0 as w64-h64".as_slice());
		post(
			&scene,
			&format!("google_photos/end-session/{id}"),
			json!({}),
		)
		.await?
		.xpect_eq(json!({ "session": id }));
		get(&scene, &list).await.xpect_err();
		OK
	})
	.await;
}

/// Google takes none for the most there are, and more for as many as there may
/// be.
#[beet::test]
async fn asks_for_no_other_count() {
	let mock = GooglePhotosMock::new();
	with_scene(&mock.clone(), |scene| async move {
		let photos = scene.own::<GooglePhotosClient>().await?;
		for most in [0, 2001] {
			photos.pick(most).await.xpect_err();
		}
		mock.state().sessions.len().xpect_eq(2);
		post(&scene, "google_photos/pick", json!({})).await?;
		mock.state().sessions[2]["pickingConfig"]["maxItemCount"]
			.xpect_eq(json!("2000"));
		// one whose time is up is told from one there is none of
		let kind = async |id: &str| failed(photos.session(id).await).kind;
		kind(GooglePhotosMock::EXPIRED)
			.await
			.xpect_eq(ApiFailureKind::Forbidden);
		kind("session-x").await.xpect_eq(ApiFailureKind::NotFound);
		OK
	})
	.await;
}

/// A file is asked for as what it is, only once there is one, and with the
/// credential nowhere but at Google's.
#[beet::test]
async fn answers_files() {
	let google = GooglePhotosMock::new();
	let mock = google.clone();
	with_scene(&mock, |scene| async move {
		let photos = scene.own::<GooglePhotosClient>().await?;
		let file = async |photo: &str, within| {
			photos
				.picked_file(GooglePhotosMock::PICKED, photo, within)
				.await
		};
		for (photo, within, answered) in [
			("pick-0", None, "pick-0 as d"),
			("pick-0", Some(1024), "pick-0 as w1024-h1024"),
			("pick-1", None, "pick-1 as dv"),
			("pick-1", Some(64), "pick-1 as w64-h64-no"),
			// one Google says nothing of is taken for a picture
			("pick-4", None, "pick-4 as d"),
			// a still is there before the video is
			("pick-2", Some(64), "pick-2 as w64-h64-no"),
			// one of the third page
			("pick-229", None, "pick-229 as d"),
		] {
			file(photo, within)
				.await?
				.bytes()
				.xpect_eq(answered.as_bytes());
		}
		file("pick-1", None)
			.await?
			.media_type()
			.xpect_eq(MediaType::Mp4);
		photos
			.uploaded_file("up-0", None)
			.await?
			.bytes()
			.xpect_eq(b"up-0 as dv".as_slice());
		// what there is no file of
		let fetched = google.state().fetched.len();
		let kind = async |photo: &str| failed(file(photo, None).await).kind;
		kind("pick-2").await.xpect_eq(ApiFailureKind::Unavailable);
		kind("pick-3").await.xpect_eq(ApiFailureKind::Invalid);
		kind("pick-5").await.xpect_eq(ApiFailureKind::Invalid);
		for within in [0, 16_384] {
			file("pick-0", Some(within)).await.xpect_err();
		}
		google.state().fetched.len().xpect_eq(fetched);
		scene
			.mock
			.calls()
			.iter()
			.any(|call| format!("{call:?}").contains("pots.example.com"))
			.xpect_false();
		OK
	})
	.await;
}

/// A picture is made of its bytes, its name and what was written of it.
#[beet::test]
async fn uploads() {
	let google = GooglePhotosMock::new();
	let mock = google.clone();
	with_scene(&mock, |scene| async move {
		let body = |about: &str| {
			json!({
				"file": {
					"name": "bowl.png",
					"source": {"base64": "Ym93bA=="},
				},
				"description": about,
			})
		};
		let upload =
			post(&scene, "google_photos/upload", body("The blue bowl")).await?;
		google.state().sent[0]
			.clone()
			.xpect_eq(("image/png".into(), b"bowl".to_vec()));
		let id = upload["id"].as_str().unwrap().to_string();
		upload.xpect_eq(json!({
			"id": id, "kind": "photo", "name": "bowl.png",
			"media_type": "image/png", "taken": "2026-11-30T09:00:00.000Z",
			"width": 4000, "height": 3000, "video": null,
			"description": "The blue bowl",
			"address": format!("https://photos.google.com/lr/photo/{id}"),
		}));
		// the same bytes are the same item
		post(&scene, "google_photos/upload", body("  ")).await?["id"]
			.xpect_eq(json!(id));
		google.state().uploads.len().xpect_eq(231);
		// a new video has no bytes to answer yet, whole or as a still
		let video = post(
			&scene,
			"google_photos/upload",
			json!({"file": {
				"name": "wheel.mp4", "source": {"base64": "d2hlZWw="},
			}}),
		)
		.await?;
		video["kind"].xpect_eq(json!("video"));
		video["video"].xpect_eq(json!("processing"));
		let photos = scene.own::<GooglePhotosClient>().await?;
		let video = video["id"].as_str().unwrap();
		for within in [None, Some(64)] {
			failed(photos.uploaded_file(video, within).await)
				.kind
				.xpect_eq(ApiFailureKind::Unavailable);
		}
		// one whose answer was lost is sent again whole, and is one
		scene.mock.fail_after(1, MockFault::LoseReply);
		let count = google.state().uploads.len();
		photos.upload(picture(b"lost")).await?;
		google.state().uploads.len().xpect_eq(count + 1);
		// a `207` holds a refusal
		let failure =
			failed(photos.upload(picture(GooglePhotosMock::BROKEN)).await);
		failure.kind.xpect_eq(ApiFailureKind::Unavailable);
		failure.message.as_str().xpect_eq("Internal error");
		OK
	})
	.await;
}

/// What Google would not take is refused before any of it is sent.
#[beet::test]
fn prepares_what_google_takes() {
	let prepare = |name: &str, kind: MediaType, size: usize, about: &str| {
		PhotosUpload::new(
			Some(name.into()),
			MediaBytes::new(kind, vec![1; size]),
			Some(about.into()),
		)
	};
	prepare("pot.jpg", MediaType::Jpeg, 1500, &"a".repeat(999))
		.unwrap()
		.describe()
		.xpect_eq("`pot.jpg`, 2 KB");
	prepare("wheel.mp4", MediaType::Mp4, 1, "").unwrap();
	prepare("pot.jpg", MediaType::Jpeg, 1, &"a".repeat(1000)).xpect_err();
	prepare("pot.jpg", MediaType::Jpeg, 0, "").xpect_err();
	prepare(&"a".repeat(256), MediaType::Jpeg, 1, "").xpect_err();
	prepare("pot.svg", MediaType::Svg, 1, "").xpect_err();
	prepare("notes.txt", MediaType::Text, 1, "").xpect_err();
	let nameless = MediaBytes::new(MediaType::Jpeg, vec![1]);
	PhotosUpload::new(None, nameless, None).xpect_err();
}

/// Each act is done once, or says it may have been.
#[beet::test(timeout_ms = 30_000)]
async fn acts_conform() {
	let google = GooglePhotosMock::new();
	let mock = google.clone();
	with_scene(&mock, |scene| async move {
		let photos = scene.own::<GooglePhotosClient>().await?;
		let receipts = CallReceipts::new(
			scene.tables().await?,
			GooglePhotos::ID,
			"office",
		);
		let checks = ContractChecks::new(&scene.mock);
		// 1. an album, by its title
		checks
			.act(
				"google_photos/create-album",
				false,
				|act, token| {
					photos.create_album(&receipts, format!("Act {act}"), token)
				},
				|act| {
					let title = json!(format!("Act {act}"));
					let state = google.state();
					let made =
						state.albums.iter().filter(|it| it["title"] == title);
					let made = made.count();
					Box::pin(async move { made.xok() })
				},
			)
			.await?;
		// 2. what is in one, by which picture it is
		let empty = GooglePhotosMock::EMPTY;
		checks
			.act(
				"google_photos/add-to-album",
				false,
				|act, token| {
					let photo = format!("up-{act}").into();
					photos.add_to_album(
						&receipts,
						empty.into(),
						vec![photo],
						token,
					)
				},
				|act| {
					let state = google.state();
					let within = state.within.get(empty).into_iter().flatten();
					let photo = format!("up-{act}");
					let added = within.filter(|id| **id == photo).count();
					Box::pin(async move { added.xok() })
				},
			)
			.await?;
		// 3. a picture, which is one however often it is sent
		checks
			.settles(
				"google_photos/upload",
				|_| Box::pin(async { OK }),
				|act| {
					let photos = photos.clone();
					let upload = picture(format!("act {act}").as_bytes());
					Box::pin(async move { photos.upload(upload).await })
				},
				|act| {
					let bytes = format!("act {act}").into_bytes();
					let state = google.state();
					let made =
						state.made_from.values().filter(|it| **it == bytes);
					let is_made = made.count() == 1;
					Box::pin(async move { is_made.xok() })
				},
			)
			.await?;
		// 4. a session, which is over
		checks
			.settles(
				"google_photos/end-session",
				|act| {
					let id = format!("act-{act}");
					google.state().sessions.push(json!({ "id": id }));
					Box::pin(async { OK })
				},
				|act| {
					let photos = photos.clone();
					Box::pin(async move {
						photos.end_session(&format!("act-{act}")).await
					})
				},
				|act| {
					let id = json!(format!("act-{act}"));
					let state = google.state();
					let is_over =
						!state.sessions.iter().any(|it| it["id"] == id);
					Box::pin(async move { is_over.xok() })
				},
			)
			.await?;
		// what is refused stays so, and adds none of the others
		let before = google.state().within[empty].len();
		let add = |photos_of: Vec<SmolStr>| {
			let token = CallToken::mint();
			photos.add_to_album(&receipts, empty.into(), photos_of, token)
		};
		failed(add(vec!["up-1".into(), "up-x".into()]).await)
			.kind
			.xpect_eq(ApiFailureKind::Invalid);
		add(default()).await.xpect_err();
		add(vec!["up-1".into(); 51]).await.xpect_err();
		google.state().within[empty].len().xpect_eq(before);
		OK
	})
	.await;
}

/// What whoever is asked to consent is told.
#[beet::test]
async fn shows_what_it_would_do() {
	with_scene(&GooglePhotosMock::new(), |scene| async move {
		let tag = scene
			.world()
			.with_state::<Query<Entity, With<GooglePhotosClient>>, _>(|query| {
				query.iter().next()
			})
			.await
			.unwrap();
		let tag = scene.world().entity(tag);
		let body =
			|body: Json| Request::post("act").with_json_body(&body).unwrap();
		tag.call_detached(
			GooglePhotosPick::describe.into_action(),
			body(json!({"most": 3})),
		)
		.await?
		.xpect_eq(
			"3 at most of the pictures of `office`, whichever its owner picks",
		);
		tag.call_detached(
			GooglePhotosUpload::describe.into_action(),
			body(json!({"file": {
				"name": "bowl.png", "source": {"base64": "Ym93bA=="},
			}})),
		)
		.await?
		.xpect_eq(
			"`bowl.png`, 1 KB, into the Google Photos of `office`, counting \
			 towards its storage",
		);
		tag.call_detached(
			GooglePhotosCreateAlbum::describe.into_action(),
			body(json!({"title": "Kiln \"openings\""})),
		)
		.await?
		.xpect_eq(
			"the album \"Kiln \\\"openings\\\"\", in the Google Photos of \
			 `office`",
		);
		tag.call_detached(
			GooglePhotosAddToAlbum::describe.into_action(),
			body(json!({
				"album": GooglePhotosMock::FULL, "photos": ["up-1", "up-2"],
			})),
		)
		.await?
		.xpect_eq(
			"2 of what was uploaded, into the album \"Kiln openings\" of 230, \
			 where everybody it is shared with sees them",
		);
		OK
	})
	.await;
}
