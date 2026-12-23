//! [`YouTubeMock`], answering as the
//! [reference](https://developers.google.com/youtube/v3/docs) and the guide to
//! [resumable uploads](https://developers.google.com/youtube/v3/guides/using_resumable_upload_protocol)
//! have each method, its refusals of the form
//! [Errors](https://developers.google.com/youtube/v3/docs/core_errors) gives.
//! What no page says is marked `assumed`.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;

/// The channel of a community garden.
#[derive(Clone)]
struct YouTubeMock(Arc<Mutex<Channel>>);

#[derive(Default)]
struct Channel {
	/// The newest last.
	videos: Vec<StoredVideo>,
	sessions: Vec<Session>,
	/// The most it holds of the next part sent, as of one cut short.
	keeps: Option<usize>,
	/// Whether the account signed in has no channel.
	is_unlinked: bool,
}

struct StoredVideo {
	id: String,
	snippet: Json,
	status: Json,
	/// When it was uploaded.
	created: Timestamp,
	/// When everybody could see it.
	published: Timestamp,
	/// How often it is said to be `uploaded` before it is `processed`.
	processing: usize,
	bytes: Vec<u8>,
}

/// An upload, at the address ending in its place among them.
struct Session {
	about: Json,
	total: usize,
	media_type: String,
	bytes: Vec<u8>,
	/// The video it made.
	video: Option<String>,
}

#[derive(Debug, Clone, Copy)]
struct Refusal(u16, &'static str, &'static str);

impl Refusal {
	const INVALID: Self = Self(
		400,
		"badRequest",
		"The API request was invalid or improperly formed.",
	);
	const NOT_FOUND: Self = Self(
		404,
		"videoNotFound",
		"The video that you are trying to delete can't be found.",
	);

	fn respond(&self) -> Response {
		let Self(code, reason, message) = self;
		Response::with_json(&json!({"error": {
			"errors": [{
				"domain": "youtube.video", "reason": reason, "message": message,
			}],
			"code": code, "message": message,
		}}))
		.unwrap()
		.with_status(StatusCode::new(*code))
	}
}

impl StoredVideo {
	fn is_public(&self) -> bool { self.status["privacyStatus"] == "public" }

	/// The parts of it that are asked for.
	fn json(&self, parts: &str) -> Json {
		let mut video = json!({"kind": "youtube#video", "id": self.id});
		for part in parts.split(',') {
			video[part] = match part {
				"snippet" => self.snippet.clone(),
				"status" => self.status.clone(),
				_ => continue,
			};
		}
		video
	}
}

impl YouTubeMock {
	const UPLOADS: &'static str = "UUgardenersOfTheMill";
	/// The most a page holds, however many are asked for.
	const PAGE: usize = 4;
	const CHUNK: usize = 256 * 1024;

	/// Ten public videos and two that nobody else sees.
	fn new() -> Self {
		let mut channel = Channel::default();
		for index in 0..12 {
			let is_public = !matches!(index, 3 | 7);
			let created = Timestamp::from_secs(1_772_000_000 + index * 86_400);
			channel.videos.push(StoredVideo {
				id: format!("vid-{index:07}"),
				snippet: json!({
					"title": format!("Week {index}"),
					"description": format!("What we sowed in week {index}."),
				}),
				status: json!({
					"uploadStatus": "processed",
					"privacyStatus": match is_public {
						true => "public",
						false => "private",
					},
				}),
				created,
				// one that waited comes out after the next was uploaded
				published: match index {
					5 => created + Duration::from_secs(90_000),
					_ => created,
				},
				processing: 0,
				bytes: Vec::new(),
			});
		}
		Self(Arc::new(Mutex::new(channel)))
	}

	fn channel(&self) -> MutexGuard<'_, Channel> { self.0.lock().unwrap() }

	/// A video of two parts and a bit, so its end is not the whole of it.
	fn film() -> Vec<u8> {
		(0..2 * Self::CHUNK + 1000)
			.map(|index| (index % 251) as u8)
			.collect()
	}

