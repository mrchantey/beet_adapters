//! [`PeerTubeMock`], a platform answering as the
//! [reference](https://docs.joinpeertube.org/api-rest-reference/api.html) has
//! each call, its refusals of the form its
//! [Errors](https://docs.joinpeertube.org/api-rest-reference/api.html#errors)
//! have, and its uploads by the
//! [protocol](https://www.npmjs.com/package/@uploadx/core) that names.
//! What no page says is marked `assumed`, and is the worst it could be.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;

const HOST: &str = "videos.example.org";
const CHANNEL: &str = "garden_talks";
const CHANNEL_ID: u64 = 3;
const USER: &str = "mock-credential-user";
/// With the `:` and the `&` that would end one read or sent carelessly.
const PASSWORD: &str = "mock-credential-pass:word&1";
const CLIENT: [&str; 2] = ["mock-credential-id", "mock-credential-client"];

/// A platform where a community garden shows its talks. A clone is the same.
#[derive(Clone)]
struct PeerTubeMock(Arc<Mutex<Platform>>);

struct Platform {
	/// The oldest first.
	videos: Vec<StoredVideo>,
	uploads: Vec<Upload>,
	/// How many tokens were given, the last being the one that is good: "Only
	/// one access token can currently be used at a time".
	tokens: usize,
	pieces: [usize; 2],
	/// The largest file, and the most of them together, in bytes.
	longest: usize,
	quota: usize,
	/// How often a new video is looked at before it is transcoded.
	transcoding: usize,
	/// How many calls an upload is processed for before there is a video.
	processing: usize,
	/// The most it keeps of the next piece, as of one cut short.
	keeps: Option<usize>,
	/// Whether it says how much of an upload it holds, which the reference does
	/// not have.
	tells_range: bool,
	/// Whether the account signs in with two factors.
	has_two_factors: bool,
	/// Whether a video of the same name is imported after each uploaded one.
	imports: bool,
	/// Whether it lists the user, as the reference has it.
	lists_user: bool,
	/// Whether a token says how long it lasts, which the reference leaves
	/// optional.
	tells_expiry: bool,
}

#[derive(Clone)]
struct StoredVideo {
	uuid: String,
	/// Its fields as they are answered.
	json: Json,
	filename: String,
	bytes: Vec<u8>,
	transcoding: usize,
}

struct Upload {
	id: String,
	about: Json,
	total: usize,
	bytes: Vec<u8>,
	/// How many more calls it is processed for, once it is whole.
	processing: Option<usize>,
}

/// A status, the code its `type` may name, and what it says.
#[derive(Debug, Clone, Copy)]
struct Refusal(u16, &'static str, &'static str);

impl Refusal {
	const INVALID: Self = Self(400, "", "Incorrect request parameters");
	const NOT_FOUND: Self = Self(404, "", "Video not found");
	const NO_UPLOAD: Self = Self(404, "", "Upload not found");

	fn respond(&self) -> Response {
		let Self(status, code, detail) = self;
		let page = "https://docs.joinpeertube.org/api-rest-reference/api.html";
		let mut problem = json!({
			"type": "about:blank", "title": "Refused", "detail": detail,
			"status": status, "docs": page,
		});
		// the `code` is "still optional", and the page's own `403` has only
		// the `type`, which is the worst it could be
		if !code.is_empty() {
			problem["type"] =
				json!(format!("{page}#{}", code.replace('_', "-")));
		}
		let mut response = Response::with_json(&problem)
			.unwrap()
			.with_status(StatusCode::new(*status));
		response
			.headers_mut()
			.set_raw("content-type", "application/problem+json; charset=utf-8");
		response
	}
}

impl StoredVideo {
	const PRIVACIES: [&str; 5] = [
		"Public",
		"Unlisted",
		"Private",
		"Internal",
		"Password protected",
	];

	fn new(
		index: usize,
		name: &str,
		privacy: usize,
		created: Timestamp,
	) -> Self {
		let uuid = format!("9c9de5e8-0a1e-484a-b099-{index:012}");
		Self {
			json: json!({
				"id": index, "uuid": uuid, "shortUUID": format!("sh{index:020}"),
				"name": name, "truncatedDescription": null,
				"createdAt": created.format_iso8601(),
				"publishedAt": created.format_iso8601(),
				"url": format!("https://{HOST}/videos/watch/{uuid}"),
				"privacy": {
					"id": privacy, "label": Self::PRIVACIES[privacy - 1],
				},
				"state": {"id": 1, "label": "Published"},
				"scheduledUpdate": null, "blacklisted": false,
				"nsfw": false, "aiUsage": {"id": 1, "label": "Not specified"},
				"blacklistedReason": null, "isLive": false,
				"channel": {"id": CHANNEL_ID, "name": CHANNEL, "host": HOST},
			}),
			uuid,
			filename: format!("week-{index}.mp4"),
			bytes: Vec::new(),
			transcoding: 0,
		}
	}

	fn time(&self) -> &str { self.json["publishedAt"].as_str().unwrap() }