	async fn ids(&self) -> SocialMockIds {
		let channel = self.channel();
		let mut videos = channel
			.videos
			.iter()
			.filter(|video| video.is_public())
			.collect::<Vec<_>>();
		videos.sort_by_key(|video| core::cmp::Reverse(video.published));
		let posts = videos
			.into_iter()
			.map(|video| SocialPostId::parse(&video.id).unwrap())
			.collect();
		drop(channel);
		SocialMockIds {
			posts,
			image: None,
			// one whose store serves no url
			video: Some(Self::blob("open-day.mp4", Self::film()).await),
			tells_lost: true,
		}
	}

	async fn blob(name: &str, bytes: Vec<u8>) -> Blob {
		let blob = BlobStore::temp().blob(FwdPath::new(name).unwrap());
		blob.insert(bytes).await.unwrap();
		blob
	}

	fn reply(
		&self,
		parts: &RequestParts,
		body: &[u8],
	) -> Result<Response, Refusal> {
		let mut channel = self.channel();
		let path = parts
			.url()
			.path()
			.iter()
			.map(SmolStr::as_str)
			.collect::<Vec<_>>()
			.join("/");
		let param = |name: &str| parts.get_param(name).ok_or(Refusal::INVALID);
		let json = match (*parts.method(), path.as_str()) {
			(HttpMethod::Get, "oauth2/v2/userinfo") => {
				json!({"id": "1100", "email": "ann@example.com"})
			}
			(HttpMethod::Get, "youtube/v3/channels") => {
				if param("mine")? != "true"
					|| param("part")? != "contentDetails"
				{
					return Err(Refusal::INVALID);
				}
				// https://developers.google.com/youtube/v3/docs/errors
				if channel.is_unlinked {
					return Err(Refusal(
						401,
						"youtubeSignupRequired",
						"Unauthorized",
					));
				}
				json!({"items": [{
					"kind": "youtube#channel",
					"contentDetails": {
						"relatedPlaylists": {
							"likes": "", "uploads": Self::UPLOADS,
						},
					},
				}]})
			}
			(HttpMethod::Get, "youtube/v3/playlistItems") => {
				if param("playlistId")? != Self::UPLOADS {
					return Err(Refusal(
						404,
						"playlistNotFound",
						"The playlist cannot be found.",
					));
				}
				channel.page(parts)?
			}
			(HttpMethod::Get, "youtube/v3/videos") => {
				let (id, parts) = (param("id")?, param("part")?);
				let mut items = Vec::new();
				// "Invalid or inaccessible" ones are left out
				for video in &mut channel.videos {
					if video.id == id {
						items.push(video.json(parts));
						if video.processing > 0 {
							video.processing -= 1;
						} else {
							video.status["uploadStatus"] = "processed".into();
						}
					}
				}
				json!({ "items": items })
			}
			(HttpMethod::Delete, "youtube/v3/videos") => {
				let id = param("id")?;
				let index = channel
					.videos
					.iter()
					.position(|video| video.id == id)
					.ok_or(Refusal::NOT_FOUND)?;
				channel.videos.remove(index);
				return Ok(Response::from_status(StatusCode::NO_CONTENT));
			}
			(HttpMethod::Post, "upload/youtube/v3/videos") => {
				return channel.open(parts, body);
			}
			(HttpMethod::Put, "upload/youtube/v3/videos") => {
				return channel.upload(parts, body);
			}
			_ => return Err(Refusal::INVALID),
		};
		Response::with_json(&json).unwrap().xok()
	}
}