	/// Whether a channel's listing has it. That it has every one a platform is
	/// done with, for the owner of the channel, is assumed.
	fn is_listed(&self) -> bool { self.json["state"]["id"] == 1 }

	fn is_public(&self) -> bool {
		self.json["privacy"]["id"] == 1 && self.json["blacklisted"] == false
	}

	/// A look at it, by which its transcoding comes on.
	fn look(&mut self) {
		if self.json["state"]["id"] != 2 {
			return;
		}
		match self.transcoding {
			0 => {
				self.json["state"] = json!({"id": 1, "label": "Published"});
				self.json["publishedAt"] =
					json!(Timestamp::now().format_iso8601());
			}
			_ => self.transcoding -= 1,
		}
	}
}

impl PeerTubeMock {
	/// A hundred and ten public videos of a channel and four others.
	const PUBLIC: usize = 110;

	fn new() -> Self {
		let mut videos = (1..=Self::PUBLIC + 4)
			.map(|index| {
				let created =
					Timestamp::from_secs(1_772_000_000 + index as i64 * 86_400);
				let privacy = match index {
					12 => 2,
					13 => 3,
					14 => 4,
					_ => 1,
				};
				let name = format!("Week {index}");
				let mut video =
					StoredVideo::new(index, &name, privacy, created);
				if index == 113 {
					video.json["truncatedDescription"] = json!("");
				}
				if index % 2 == 0 {
					video.json["truncatedDescription"] =
						json!(format!("What we sowed in week {index}."));
				}
				// the newest is one the account's preferences hide
				if index == 114 {
					video.json["nsfw"] = json!(true);
				}
				video
			})
			.collect::<Vec<_>>();
		videos[14].json["blacklisted"] = json!(true);
		videos[14].json["blacklistedReason"] = json!("Not yours to show");
		Self(Arc::new(Mutex::new(Platform {
			videos,
			uploads: Vec::new(),
			tokens: 0,
			pieces: [1_000, 1_000],
			longest: 100_000,
			quota: 10_000_000,
			transcoding: 0,
			processing: 0,
			keeps: None,
			tells_range: true,
			has_two_factors: false,
			imports: false,
			lists_user: false,
			tells_expiry: true,
		})))
	}

	fn platform(&self) -> MutexGuard<'_, Platform> { self.0.lock().unwrap() }

	/// A video of two pieces and a bit, so its end is not the whole of it.
	fn film() -> Vec<u8> {
		(0..2_500).map(|index| (index % 251) as u8).collect()
	}

	async fn blob(name: &str, bytes: Vec<u8>) -> Blob {
		let blob = BlobStore::temp().blob(FwdPath::new(name).unwrap());
		blob.insert(bytes).await.unwrap();
		blob
	}

	async fn ids(&self) -> SocialMockIds {
		let posts = self
			.platform()
			.videos
			.iter()
			.rev()
			.filter(|video| video.is_public())
			.map(|video| SocialPostId::parse(&video.uuid).unwrap())
			.collect();
		SocialMockIds {
			posts,
			image: None,
			// one whose store serves no url
			video: Some(Self::blob("open-day.mp4", Self::film()).await),
			tells_lost: true,
		}
	}
}

impl Platform {
	fn reply(
		&mut self,
		parts: &RequestParts,
		body: &[u8],
	) -> Result<Response, Refusal> {
		let path = parts.url().path().clone();
		let path = path.iter().map(SmolStr::as_str).collect::<Vec<_>>();
		let Some(path) = path.strip_prefix(&["api", "v1"]) else {
			return Err(Refusal(404, "", "Not found"));
		};
		// 1. the two that are asked by nobody yet, a credential on either being
		// one sent where it need not be
		let authorization = parts.headers.first_raw("authorization");
		match (*parts.method(), path) {
			(HttpMethod::Get, ["oauth-clients", "local"]) => {
				authorization.xpect_none();
				let [id, secret] = CLIENT;
				return Self::json(
					&json!({"client_id": id, "client_secret": secret}),
				);
			}
			(HttpMethod::Post, ["users", "token"]) => {
				authorization.xpect_none();
				return self.sign_in(parts, body);
			}
			_ => {}
		}
		// 2. who asks
		let good = format!("Bearer mock-credential-token-{}", self.tokens);
		if self.tokens == 0 || authorization != Some(good.as_str()) {
			return Err(Refusal(
				401,
				"invalid_token",
				"Invalid token: access token is invalid",
			));
		}
		self.process();
		// 3. what
		match (*parts.method(), path) {
			(HttpMethod::Get, ["config"]) => {
				let [least, most] = self.pieces;
				Self::json(&json!({
					"serverVersion": "9.0.0",
					"client": {"videos": {"resumableUpload": {
						"minChunkSize": least, "maxChunkSize": most,
					}}},
				}))
			}
			(HttpMethod::Get, ["users", "me"]) => {
				let user = json!({"id": 42, "username": "gardener"});
				match self.lists_user {
					true => Self::json(&json!([user])),
					false => Self::json(&user),
				}
			}
			(HttpMethod::Get, ["users", "me", "videos"]) => {
				let mut videos = self.videos.clone();
				// no page gives the order of one not asked for, so the oldest
				// first is assumed
				if parts.get_param("sort") == Some("-createdAt") {
					videos.reverse();
				}
				Self::page(parts, videos)
			}
			(HttpMethod::Get, ["video-channels", CHANNEL]) => {
				Self::json(&json!({
					"id": CHANNEL_ID, "name": CHANNEL, "host": HOST,
					"displayName": "Talks of the garden",
				}))
			}
			(HttpMethod::Get, ["video-channels", CHANNEL, "videos"]) => {
				for video in &mut self.videos {
					video.look();
				}
				let mut videos = self
					.videos
					.iter()
					.filter(|video| video.is_listed())
					.cloned()
					.collect::<Vec<_>>();
				if parts.get_param("sort") == Some("-publishedAt") {
					videos.reverse();
					videos.sort_by(|a, b| b.time().cmp(a.time()));
				}
				Self::page(parts, videos)
			}
			(HttpMethod::Get, ["video-channels", ..]) => {
				Err(Refusal(404, "", "Video channel not found"))
			}
			(HttpMethod::Post, ["videos", "upload-resumable"]) => {
				self.open(parts, body)
			}
			(HttpMethod::Put, ["videos", "upload-resumable"]) => {
				self.upload(parts, body)
			}
			(HttpMethod::Delete, ["videos", "upload-resumable"]) => {
				self.cancel(parts)
			}
			(HttpMethod::Get, ["videos", id]) => {
				let video = self.video(id)?;
				video.look();
				Self::json(&video.json)
			}
			(HttpMethod::Get, ["videos", id, "source"]) => {
				let video = self.video(id)?;
				if video.filename.is_empty() {
					return Err(Refusal::NOT_FOUND);
				}
				Self::json(&json!({
					"inputFilename": video.filename, "size": video.bytes.len(),
				}))
			}
			(HttpMethod::Delete, ["videos", id]) => {
				let uuid = self.video(id)?.uuid.clone();
				self.videos.retain(|video| video.uuid != uuid);
				Response::from_status(StatusCode::NO_CONTENT).xok()
			}
			_ => Err(Refusal(404, "", "Not found")),
		}
	}

	fn json(json: &Json) -> Result<Response, Refusal> {
		Response::with_json(json).unwrap().xok()
	}

	/// "The object id, uuid or short uuid".
	fn video(&mut self, id: &str) -> Result<&mut StoredVideo, Refusal> {
		self.videos
			.iter_mut()
			.find(|video| {
				video.uuid == id
					|| video.json["shortUUID"] == id
					|| video.json["id"].to_string() == id
			})
			.ok_or(Refusal::NOT_FOUND)
	}

	/// By <https://docs.joinpeertube.org/api-rest-reference/api/session.html#operation-api-v1-users-token-post>.
	fn sign_in(
		&mut self,
		parts: &RequestParts,
		body: &[u8],
	) -> Result<Response, Refusal> {
		if parts.headers.first_raw("content-type")
			!= Some("application/x-www-form-urlencoded")
		{
			return Err(Refusal(
				400,
				"invalid_request",
				"Invalid request: content must be \
				 application/x-www-form-urlencoded",
			));
		}
		let form = Url::coerce(&format!(
			"?{}",
			String::from_utf8(body.to_vec()).unwrap()
		));
		let is = |name: &str, value: &str| form.get_param(name) == Some(value);
		if !is("grant_type", "password") {
			return Err(Refusal(
				400,
				"unsupported_grant_type",
				"Unsupported grant type",
			));
		}
		if !is("client_id", CLIENT[0]) || !is("client_secret", CLIENT[1]) {
			return Err(Refusal(400, "invalid_client", "Invalid client"));
		}
		// no page has it quote the password, which is the worst it could do
		if !is("username", USER) || !is("password", PASSWORD) {
			return Err(Refusal(
				400,
				"invalid_grant",
				"Invalid grant: mock-credential-wrong",
			));
		}
		if self.has_two_factors {
			return Err(Refusal(
				401,
				"missing_two_factor",
				"Missing two factor header",
			));
		}
		self.tokens += 1;
		let mut token = json!({
			"token_type": "Bearer",
			"access_token": format!("mock-credential-token-{}", self.tokens),
			"refresh_token": format!("mock-credential-refresh-{}", self.tokens),
			"refresh_token_expires_in": 1_209_600,
		});
		if self.tells_expiry {
			token["expires_in"] = json!(14_399);
		}
		Self::json(&token)
	}