impl Channel {
	/// By <https://developers.google.com/youtube/v3/docs/playlistItems/list>,
	/// the newest first, which is assumed.
	fn page(&self, parts: &RequestParts) -> Result<Json, Refusal> {
		let start = match parts.get_param("pageToken") {
			Some(token) => token
				.strip_prefix("CAUQ")
				.and_then(|start| start.parse::<usize>().ok())
				.ok_or(Refusal::INVALID)?,
			None => 0,
		};
		let asked = parts
			.get_param("maxResults")
			.and_then(|asked| asked.parse::<usize>().ok())
			.filter(|asked| *asked <= 50)
			.ok_or(Refusal::INVALID)?;
		let page = asked.min(YouTubeMock::PAGE);
		let items = self
			.videos
			.iter()
			.rev()
			.skip(start)
			.take(page)
			.map(|video| {
				json!({
					"kind": "youtube#playlistItem",
					"snippet": {
						"publishedAt": video.created.format_iso8601(),
						"title": video.snippet["title"],
						"description": video.snippet["description"],
					},
					"contentDetails": {
						"videoId": video.id,
						"videoPublishedAt": video.published.format_iso8601(),
					},
					"status": {
						"privacyStatus": video.status["privacyStatus"],
					},
				})
			})
			.collect::<Vec<_>>();
		let mut answer = json!({ "items": items });
		if start + page < self.videos.len() {
			answer["nextPageToken"] = format!("CAUQ{}", start + page).into();
		}
		answer.xok()
	}

	/// Begin an upload, the guide's step 1.
	fn open(
		&mut self,
		parts: &RequestParts,
		body: &[u8],
	) -> Result<Response, Refusal> {
		// 1. what it says of the file
		let header =
			|name: &str| parts.headers.first_raw(name).ok_or(Refusal::INVALID);
		let total = header("x-upload-content-length")?
			.parse()
			.map_err(|_| Refusal::INVALID)?;
		let media_type = header("x-upload-content-type")?.to_string();
		let is_taken = media_type.starts_with("video/")
			|| media_type == "application/octet-stream";
		if parts.get_param("uploadType") != Some("resumable")
			|| parts.get_param("part") != Some("snippet,status")
			|| !is_taken
		{
			return Err(Refusal::INVALID);
		}
		// 2. and what it says of the video
		let about = serde_json::from_slice::<Json>(body)
			.map_err(|_| Refusal::INVALID)?;
		let is_text = |name: &str, most: usize| {
			about["snippet"][name].as_str().is_some_and(|text| {
				text.chars().count() <= most && !text.contains(['<', '>'])
			})
		};
		if !is_text("title", 100) || about["snippet"]["title"] == "" {
			return Err(Refusal(
				400,
				"invalidTitle",
				"The request metadata specifies an invalid or empty video \
				 title.",
			));
		}
		if !is_text("description", 5000) {
			return Err(Refusal(
				400,
				"invalidDescription",
				"The request metadata specifies an invalid video description.",
			));
		}
		// "It can be set only if the privacy status of the video is private"
		if !about["status"]["publishAt"].is_null()
			&& about["status"]["privacyStatus"] != "private"
		{
			return Err(Refusal(
				400,
				"invalidPublishAt",
				"The request metadata specifies an invalid scheduled publishing \
				 time.",
			));
		}
		self.sessions.push(Session {
			about,
			total,
			media_type,
			bytes: Vec::new(),
			video: None,
		});
		Response::ok()
			.with_header(
				"location",
				&format!(
					"https://www.googleapis.com/upload/youtube/v3/videos?uploadType=\
				 resumable&upload_id=xa298sd_{}&part=snippet,status",
					self.sessions.len() - 1
				),
			)
			.xok()
	}