	/// By <https://docs.joinpeertube.org/api-rest-reference/api/video.html#operation-api-v1-video-channels-channelhandle-videos-get>,
	/// "default: 15" and "maximum: 100".
	fn page(
		parts: &RequestParts,
		videos: Vec<StoredVideo>,
	) -> Result<Response, Refusal> {
		let number = |name: &str, default: usize| match parts.get_param(name) {
			None => Ok(default),
			Some(text) => text.parse::<usize>().map_err(|_| Refusal::INVALID),
		};
		let (start, count) = (number("start", 0)?, number("count", 15)?);
		let is_known = parts.url().params().iter().all(|entry| {
			matches!(
				entry.key.as_str(),
				"start" | "count" | "sort" | "nsfw" | "aiUsageOneOf"
			)
		});
		if count > 100 || !is_known {
			return Err(Refusal::INVALID);
		}
		// an account may hide any of these from its own lists, and this one
		// hides them all: "If not provided, the preference of the
		// authenticated user (`aiUsagesHidden`) is used". `both` is of
		// PeerTube's types, and what `true` alone leaves is assumed
		let nsfw = parts.get_param("nsfw");
		let usages = parts.get_params("aiUsageOneOf");
		let videos = videos
			.into_iter()
			.filter(|video| {
				let is_nsfw = video.json["nsfw"] == true;
				match nsfw {
					Some("both") => true,
					Some("true") => is_nsfw,
					_ => !is_nsfw,
				}
			})
			.filter(|video| {
				let usage = video.json["aiUsage"]["id"].to_string();
				usages.contains(&usage.as_str())
			})
			.collect::<Vec<_>>();
		let data = videos
			.iter()
			.skip(start)
			.take(count)
			.map(|video| &video.json)
			.collect::<Vec<_>>();
		Self::json(&json!({"total": videos.len(), "data": data}))
	}

	/// By <https://docs.joinpeertube.org/api-rest-reference/api/video.html#operation-api-v1-videos-upload-resumable-post>.
	fn open(
		&mut self,
		parts: &RequestParts,
		body: &[u8],
	) -> Result<Response, Refusal> {
		// 1. what it says of the file
		let header =
			|name: &str| parts.headers.first_raw(name).ok_or(Refusal::INVALID);
		let total = header("x-upload-content-length")?
			.parse::<usize>()
			.map_err(|_| Refusal::INVALID)?;
		if !header("x-upload-content-type")?.starts_with("video/") {
			return Err(Refusal(415, "", "This file is not supported"));
		}
		if total > self.longest {
			return Err(Refusal(
				413,
				"max_file_size_reached",
				"The video file is too large",
			));
		}
		let held = self
			.videos
			.iter()
			.map(|video| video.bytes.len())
			.sum::<usize>();
		if held + total > self.quota {
			return Err(Refusal(
				413,
				"quota_reached",
				"The user video quota is exceeded with this video.",
			));
		}
		// 2. and what it says of the video
		let about = serde_json::from_slice::<Json>(body)
			.map_err(|_| Refusal::INVALID)?;
		let is_known = about.as_object().is_some_and(|about| {
			about.iter().all(|(name, value)| {
				let chars = value.as_str().map(|text| text.chars().count());
				match name.as_str() {
					"name" => chars.is_some_and(|len| (3..=120).contains(&len)),
					"description" => {
						chars.is_some_and(|len| (3..=1_000).contains(&len))
					}
					"filename" => chars.is_some(),
					"channelId" => value == CHANNEL_ID,
					"privacy" => {
						value.as_u64().is_some_and(|id| (1..=5).contains(&id))
					}
					"waitTranscoding" => value.is_boolean(),
					// that a time gone by is refused is assumed
					"scheduleUpdate" => value["updateAt"]
						.as_str()
						.and_then(Timestamp::parse_rfc3339)
						.is_some_and(|at| at > Timestamp::now()),
					_ => false,
				}
			})
		});
		let is_whole = ["name", "channelId", "filename"]
			.iter()
			.all(|name| !about[*name].is_null());
		if !is_known || !is_whole {
			return Err(Refusal::INVALID);
		}
		// 3. one of the same name is the same upload, gone on with
		let id = format!("upload {}", about["filename"].as_str().unwrap());
		let is_new = !self.uploads.iter().any(|upload| upload.id == id);
		if is_new {
			self.uploads.push(Upload {
				id: id.clone(),
				about,
				total,
				bytes: Vec::new(),
				processing: None,
			});
		}
		let url =
			Url::coerce(&format!("//{HOST}/api/v1/videos/upload-resumable"))
				.with_param("upload_id", id);
		Response::from_status(match is_new {
			true => StatusCode::CREATED,
			false => StatusCode::OK,
		})
		.with_header("location", &url.to_string())
		.xok()
	}

	fn upload_of(&self, parts: &RequestParts) -> Result<usize, Refusal> {
		let id = parts.get_param("upload_id").ok_or(Refusal::INVALID)?;
		let index = self
			.uploads
			.iter()
			.position(|upload| upload.id == id)
			.ok_or(Refusal::NO_UPLOAD)?;
		match self.uploads[index].processing {
			Some(_) => {
				Err(Refusal(503, "", "The upload is already being processed"))
			}
			None => index.xok(),
		}
	}

	/// By <https://docs.joinpeertube.org/api-rest-reference/api/video.html#operation-api-v1-videos-upload-resumable-put>.
	fn upload(
		&mut self,
		parts: &RequestParts,
		body: &[u8],
	) -> Result<Response, Refusal> {
		let index = self.upload_of(parts)?;
		let least = self.pieces[0];
		let kept = self.keeps.take();
		let upload = &mut self.uploads[index];
		// 1. the bytes that come next
		let (first, last) = parts
			.headers
			.first_raw("content-range")
			.and_then(|range| range.strip_prefix("bytes "))
			.and_then(|range| range.split_once('/'))
			.filter(|(_, total)| total.parse() == Ok(upload.total))
			.and_then(|(range, _)| range.split_once('-'))
			.and_then(|(first, last)| {
				Some((
					first.parse::<usize>().ok()?,
					last.parse::<usize>().ok()?,
				))
			})
			.ok_or(Refusal::INVALID)?;
		if first != upload.bytes.len() || last + 1 - first != body.len() {
			return Err(Refusal(409, "", "The chunk doesn't match range"));
		}
		if last + 1 < upload.total && body.len() < least {
			return Err(Refusal(400, "", "The chunk is too small"));
		}
		let kept = kept.unwrap_or(body.len()).min(body.len());
		upload.bytes.extend_from_slice(&body[..kept]);
		if upload.bytes.len() < upload.total {
			let held = upload.bytes.len();
			let response = Response::from_status(StatusCode::new(308));
			return match self.tells_range {
				true => response
					.with_header("range", &format!("bytes=0-{}", held - 1)),
				false => response,
			}
			.xok();
		}
		// 2. what it makes of them, once they are whole
		if upload.about["name"] == "Spam" {
			self.uploads.remove(index);
			return Err(Refusal(403, "", "Video didn't pass upload filter"));
		}
		if upload.bytes == b"unreadable" {
			self.uploads.remove(index);
			return Err(Refusal(422, "", "The video is unreadable"));
		}
		upload.processing = Some(self.processing);
		let index = self.videos.len() + self.uploads.len() + 1_000;
		let video = self.make(index);
		Self::json(&json!({"video": {
			"id": video["id"], "uuid": video["uuid"],
			"shortUUID": video["shortUUID"],
		}}))
	}

	/// The video of the upload that is whole, numbered `index`, there at once
	/// where it takes no processing.
	fn make(&mut self, index: usize) -> Json {
		let upload = self
			.uploads
			.iter_mut()
			.find(|upload| upload.processing.is_some())
			.unwrap();
		let about = &mut upload.about;
		if about["number"].is_null() {
			about["number"] = json!(index);
		}
		let index = about["number"].as_u64().unwrap() as usize;
		let mut video = StoredVideo::new(
			index,
			about["name"].as_str().unwrap(),
			// what one that says nothing of it is, is assumed
			about["privacy"].as_u64().unwrap_or(3) as usize,
			Timestamp::now(),
		);
		video.json["truncatedDescription"] = about["description"].clone();
		video.json["scheduledUpdate"] = about["scheduleUpdate"].clone();
		video.json["waitTranscoding"] = about["waitTranscoding"].clone();
		if about["waitTranscoding"] == true {
			video.json["state"] = json!({"id": 2, "label": "To transcode"});
		}
		video.transcoding = self.transcoding;
		video.filename = about["filename"].as_str().unwrap().into();
		video.bytes = upload.bytes.clone();
		let json = video.json.clone();
		if upload.processing == Some(0) {
			// one imported from an address has no file of its own
			let mut imported = video.clone();
			imported.filename = String::new();
			imported.uuid = video.uuid.replace("9c9de5e8", "7b6cd4d7");
			imported.json["uuid"] = json!(imported.uuid);
			self.videos.push(video);
			self.videos.extend(self.imports.then_some(imported));
			self.uploads.retain(|upload| upload.processing != Some(0));
		}
		json
	}

	/// Processing comes on by each call.
	fn process(&mut self) {
		let Some(left) = self
			.uploads
			.iter_mut()
			.find_map(|upload| upload.processing.as_mut())
		else {
			return;
		};
		*left -= 1;
		if *left == 0 {
			self.make(0);
		}
	}

	/// By <https://docs.joinpeertube.org/api-rest-reference/api/video.html#operation-api-v1-videos-upload-resumable-delete>.
	fn cancel(&mut self, parts: &RequestParts) -> Result<Response, Refusal> {
		if parts.headers.first_raw("content-length") != Some("0") {
			return Err(Refusal::INVALID);
		}
		let index = self.upload_of(parts)?;
		self.uploads.remove(index);
		Response::from_status(StatusCode::NO_CONTENT).xok()
	}
}