	/// The guide's steps 3 and 4, and "Upload a file in chunks".
	fn upload(
		&mut self,
		parts: &RequestParts,
		body: &[u8],
	) -> Result<Response, Refusal> {
		let index = parts
			.get_param("upload_id")
			.and_then(|id| id.strip_prefix("xa298sd_"))
			.and_then(|id| id.parse::<usize>().ok())
			.filter(|index| *index < self.sessions.len())
			.ok_or(Refusal(404, "notFound", "Not Found"))?;
		let session = &mut self.sessions[index];
		let (range, total) = parts
			.headers
			.first_raw("content-range")
			.and_then(|range| range.strip_prefix("bytes "))
			.and_then(|range| range.split_once('/'))
			.ok_or(Refusal::INVALID)?;
		if total.parse() != Ok(session.total) {
			return Err(Refusal::INVALID);
		}
		// 1. how far it is, "the same response that it sent when the upload
		// originally completed" where it is over
		if range == "*" {
			let made = session.video.clone();
			return match made {
				Some(id) => self.made(&id),
				None => Self::incomplete(&self.sessions[index]).xok(),
			};
		}
		// 2. the bytes that come next, of a multiple of 256 KB but for the last
		let (first, last) = range
			.split_once('-')
			.and_then(|(first, last)| {
				Some((
					first.parse::<usize>().ok()?,
					last.parse::<usize>().ok()?,
				))
			})
			.ok_or(Refusal::INVALID)?;
		let is_last = last + 1 == session.total;
		let is_next = first == session.bytes.len()
			&& last + 1 - first == body.len()
			&& (is_last || body.len() % YouTubeMock::CHUNK == 0);
		let media_type = parts.headers.first_raw("content-type");
		if session.video.is_some()
			|| !is_next
			|| media_type != Some(session.media_type.as_str())
		{
			return Err(Refusal::INVALID);
		}
		// "Don't assume that the server received all (or none) of the bytes"
		let kept = self.keeps.take().unwrap_or(body.len()).min(body.len());
		session.bytes.extend_from_slice(&body[..kept]);
		if !is_last || kept < body.len() {
			return Self::incomplete(session).xok();
		}
		// 3. the video, once it is whole
		let id = format!("vid-{:07}", 100 + index);
		session.video = Some(id.clone());
		let mut status = session.about["status"].clone();
		status["uploadStatus"] = "uploaded".into();
		let video = StoredVideo {
			id: id.clone(),
			snippet: session.about["snippet"].clone(),
			status,
			created: Timestamp::now(),
			published: Timestamp::now(),
			processing: 1,
			bytes: session.bytes.clone(),
		};
		self.videos.push(video);
		self.made(&id)
	}

	fn made(&self, id: &str) -> Result<Response, Refusal> {
		let video = self
			.videos
			.iter()
			.find(|video| video.id == id)
			.ok_or(Refusal::NOT_FOUND)?;
		Response::with_json(&video.json("snippet,status"))
			.unwrap()
			.with_status(StatusCode::CREATED)
			.xok()
	}

	/// "If nothing has been uploaded yet, the API response won't include the
	/// `Range` header."
	fn incomplete(session: &Session) -> Response {
		let response = Response::from_status(StatusCode::new(308));
		match session.bytes.len() {
			0 => response,
			held => {
				response.with_header("range", &format!("bytes=0-{}", held - 1))
			}
		}
	}
}

impl VendorMock for YouTubeMock {
	fn install(&self, app: &mut App) { app.add_plugins(GooglePlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let is_known = request
				.headers
				.first_raw("authorization")
				.is_some_and(|sent| sent.contains(MockTransport::CREDENTIAL));
			if !is_known {
				return this
					.refuse(&request, MockRefusal::LapsedToken)
					.unwrap()
					.xok();
			}
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			match this.reply(&parts, &body) {
				Ok(response) => response,
				Err(refusal) => refusal.respond(),
			}
			.xok()
		})
	}

	/// The details of a refused scope are as
	/// <https://github.com/googleapis/googleapis/blob/master/google/api/error_reason.proto>
	/// has them.
	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		let refused = match refusal {
			MockRefusal::LapsedToken => Refusal(
				401,
				"authError",
				"The authorization credentials provided for the request are \
				 invalid.",
			),
			MockRefusal::RefusedScope => {
				return Response::with_json(&json!({"error": {
					"code": 403,
					"message": "Request had insufficient authentication scopes.",
					"errors": [{
						"domain": "global", "reason": "insufficientPermissions",
						"message": "Insufficient Permission",
					}],
					"details": [{
						"@type": "type.googleapis.com/google.rpc.ErrorInfo",
						"reason": "ACCESS_TOKEN_SCOPE_INSUFFICIENT",
						"domain": "googleapis.com",
					}],
				}}))
				.unwrap()
				.with_status(StatusCode::FORBIDDEN)
				.xsome();
			}
			MockRefusal::Forbidden => Refusal(
				403,
				"forbidden",
				"The requested operation is forbidden and cannot be completed.",
			),
			MockRefusal::NotFound => Refusal::NOT_FOUND,
			MockRefusal::Unavailable => Refusal(
				503,
				"backendError",
				"A backend service is temporarily unavailable.",
			),
			// a `403` as https://developers.google.com/youtube/v3/docs/errors has
			MockRefusal::Throttled { .. } => Refusal(
				403,
				"rateLimitExceeded",
				"Too many requests have been sent within a given time span.",
			),
			MockRefusal::QuotaSpent => Refusal(
				403,
				"quotaExceeded",
				"The requested operation requires more resources than the quota \
				 allows.",
			),
			MockRefusal::CursorExpired => return None,
		};
		refused.respond().xsome()
	}

	/// Nothing here is watched.
	fn happen(&self, _: MockEvent) {}
}