impl VendorMock for PeerTubeMock {
	fn install(&self, app: &mut App) { app.add_plugins(PeerTubePlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			let answer = this.platform().reply(&parts, &body);
			answer.unwrap_or_else(|refusal| refusal.respond()).xok()
		})
	}

	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		match refusal {
			MockRefusal::LapsedToken => Refusal(
				401,
				"invalid_token",
				"Invalid token: access token has expired",
			),
			MockRefusal::Forbidden => Refusal(403, "", "Not allowed"),
			MockRefusal::NotFound => Refusal::NOT_FOUND,
			MockRefusal::Unavailable => Refusal(503, "", "Unavailable"),
			// https://docs.joinpeertube.org/api-rest-reference/api.html#rate-limits
			MockRefusal::Throttled { wait } => {
				return Refusal(429, "", "Too many requests, try again later.")
					.respond()
					.with_header("retry-after", &wait.as_secs().to_string())
					.xsome();
			}
			MockRefusal::QuotaSpent => Refusal(
				413,
				"quota_reached",
				"The user video quota is exceeded with this video.",
			),
			// a password has no scopes, and a page is a number
			MockRefusal::RefusedScope | MockRefusal::CursorExpired => {
				return None;
			}
		}
		.respond()
		.xsome()
	}

	/// Nothing here is watched.
	fn happen(&self, _: MockEvent) {}
}

const SCENE: &str = r#"
<PeerTubeAccount bx:ref="garden" name="garden" platform="https://videos.example.org" secret="login"/>
<Router>
	<PeerTube account=$entity:garden channel="garden_talks"/>
</Router>
"#;

fn transport(mock: &PeerTubeMock, password: &str) -> MockTransport {
	MockTransport::new(mock.clone())
		.with_trade("/api/v1/users/token")
		.with_secret("login", format!("{USER}:{password}\n"))
}

async fn with_scene<Fut>(
	mock: &PeerTubeMock,
	test: impl 'static + FnOnce(SocialClient, MockScene) -> Fut,
) where
	Fut: 'static + Future<Output = Result>,
{
	transport(mock, PASSWORD)
		.run(SCENE, |scene| async move {
			test(scene.handle::<SocialClient>().await?, scene).await
		})
		.await
		.unwrap();
}

fn film_post(text: &str, title: Option<&str>, video: Blob) -> SocialPost {
	SocialPost {
		text: text.into(),
		title: title.map(SmolStr::from),
		embed: Some(SocialEmbed::Video(video)),
	}
}

fn kind(err: &BevyError) -> ApiFailureKind {
	err.downcast_ref::<ApiError>().unwrap().failure.kind
}

#[beet::test(timeout_ms = 60_000)]
async fn conforms() {
	let mock = PeerTubeMock::new();
	let ids = mock.ids().await;
	with_scene(&mock, |social, scene| async move {
		SocialClient::run(social, scene.mock.clone(), ids).await
	})
	.await;
}

/// Signed in once however much is asked, and a password that is refused is
/// quoted by nothing.
#[beet::test]
async fn signs_in_by_a_password() {
	let mock = PeerTubeMock::new();
	let state = mock.clone();
	with_scene(&mock, async move |social, _| {
		for _ in 0..2 {
			social.list(None).await?;
		}
		state.platform().tokens.xpect_eq(1);
		OK
	})
	.await;
	// one that says nothing of when it lapses, every field being optional
	let mock = PeerTubeMock::new();
	mock.platform().tells_expiry = false;
	let state = mock.clone();
	with_scene(&mock, async move |social, _| {
		for _ in 0..2 {
			social.list(None).await?;
		}
		state.platform().tokens.xpect_eq(1);
		OK
	})
	.await;
	let mock = PeerTubeMock::new();
	let refused = async |mock: &PeerTubeMock, password: &str| {
		transport(mock, password)
			.run(SCENE, async |scene| {
				let social = scene.handle::<SocialClient>().await?;
				let err = social.list(None).await.unwrap_err();
				kind(&err).xpect_eq(ApiFailureKind::Unauthorized);
				err.to_string().xok()
			})
			.await
			.unwrap()
	};
	refused(&mock, "mock-credential-wrong")
		.await
		.xnot()
		.xpect_contains("mock-credential");
	mock.platform().has_two_factors = true;
	refused(&mock, PASSWORD).await.xpect_contains("two factors");
}

/// Whose it is, whichever of the two ways the pages have it.
#[beet::test]
async fn says_whose_it_is() {
	for lists_user in [false, true] {
		let mock = PeerTubeMock::new();
		mock.platform().lists_user = lists_user;
		transport(&mock, PASSWORD)
			.run(SCENE, async |scene| {
				let account = scene
					.world()
					.with_state::<Query<&VendorAccount>, _>(|query| {
						query.iter().next().cloned()
					})
					.await
					.unwrap();
				account
					.check()
					.await?
					.id
					.xpect_eq(Some("gardener@videos.example.org".into()));
				OK
			})
			.await
			.unwrap();
	}
}

/// A video arrives whole, by pieces of which none before the last makes
/// anything, is called what it should be, and is public once it can be
/// watched.
#[beet::test]
async fn publishes_a_video_whole() {
	let mock = PeerTubeMock::new();
	mock.platform().transcoding = 2;
	let state = mock.clone();
	with_scene(&mock, async move |social, _| {
		let film = PeerTubeMock::film();
		let video = PeerTubeMock::blob("talks/open.mp4", film.clone()).await;
		let post = film_post("Come along\n\nBring boots.", None, video);
		let count = state.platform().videos.len();
		let prepared = social.prepare(post, PublishTime::Now).await?;
		state.platform().uploads[0].bytes.len().xpect_eq(2_000);
		state.platform().videos.len().xpect_eq(count);
		let receipt = social.publish(prepared, CallToken::mint()).await?;
		receipt.state.xpect_eq(SocialPostState::Processing);
		let uuid = {
			let platform = state.platform();
			let made = platform.videos.last().unwrap();
			made.bytes.as_slice().xpect_eq(film.as_slice());
			made.json["name"].xpect_eq(json!("Come along"));
			made.json["truncatedDescription"]
				.xpect_eq(json!("Come along\n\nBring boots."));
			made.filename.as_str().xpect_contains("open-");
			made.filename.ends_with(".mp4").xpect_true();
			made.uuid.clone()
		};
		receipt.id.as_str().xpect_eq(uuid.as_str());
		let newest = async || -> Result<SocialPostId> {
			social.list(None).await?.items.remove(0).id.xok()
		};
		newest().await?.xpect_not_eq(receipt.id.clone());
		let url = format!("https://{HOST}/videos/watch/{uuid}");
		social
			.settled(receipt.id.clone(), Duration::from_secs(5))
			.await?
			.xpect_eq(SocialPostState::Published {
				url: Some(Url::parse(url)?),
			});
		newest().await?.xpect_eq(receipt.id);
		OK
	})
	.await;
}

/// The answer to the last piece being lost, or that piece itself refused, the
/// video is looked for, however long it takes to be there, and there is one.
#[beet::test(timeout_ms = 30_000)]
async fn a_lost_answer_is_looked_for() {
	for (fault, processing) in [
		(MockFault::LoseReply, 0),
		(MockFault::LoseReply, 3),
		(MockFault::Malformed, 0),
		(MockFault::Refuse(MockRefusal::Unavailable), 0),
	] {
		let mock = PeerTubeMock::new();
		mock.platform().processing = processing;
		let state = mock.clone();
		with_scene(&mock, async move |social, scene| {
			let count = state.platform().videos.len();
			// others of the same name, one uploaded before and one imported after
			let film = async || {
				let video = PeerTubeMock::blob("a.mp4", b"small".to_vec());
				film_post("A film", Some("Sowing"), video.await)
			};
			state.platform().processing = 0;
			let other = social
				.post(film().await, PublishTime::Now, CallToken::mint())
				.await?;
			state.platform().processing = processing;
			state.platform().imports = true;
			let prepared =
				social.prepare(film().await, PublishTime::Now).await?;
			scene.mock.fail_next(fault);
			let receipt = social.publish(prepared, CallToken::mint()).await?;
			let platform = state.platform();
			platform.videos.len().xpect_eq(count + 3);
			let made = &platform.videos[count + 1];
			receipt.id.as_str().xpect_eq(made.uuid.as_str());
			receipt.id.xpect_not_eq(other.id);
			OK
		})
		.await;
	}
}

/// What the platform holds of a piece is what its `Range` says, or all of it
/// where it says nothing, and the rest is sent.
#[beet::test]
async fn sends_what_is_not_held() {
	for (tells_range, keeps) in [(true, Some(400)), (false, None)] {
		let mock = PeerTubeMock::new();
		mock.platform().tells_range = tells_range;
		mock.platform().pieces = [0, 1_000];
		let state = mock.clone();
		with_scene(&mock, async move |social, _| {
			let film = PeerTubeMock::film();
			let video = PeerTubeMock::blob("part.mp4", film.clone()).await;
			// with nothing said of it but what it is called
			let post = film_post("", Some("Come along"), video);
			state.platform().keeps = keeps;
			let prepared = social.prepare(post, PublishTime::Now).await?;
			state.platform().uploads[0].bytes.len().xpect_eq(2_000);
			state.platform().keeps = keeps;
			social.publish(prepared, CallToken::mint()).await?;
			let platform = state.platform();
			let made = platform.videos.last().unwrap();
			made.bytes.as_slice().xpect_eq(film.as_slice());
			OK
		})
		.await;
	}
}

/// A piece taken though its answer was lost is out of place when it is sent
/// again, so the upload begins anew and the first is canceled.
#[beet::test(timeout_ms = 30_000)]
async fn begins_again_where_a_piece_is_out_of_place() {
	let mock = PeerTubeMock::new();
	let state = mock.clone();
	with_scene(&mock, async move |social, scene| {
		let film = PeerTubeMock::film();
		let video = PeerTubeMock::blob("part.mp4", film.clone()).await;
		social.list(None).await?;
		// past the channel, the config and the upload's opening
		scene.mock.fail_after(3, MockFault::LoseReply);
		let post = film_post("Come along", None, video);
		social
			.post(post, PublishTime::Now, CallToken::mint())
			.await?;
		let platform = state.platform();
		platform.uploads.len().xpect_eq(0);
		let made = platform.videos.last().unwrap();
		made.bytes.as_slice().xpect_eq(film.as_slice());
		OK
	})
	.await;
}