async fn with_scene<Fut>(
	mock: &YouTubeMock,
	test: impl 'static + FnOnce(SocialClient, MockScene) -> Fut,
) where
	Fut: 'static + Future<Output = Result>,
{
	MockTransport::new(mock.clone())
		.run(
			r#"
<GoogleAccount bx:ref="garden" name="garden"
	client_id="1234.apps.googleusercontent.com" secret="GARDEN_GOOGLE"/>
<Router>
	<YouTube account=$entity:garden/>
</Router>
"#,
			|scene| async move {
				test(scene.handle::<SocialClient>().await?, scene).await
			},
		)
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

#[beet::test(timeout_ms = 30_000)]
async fn conforms() {
	let mock = YouTubeMock::new();
	let ids = mock.ids().await;
	with_scene(&mock, |social, scene| async move {
		SocialClient::run(social, scene.mock.clone(), ids).await
	})
	.await;
}

/// A video arrives whole, in two parts of which the first makes nothing, is
/// called what it should be, is processed and is then public.
#[beet::test]
async fn publishes_a_video_whole() {
	let mock = YouTubeMock::new();
	let state = mock.clone();
	with_scene(&mock, async move |social, _| {
		let video = YouTubeMock::blob("open.mp4", YouTubeMock::film()).await;
		let post = film_post("Come along\n\nBring boots.", None, video);
		let prepared = social.prepare(post, PublishTime::Now).await?;
		state.channel().sessions[0]
			.bytes
			.len()
			.xpect_eq(2 * YouTubeMock::CHUNK);
		state.channel().videos.len().xpect_eq(12);
		let receipt = social.publish(prepared, CallToken::mint()).await?;
		receipt.state.xpect_eq(SocialPostState::Processing);
		{
			let channel = state.channel();
			let made = channel.videos.last().unwrap();
			made.bytes.xpect_eq(YouTubeMock::film());
			made.snippet["title"].xpect_eq(json!("Come along"));
			made.snippet["description"]
				.xpect_eq(json!("Come along\n\nBring boots."));
		}
		let url = format!("https://www.youtube.com/watch?v={}", receipt.id);
		social
			.settled(receipt.id, Duration::from_secs(5))
			.await?
			.xpect_eq(SocialPostState::Published {
				url: Some(Url::parse(url)?),
			});
		OK
	})
	.await;
}

/// The answer to the last part being lost, or that part itself refused, YouTube
/// is asked which, and there is one video.
#[beet::test]
async fn a_lost_answer_is_asked_for_again() {
	for fault in [
		MockFault::LoseReply,
		MockFault::Malformed,
		MockFault::Refuse(MockRefusal::Unavailable),
	] {
		let mock = YouTubeMock::new();
		let state = mock.clone();
		with_scene(&mock, async move |social, scene| {
			let video = YouTubeMock::blob("a.mp4", b"small".to_vec()).await;
			let post = film_post("A film", Some("Sowing"), video);
			let prepared = social.prepare(post, PublishTime::Now).await?;
			scene.mock.fail_next(fault);
			let receipt = social.publish(prepared, CallToken::mint()).await?;
			let channel = state.channel();
			channel.videos.len().xpect_eq(13);
			receipt
				.id
				.as_str()
				.xpect_eq(channel.videos.last().unwrap().id.as_str());
			OK
		})
		.await;
	}
}

/// What YouTube holds of a part is what its `Range` says, and the rest is sent
/// again.
#[beet::test]
async fn sends_again_what_was_not_held() {
	let mock = YouTubeMock::new();
	let state = mock.clone();
	with_scene(&mock, async move |social, _| {
		let video = YouTubeMock::blob("part.mp4", YouTubeMock::film()).await;
		let post = film_post("Come along", None, video);
		state.channel().keeps = Some(YouTubeMock::CHUNK);
		let prepared = social.prepare(post, PublishTime::Now).await?;
		state.channel().sessions[0]
			.bytes
			.len()
			.xpect_eq(2 * YouTubeMock::CHUNK);
		state.channel().keeps = Some(500);
		social.publish(prepared, CallToken::mint()).await?;
		let channel = state.channel();
		channel.videos.len().xpect_eq(13);
		channel
			.videos
			.last()
			.unwrap()
			.bytes
			.xpect_eq(YouTubeMock::film());
		OK
	})
	.await;
}

/// An account with no channel is told so, and not that its sign in lapsed.
#[beet::test]
async fn an_account_without_a_channel_is_told_so() {
	let mock = YouTubeMock::new();
	mock.channel().is_unlinked = true;
	with_scene(&mock, async move |social, _| {
		let err = social.list(None).await.unwrap_err();
		let failure = &err.downcast_ref::<ApiError>().unwrap().failure;
		failure.kind.xpect_eq(ApiFailureKind::Forbidden);
		failure.message.as_str().xpect_contains("youtube.com");
		OK
	})
	.await;
}

/// An id YouTube knows nothing of is left out of its answer, and is missing.
#[beet::test]
async fn a_removed_video_is_missing() {
	with_scene(&YouTubeMock::new(), async move |social, _| {
		let id = SocialPostId::parse("vid-0000001")?;
		social.remove(id.clone()).await?;
		social
			.status(id)
			.await
			.unwrap_err()
			.downcast_ref::<ApiError>()
			.unwrap()
			.failure
			.kind
			.xpect_eq(ApiFailureKind::NotFound);
		OK
	})
	.await;
}

/// Why each post was refused, those known to be before anybody is asked.
#[beet::test]
async fn says_why_a_post_is_refused() {
	with_scene(&YouTubeMock::new(), async move |social, scene| {
		let reason = |answer: Result| {
			answer
				.unwrap_err()
				.downcast_ref::<SocialRefused>()
				.unwrap()
				.reason
				.clone()
		};
		let blob = |name| YouTubeMock::blob(name, Vec::new());
		let asked = scene.mock.calls().len();
		for (post, expected) in [
			(
				film_post("Shed", None, blob("shed.png").await),
				SocialRefusal::Media,
			),
			(
				film_post("", None, blob("a.mp4").await),
				SocialRefusal::NotAllowed,
			),
			(
				film_post(&"a".repeat(101), None, blob("a.mp4").await),
				SocialRefusal::NotAllowed,
			),
			(
				film_post("I <3 peas", Some("Peas"), blob("a.mp4").await),
				SocialRefusal::NotAllowed,
			),
		] {
			reason(social.check(&post, PublishTime::Now)).xpect_eq(expected);
		}
		let empty = film_post("Empty", None, blob("a.mp4").await);
		let prepared = social.prepare(empty, PublishTime::Now).await;
		reason(prepared.map(drop)).xpect_eq(SocialRefusal::Media);
		scene.mock.calls().len().xpect_eq(asked);
		OK
	})
	.await;
}