/// One discarded leaves nothing, twice as much as once.
#[beet::test]
async fn discards_an_upload() {
	let mock = PeerTubeMock::new();
	let state = mock.clone();
	with_scene(&mock, async move |social, _| {
		let video = PeerTubeMock::blob("a.mp4", PeerTubeMock::film()).await;
		let post = film_post("Come along", None, video);
		let prepared = social.prepare(post, PublishTime::Now).await?;
		state.platform().uploads.len().xpect_eq(1);
		social.discard(prepared.clone()).await?;
		state.platform().uploads.len().xpect_eq(0);
		social.discard(prepared.clone()).await?;
		let err = social
			.publish(prepared, CallToken::mint())
			.await
			.unwrap_err();
		kind(&err).xpect_eq(ApiFailureKind::NotFound);
		OK
	})
	.await;
}

/// A removal whose answer was lost is done where the video is gone.
#[beet::test]
async fn removes_a_video() {
	for fault in [
		None,
		Some(MockFault::LoseReply),
		Some(MockFault::Refuse(MockRefusal::Unavailable)),
	] {
		with_scene(&PeerTubeMock::new(), async move |social, scene| {
			let id = social.list(None).await?.items.remove(0).id;
			if let Some(fault) = fault {
				scene.mock.fail_next(fault);
			}
			social.remove(id.clone()).await?;
			for err in [
				social.status(id.clone()).await.unwrap_err(),
				social.remove(id).await.unwrap_err(),
			] {
				kind(&err).xpect_eq(ApiFailureKind::NotFound);
			}
			OK
		})
		.await;
	}
}

/// A video with no text is listed by its name, and one blocked says so.
#[beet::test]
async fn reads_what_a_channel_holds() {
	with_scene(&PeerTubeMock::new(), async move |social, _| {
		let newest = social.list(None).await?.items;
		newest[0]
			.text
			.as_str()
			.xpect_eq("What we sowed in week 114.");
		newest[1].text.as_str().xpect_eq("Week 113");
		social.status(SocialPostId::parse("15")?).await?.xpect_eq(
			SocialPostState::Rejected(
				"blocked by the platform: Not yours to show".into(),
			),
		);
		OK
	})
	.await;
}

/// Why each post was refused, those known to be before anybody is asked.
#[beet::test]
async fn says_why_a_post_is_refused() {
	let mock = PeerTubeMock::new();
	let state = mock.clone();
	with_scene(&mock, async move |social, scene| {
		let reason = |answer: Result| {
			answer
				.unwrap_err()
				.downcast_ref::<SocialRefused>()
				.unwrap()
				.reason
				.clone()
		};
		let blob = |name, bytes: &[u8]| PeerTubeMock::blob(name, bytes.into());
		// 1. by nobody but this
		let asked = scene.mock.calls().len();
		let long = "a".repeat(121);
		for (text, title, file, expected) in [
			("Shed", None, "shed.png", SocialRefusal::Media),
			("", None, "a.mp4", SocialRefusal::NotAllowed),
			("Hi", None, "a.mp4", SocialRefusal::NotAllowed),
			("Hi", Some("Peas"), "a.mp4", SocialRefusal::NotAllowed),
			(long.as_str(), None, "a.mp4", SocialRefusal::NotAllowed),
		] {
			let post = film_post(text, title, blob(file, b"a").await);
			reason(social.check(&post, PublishTime::Now)).xpect_eq(expected);
		}
		let empty = film_post("Empty", None, blob("a.mp4", b"").await);
		let prepared = social.prepare(empty, PublishTime::Now).await;
		reason(prepared.map(drop)).xpect_eq(SocialRefusal::Media);
		scene.mock.calls().len().xpect_eq(asked);
		// 2. by the platform
		let count = state.platform().videos.len();
		state.platform().quota = 50_000;
		for (text, file, bytes, expected) in [
			("Large", "a.mp4", vec![0; 100_001], SocialRefusal::Media),
			("Many", "a.mp4", vec![0; 60_000], SocialRefusal::Quota),
			("Odd", "a.unheard", vec![0; 10], SocialRefusal::Media),
			("Spam", "a.mp4", vec![0; 10], SocialRefusal::NotAllowed),
			(
				"Blur",
				"a.mp4",
				b"unreadable".to_vec(),
				SocialRefusal::Media,
			),
		] {
			let post = film_post(text, None, blob(file, &bytes).await);
			let refused = social
				.post(post, PublishTime::Now, CallToken::mint())
				.await
				.map(drop);
			reason(refused).xpect_eq(expected);
		}
		state.platform().videos.len().xpect_eq(count);
		OK
	})
	.await;
}
