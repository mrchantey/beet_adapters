//! [`TikTokMock`], answering as the references of the
//! [Content Posting API](https://developers.tiktok.com/doc/content-posting-api-overview)
//! and the [Display API](https://developers.tiktok.com/doc/tiktok-api-v2-video-list)
//! have each method. What no page says is marked `assumed`.
use crate::api::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;

/// The account of a community garden.
#[derive(Clone)]
struct TikTokMock(Arc<Mutex<Creator>>);

struct Creator {
	/// The newest last.
	posts: Vec<StoredPost>,
	uploads: Vec<Upload>,
	/// Who the account's posts may be for.
	options: Vec<&'static str>,
	/// Why it may post nothing now.
	stopped: Option<&'static str>,
	/// How often a new post is asked after before it is moderated.
	moderation: usize,
}

struct StoredPost {
	id: u64,
	publish_id: String,
	created: Timestamp,
	/// Its `post_info`, as it was sent.
	info: Json,
	moderation: usize,
	/// Why it was not made after all.
	failed: Option<&'static str>,
	photos: Vec<String>,
	bytes: Vec<u8>,
}

/// A video begun, at the address ending in its place among them.
struct Upload {
	info: Json,
	total: usize,
	chunk: usize,
	media_type: Option<String>,
	bytes: Vec<u8>,
	/// How many bytes each chunk had.
	chunks: Vec<usize>,
}

#[derive(Debug, Clone, Copy)]
struct Refusal(u16, &'static str);

impl Refusal {
	const INVALID: Self = Self(400, "invalid_params");
	const NOT_FOUND: Self = Self(400, "invalid_publish_id");

	fn respond(&self) -> Response {
		TikTokMock::envelope(json!({}), self.1)
			.with_status(StatusCode::new(self.0))
	}
}

impl StoredPost {
	fn is_public(&self) -> bool {
		self.info["privacy_level"] == "PUBLIC_TO_EVERYONE"
			&& self.moderation == 0
			&& self.failed.is_none()
	}

	/// ([Video object](https://developers.tiktok.com/doc/tiktok-api-v2-video-object))
	fn json(&self) -> Json {
		// what a video calls its title photos call their description
		let caption = self.info["description"]
			.as_str()
			.or(self.info["title"].as_str())
			.unwrap_or_default();
		// "Max length: 150"
		let caption = caption.chars().take(150).collect::<String>();
		json!({
			"id": self.id.to_string(),
			"create_time": self.created.secs(),
			"share_url": Self::url(self.id),
			"video_description": caption,
			"title": caption,
		})
	}

	fn url(id: u64) -> String {
		format!(
			"https://www.tiktok.com/@{}/video/{id}",
			TikTokMock::USERNAME
		)
	}
}

impl Creator {
	/// Make a post of `info`, by the id of its publishing.
	fn publish(
		&mut self,
		publish_id: String,
		info: Json,
		photos: Vec<String>,
		bytes: Vec<u8>,
	) {
		self.posts.push(StoredPost {
			id: 7_300_000_000_000_000_000 + self.posts.len() as u64,
			publish_id,
			created: Timestamp::now(),
			info,
			moderation: self.moderation,
			failed: None,
			photos,
			bytes,
		});
	}

	/// ([Post Status](https://developers.tiktok.com/doc/content-posting-api-reference-get-video-status))
	fn status(&mut self, publish_id: &str) -> Result<Json, Refusal> {
		// 1. a post made of it
		if let Some(post) = self
			.posts
			.iter_mut()
			.find(|post| post.publish_id == publish_id)
		{
			if let Some(reason) = post.failed {
				return json!({"status": "FAILED", "fail_reason": reason})
					.xok();
			}
			let ids = match post.is_public() {
				true => vec![post.id],
				false => Vec::new(),
			};
			post.moderation = post.moderation.saturating_sub(1);
			return json!({
				"status": "PUBLISH_COMPLETE",
				"publicaly_available_post_id": ids,
			})
			.xok();
		}
		// 2. or a video not whole yet
		let upload = publish_id
			.strip_prefix(TikTokMock::VIDEO)
			.and_then(|index| index.parse::<usize>().ok())
			.and_then(|index| self.uploads.get(index))
			.ok_or(Refusal::NOT_FOUND)?;
		json!({
			"status": "PROCESSING_UPLOAD",
			"uploaded_bytes": upload.bytes.len(),
		})
		.xok()
	}

	/// What a video and photos are both told of.
	fn check_info(&self, info: &Json) -> Result<(), Refusal> {
		// one missing is refused as one not offered is
		// (https://developers.tiktok.com/doc/content-posting-api-reference-direct-post#error_codes)
		if !info["privacy_level"]
			.as_str()
			.is_some_and(|level| self.options.contains(&level))
		{
			return Err(Refusal(403, "privacy_level_option_mismatch"));
		}
		for required in ["brand_content_toggle", "brand_organic_toggle"] {
			if !info[required].is_boolean() {
				return Err(Refusal::INVALID);
			}
		}
		Ok(())
	}

	/// ([Post a Video Directly](https://developers.tiktok.com/doc/content-posting-api-reference-direct-post))
	fn begin_video(&mut self, body: &Json) -> Result<Json, Refusal> {
		let (info, source) = (&body["post_info"], &body["source_info"]);
		self.check_info(info)?;
		let count = |name: &str| {
			source[name]
				.as_u64()
				.map(|count| count as usize)
				.ok_or(Refusal::INVALID)
		};
		let total = count("video_size")?;
		let chunk = count("chunk_size")?;
		let chunks = count("total_chunk_count")?;
		// 1. its caption
		let is_short = info["title"]
			.as_str()
			.is_none_or(|title| title.encode_utf16().count() <= 2200);
		// 2. its chunks
		// (https://developers.tiktok.com/doc/content-posting-api-reference-send-video-file#chunk_restrictions)
		const MB: usize = 1_000_000;
		let is_whole = total == chunk && total <= 64 * MB;
		let is_parted = (5 * MB..=64 * MB).contains(&chunk);
		if source["source"] != "FILE_UPLOAD"
			|| !is_short
			|| total == 0
			|| !(is_whole || is_parted)
			|| chunks != total / chunk
			|| !(1..=1000).contains(&chunks)
		{
			return Err(Refusal::INVALID);
		}
		self.uploads.push(Upload {
			info: info.clone(),
			total,
			chunk,
			media_type: None,
			bytes: Vec::new(),
			chunks: Vec::new(),
		});
		let index = self.uploads.len() - 1;
		json!({
			"publish_id": format!("{}{index}", TikTokMock::VIDEO),
			"upload_url": format!(
				"https://open-upload.tiktokapis.com/video/?upload_id={index}&\
				 upload_token=Xza123"
			),
		})
		.xok()
	}

	/// ([Post or Upload Photos](https://developers.tiktok.com/doc/content-posting-api-reference-photo-post))
	fn post_photos(&mut self, body: &Json) -> Result<Json, Refusal> {
		let (info, source) = (&body["post_info"], &body["source_info"]);
		self.check_info(info)?;
		let is_short = |name: &str, most: usize| {
			info[name]
				.as_str()
				.is_none_or(|text| text.encode_utf16().count() <= most)
		};
		let photos = source["photo_images"]
			.as_array()
			.ok_or(Refusal::INVALID)?
			.iter()
			.filter_map(|url| url.as_str().map(str::to_string))
			.collect::<Vec<_>>();
		let is_cover = source["photo_cover_index"]
			.as_u64()
			.is_some_and(|index| (index as usize) < photos.len());
		if body["media_type"] != "PHOTO"
			|| body["post_mode"] != "DIRECT_POST"
			|| source["source"] != "PULL_FROM_URL"
			|| photos.len() > 35
			|| !is_cover
			|| !is_short("title", 90)
			|| !is_short("description", 4000)
		{
			return Err(Refusal::INVALID);
		}
		if !photos
			.iter()
			.all(|url| url.starts_with(TikTokMock::VERIFIED))
		{
			return Err(Refusal(403, "url_ownership_unverified"));
		}
		let publish_id = format!("p_pub_url~v2.{}", self.posts.len());
		self.publish(publish_id.clone(), info.clone(), photos, Vec::new());
		json!({ "publish_id": publish_id }).xok()
	}

	/// ([Send a Video File](https://developers.tiktok.com/doc/content-posting-api-reference-send-video-file)),
	/// which answers with no body.
	fn receive(&mut self, parts: &RequestParts, body: &[u8]) -> Response {
		let refuse = |status| Response::from_status(StatusCode::new(status));
		// 1. which upload, and which of its bytes
		let Some((index, upload)) = parts
			.get_param("upload_id")
			.filter(|_| parts.get_param("upload_token") == Some("Xza123"))
			.and_then(|id| id.parse::<usize>().ok())
			.and_then(|index| {
				self.uploads.get_mut(index).map(|upload| (index, upload))
			})
		else {
			return refuse(404);
		};
		let range = parts
			.headers
			.first_raw("content-range")
			.and_then(|range| range.strip_prefix("bytes "))
			.and_then(|range| range.split_once('/'))
			.and_then(|(range, total)| {
				let (first, last) = range.split_once('-')?;
				Some((
					first.parse::<usize>().ok()?,
					last.parse::<usize>().ok()?,
					total.parse::<usize>().ok()?,
				))
			});
		let media_type = parts.headers.first_raw("content-type");
		let is_video = media_type.is_some_and(|media_type| {
			["video/mp4", "video/quicktime", "video/webm"].contains(&media_type)
		});
		let Some((first, last, total)) = range else {
			return refuse(400);
		};
		if !is_video || last + 1 - first != body.len() {
			return refuse(400);
		}
		// 2. the chunk that comes next, the last taking what is left over
		let is_last = upload.chunks.len() + 1 == upload.total / upload.chunk;
		let end = match is_last {
			true => upload.total,
			false => upload.bytes.len() + upload.chunk,
		};
		if total != upload.total
			|| first != upload.bytes.len()
			|| last + 1 != end
		{
			return refuse(416);
		}
		upload.media_type = media_type.map(str::to_string);
		upload.bytes.extend_from_slice(body);
		upload.chunks.push(body.len());
		let held = format!("bytes 0-{}/{total}", upload.bytes.len());
		if !is_last {
			return refuse(206).with_header("content-range", &held);
		}
		// 3. "TikTok starts processing the video after it receives the last
		// chunk"
		let (info, bytes) = (upload.info.clone(), upload.bytes.clone());
		self.publish(
			format!("{}{index}", TikTokMock::VIDEO),
			info,
			Vec::new(),
			bytes,
		);
		refuse(201).with_header("content-range", &held)
	}

	/// ([List Videos](https://developers.tiktok.com/doc/tiktok-api-v2-video-list)),
	/// "sorted by `create_time` in descending order". That photos are among
	/// them is assumed.
	fn page(&self, body: &Json) -> Result<Json, Refusal> {
		let asked = body["max_count"].as_u64().unwrap_or(10) as usize;
		if asked > 20 {
			return Err(Refusal::INVALID);
		}
		let before = match &body["cursor"] {
			Json::Null => i64::MAX,
			cursor => cursor.as_i64().ok_or(Refusal::INVALID)?,
		};
		let mut posts = self
			.posts
			.iter()
			.rev()
			.filter(|post| post.is_public())
			.filter(|post| post.created.millis() < before)
			.collect::<Vec<_>>();
		let count = asked.min(TikTokMock::PAGE);
		let has_more = posts.len() > count;
		posts.truncate(count);
		json!({
			"videos": posts.iter().map(|post| post.json()).collect::<Vec<_>>(),
			"cursor": posts.last().map_or(0, |post| post.created.millis()),
			"has_more": has_more,
		})
		.xok()
	}

	/// ([Query Videos](https://developers.tiktok.com/doc/tiktok-api-v2-video-query)),
	/// an id that is not the account's being left out.
	fn found(&self, body: &Json) -> Result<Json, Refusal> {
		let ids = body["filters"]["video_ids"]
			.as_array()
			.filter(|ids| ids.len() <= 20)
			.ok_or(Refusal::INVALID)?;
		let videos = self
			.posts
			.iter()
			.filter(|post| post.is_public())
			.filter(|post| ids.contains(&json!(post.id.to_string())))
			.map(StoredPost::json)
			.collect::<Vec<_>>();
		json!({ "videos": videos }).xok()
	}
}

impl TikTokMock {
	const USERNAME: &'static str = "community.garden";
	/// What the id of a video's publishing starts with.
	const VIDEO: &'static str = "v_pub_file~v2-1.";
	/// The prefix the app has verified, that of [`MockFiles`].
	const VERIFIED: &'static str = "https://files.example.com/";
	/// Fewer posts to a page than may be asked for.
	const PAGE: usize = 4;

	/// Ten public posts and one nobody else sees.
	fn new() -> Self {
		let mut creator = Creator {
			posts: Vec::new(),
			uploads: Vec::new(),
			options: vec![
				"PUBLIC_TO_EVERYONE",
				"MUTUAL_FOLLOW_FRIENDS",
				"SELF_ONLY",
			],
			stopped: None,
			moderation: 0,
		};
		for index in 0..11 {
			let level = match index {
				3 => "SELF_ONLY",
				_ => "PUBLIC_TO_EVERYONE",
			};
			creator.publish(
				format!("v_pub_file~v2-1.old-{index}"),
				json!({
					"title": format!("What we sowed in week {index}."),
					"privacy_level": level,
				}),
				Vec::new(),
				Vec::new(),
			);
			creator.posts[index].created =
				Timestamp::from_secs(1_772_000_000 + index as i64 * 86_400);
		}
		Self(Arc::new(Mutex::new(creator)))
	}

	fn creator(&self) -> MutexGuard<'_, Creator> { self.0.lock().unwrap() }

	async fn ids(&self) -> Result<SocialMockIds> {
		let posts = self
			.creator()
			.posts
			.iter()
			.rev()
			.filter(|post| post.is_public())
			.map(|post| SocialPostId::parse(&post.id.to_string()))
			.collect::<Result<Vec<_>>>()?;
		SocialMockIds {
			posts,
			image: Some(
				MockFiles::file("seedling.jpg", b"jpeg".to_vec()).await?,
			),
			// one whose store serves no url
			video: Some(Self::blob("garden.mp4", b"mp4".to_vec()).await),
			// a video's upload is asked after by its id, and photos are looked
			// for in the listing
			tells_lost: true,
		}
		.xok()
	}

	async fn blob(name: &str, bytes: Vec<u8>) -> Blob {
		let blob = BlobStore::temp().blob(FwdPath::new(name).unwrap());
		blob.insert(bytes).await.unwrap();
		blob
	}

	fn envelope(data: Json, code: &str) -> Response {
		Response::with_json(&json!({
			"data": data,
			"error": {
				"code": code,
				"message": match code {
					"ok" => "",
					_ => "What is wrong, in words.",
				},
				"log_id": "202508010000000000000000000000000",
			},
		}))
		.unwrap()
	}

	fn reply(&self, parts: &RequestParts, body: &[u8]) -> Response {
		match self.data(parts, body) {
			Ok(data) => Self::envelope(data, "ok"),
			Err(refusal) => refusal.respond(),
		}
	}

	fn data(&self, parts: &RequestParts, body: &[u8]) -> Result<Json, Refusal> {
		let mut creator = self.creator();
		let path = parts
			.url()
			.path()
			.iter()
			.map(SmolStr::as_str)
			.collect::<Vec<_>>()
			.join("/");
		let body = || {
			serde_json::from_slice::<Json>(body).map_err(|_| Refusal::INVALID)
		};
		let has_fields = parts.get_param("fields").is_some();
		match (*parts.method(), path.as_str()) {
			(HttpMethod::Get, "v2/user/info") if has_fields => json!({"user": {
				"open_id": "723f24d7-e717-40f8-a2b6-cb8464cd23b4",
				"display_name": "Community Garden",
			}})
			.xok(),
			(HttpMethod::Post, "v2/video/list") if has_fields => {
				creator.page(&body()?)
			}
			(HttpMethod::Post, "v2/video/query") if has_fields => {
				creator.found(&body()?)
			}
			(HttpMethod::Post, "v2/post/publish/creator_info/query") => {
				// "Some errors return HTTP status 200"
				if let Some(code) = creator.stopped {
					return Err(Refusal(200, code));
				}
				json!({
					"creator_avatar_url": "https://example.com/avatar.jpeg",
					"creator_username": Self::USERNAME,
					"creator_nickname": "Community Garden",
					"privacy_level_options": creator.options,
					"comment_disabled": false,
					"duet_disabled": false,
					"stitch_disabled": true,
					"max_video_post_duration_sec": 300,
				})
				.xok()
			}
			(HttpMethod::Post, "v2/post/publish/video/init") => {
				creator.begin_video(&body()?)
			}
			(HttpMethod::Post, "v2/post/publish/content/init") => {
				creator.post_photos(&body()?)
			}
			(HttpMethod::Post, "v2/post/publish/status/fetch") => {
				let body = body()?;
				let id = body["publish_id"].as_str().ok_or(Refusal::INVALID)?;
				creator.status(id)
			}
			_ => Err(Refusal(404, "unsupported_path")),
		}
	}

	fn is_upload(parts: &RequestParts) -> bool {
		parts.url().host() == Some("open-upload.tiktokapis.com")
	}
}

impl VendorMock for TikTokMock {
	fn install(&self, app: &mut App) { app.add_plugins(TikTokPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			let authorization = parts.headers.first_raw("authorization");
			if Self::is_upload(&parts) {
				// its address is all that is asked for
				assert!(authorization.is_none());
				return this.creator().receive(&parts, &body).xok();
			}
			assert_eq!(parts.url().host(), Some("open.tiktokapis.com"));
			match authorization
				.is_some_and(|sent| sent.contains(MockTransport::CREDENTIAL))
			{
				true => this.reply(&parts, &body),
				false => Refusal(401, "access_token_invalid").respond(),
			}
			.xok()
		})
	}

	fn refuse(
		&self,
		request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		let is_upload = Self::is_upload(request.request_parts());
		let is = |segment: &str| {
			request.url().path().iter().any(|part| part == segment)
		};
		match refusal {
			// "A gateway connection error or TikTok internal error occurred."
			MockRefusal::Unavailable if is_upload => {
				return Response::from_status(StatusCode::new(503)).xsome();
			}
			_ if is_upload => return None,
			MockRefusal::LapsedToken => Refusal(401, "access_token_invalid"),
			MockRefusal::RefusedScope => Refusal(401, "scope_not_authorized"),
			MockRefusal::Throttled { .. } => {
				Refusal(429, "rate_limit_exceeded")
			}
			MockRefusal::Unavailable => Refusal(500, "internal_error"),
			MockRefusal::NotFound if is("status") => Refusal::NOT_FOUND,
			// left out, and not refused
			MockRefusal::NotFound if is("query") && is("video") => {
				return Self::envelope(json!({ "videos": [] }), "ok").xsome();
			}
			MockRefusal::QuotaSpent if is("creator_info") => {
				Refusal(200, "spam_risk_too_many_posts")
			}
			_ => return None,
		}
		.respond()
		.xsome()
	}

	/// Nothing here is watched.
	fn happen(&self, _: MockEvent) {}
}

async fn with_scene<Fut>(
	mock: &TikTokMock,
	choices: &str,
	test: impl 'static + FnOnce(SocialClient, MockScene) -> Fut,
) where
	Fut: 'static + Future<Output = Result>,
{
	MockTransport::new(mock.clone())
		.run(
			&format!(
				r#"
<TikTokAccount bx:ref="garden" name="garden" client_id="client-key"
	client_secret="GARDEN_TIKTOK_CLIENT" secret="GARDEN_TIKTOK"/>
<Router>
	<TikTok account=$entity:garden {choices}/>
</Router>
"#
			),
			|scene| async move {
				test(scene.handle::<SocialClient>().await?, scene).await
			},
		)
		.await
		.unwrap();
}

fn film(text: &str, video: Blob) -> SocialPost {
	SocialPost {
		text: text.into(),
		title: None,
		embed: Some(SocialEmbed::Video(video)),
	}
}

async fn album(text: &str, title: Option<&str>, names: &[&str]) -> SocialPost {
	let mut images = Vec::new();
	for name in names {
		images.push(SocialImage {
			blob: MockFiles::file(name, b"photo".to_vec()).await.unwrap(),
			alt_text: "A bed of peas".into(),
		});
	}
	SocialPost {
		text: text.into(),
		title: title.map(SmolStr::from),
		embed: Some(SocialEmbed::Images(images)),
	}
}

fn reason(answer: Result) -> SocialRefusal {
	answer
		.unwrap_err()
		.downcast_ref::<SocialRefused>()
		.unwrap()
		.reason
		.clone()
}

const EVERYONE: &str = "visibility=Everyone";

#[beet::test(timeout_ms = 30_000)]
async fn conforms() {
	let mock = TikTokMock::new();
	let ids = mock.ids().await.unwrap();
	with_scene(&mock, EVERYONE, |social, scene| async move {
		SocialClient::run(social, scene.mock.clone(), ids).await
	})
	.await;
}

/// A video goes in chunks of which only the last posts it, one lost on the way
/// being sent again, and is public once it is moderated.
#[beet::test(timeout_ms = 30_000)]
async fn publishes_a_video_in_chunks() {
	const CHUNK: usize = TikTokApi::CHUNK;
	let mock = TikTokMock::new();
	mock.creator().moderation = 1;
	let state = mock.clone();
	let choices = "visibility=Everyone comments=true ai_generated=true";
	with_scene(&mock, choices, async move |social, scene| {
		let bytes = [vec![1; CHUNK], vec![2; CHUNK], vec![3; CHUNK + 123]];
		let bytes = bytes.concat();
		let video = TikTokMock::blob("open.mov", bytes.clone()).await;
		let before = state.creator().posts.len();
		// after the creator's info and the upload's beginning
		scene.mock.fail_after(2, MockFault::LoseReply);
		let prepared = social
			.prepare(film("Come along #garden", video), PublishTime::Now)
			.await?;
		{
			let creator = state.creator();
			creator.posts.len().xpect_eq(before);
			creator.uploads[0].chunks.xpect_eq(vec![CHUNK, CHUNK]);
			creator.uploads[0]
				.media_type
				.as_deref()
				.xpect_eq(Some("video/quicktime"));
		}
		let receipt = social.publish(prepared, CallToken::mint()).await?;
		receipt.state.xpect_eq(SocialPostState::Processing);
		let made = {
			let creator = state.creator();
			let made = creator.posts.last().unwrap();
			(made.bytes == bytes).xpect_true();
			made.info["title"].xpect_eq(json!("Come along #garden"));
			made.info["disable_comment"].xpect_eq(json!(false));
			made.info["disable_duet"].xpect_eq(json!(true));
			made.info["is_aigc"].xpect_eq(json!(true));
			made.id
		};
		let expected = SocialPostState::Published {
			url: Some(Url::parse(StoredPost::url(made))?),
		};
		social
			.settled(receipt.id, Duration::from_secs(5))
			.await?
			.xpect_eq(expected.clone());
		// and by the id it is listed under
		social
			.status(SocialPostId::parse(&made.to_string())?)
			.await?
			.xpect_eq(expected);
		OK
	})
	.await;
}

/// The last chunk refused on its way, TikTok is asked what it has and sent it
/// again.
#[beet::test]
async fn sends_what_never_arrived() {
	let mock = TikTokMock::new();
	let state = mock.clone();
	with_scene(&mock, EVERYONE, async move |social, scene| {
		let video = TikTokMock::blob("a.mp4", b"small".to_vec()).await;
		let prepared = social
			.prepare(film("Peas", video), PublishTime::Now)
			.await?;
		let before = state.creator().posts.len();
		scene
			.mock
			.fail_next(MockFault::Refuse(MockRefusal::Unavailable));
		social.publish(prepared, CallToken::mint()).await?;
		state.creator().posts.len().xpect_eq(before + 1);
		OK
	})
	.await;
}

/// Photos keep their order, their title and what the tag says of them.
#[beet::test]
async fn publishes_photos() {
	let mock = TikTokMock::new();
	let state = mock.clone();
	let choices = "visibility=Everyone music=true own_brand=true";
	with_scene(&mock, choices, async move |social, _| {
		let post =
			album("First peas", Some("June"), &["one.jpg", "two.webp"]).await;
		social
			.post(post, PublishTime::Now, CallToken::mint())
			.await?;
		let creator = state.creator();
		let made = creator.posts.last().unwrap();
		made.photos.clone().xpect_eq(vec![
			"https://files.example.com/one.jpg".to_string(),
			"https://files.example.com/two.webp".to_string(),
		]);
		made.info.clone().xpect_eq(json!({
			"title": "June",
			"description": "First peas",
			"privacy_level": "PUBLIC_TO_EVERYONE",
			"disable_comment": true,
			"auto_add_music": true,
			"brand_content_toggle": false,
			"brand_organic_toggle": true,
		}));
		OK
	})
	.await;
}

/// Photos nobody may look for are never posted twice, and what became of them
/// is said to be unknown. A post not everybody sees is never said to be public.
#[beet::test]
async fn posts_for_the_account_alone() {
	let mock = TikTokMock::new();
	let state = mock.clone();
	with_scene(&mock, "visibility=Creator", async move |social, scene| {
		let post = album("Peas", None, &["one.jpg"]).await;
		let receipt = social
			.post(post.clone(), PublishTime::Now, CallToken::mint())
			.await?;
		social
			.status(receipt.id)
			.await?
			.xpect_eq(SocialPostState::Unknown("SELF_ONLY".into()));
		let before = state.creator().posts.len();
		// after the creator's info
		scene.mock.fail_after(1, MockFault::LoseReply);
		social
			.post(post, PublishTime::Now, CallToken::mint())
			.await
			.unwrap_err()
			.xmap(|err| TikTokApi::is_lost(&err))
			.xpect_true();
		state.creator().posts.len().xpect_eq(before + 1);
		OK
	})
	.await;
}

/// One TikTok turns down once it has it says why.
#[beet::test]
async fn says_why_a_post_failed() {
	let mock = TikTokMock::new();
	let state = mock.clone();
	with_scene(&mock, EVERYONE, async move |social, _| {
		let post = album("Peas", None, &["one.jpg"]).await;
		let receipt = social
			.post(post, PublishTime::Now, CallToken::mint())
			.await?;
		state.creator().posts.last_mut().unwrap().failed =
			Some("photo_pull_failed");
		social
			.status(receipt.id)
			.await?
			.xpect_eq(SocialPostState::Rejected("photo_pull_failed".into()));
		OK
	})
	.await;
}

/// Why each post was refused, those known to be before anybody is asked.
#[beet::test]
async fn says_why_a_post_is_refused() {
	let mock = TikTokMock::new();
	let state = mock.clone();
	with_scene(&mock, EVERYONE, async move |social, scene| {
		let video = |name| TikTokMock::blob(name, b"mp4".to_vec());
		let asked = scene.mock.calls().len();
		let titled = SocialPost {
			title: Some("Peas".into()),
			..film("Peas", video("a.mp4").await)
		};
		for (post, expected) in [
			(film("Peas", video("a.avi").await), SocialRefusal::Media),
			(titled, SocialRefusal::NotAllowed),
			(
				album("Peas", None, &["shed.png"]).await,
				SocialRefusal::Media,
			),
			(
				album("Peas", None, &["one.jpg"; 36]).await,
				SocialRefusal::Media,
			),
			(
				album("Peas", Some(&"a".repeat(91)), &["one.jpg"]).await,
				SocialRefusal::NotAllowed,
			),
		] {
			reason(social.check(&post, PublishTime::Now)).xpect_eq(expected);
		}
		scene.mock.calls().len().xpect_eq(asked);

		// what the account may not do now
		let post = film("Peas", video("a.mp4").await);
		state.creator().options = vec!["FOLLOWER_OF_CREATOR", "SELF_ONLY"];
		let prepared = social.prepare(post.clone(), PublishTime::Now).await;
		let refused = prepared.map(drop);
		refused
			.as_ref()
			.unwrap_err()
			.to_string()
			.xpect_contains("`FOLLOWER_OF_CREATOR`, `SELF_ONLY`");
		reason(refused).xpect_eq(SocialRefusal::NotAllowed);
		for (code, expected) in [
			("spam_risk_too_many_posts", SocialRefusal::Quota),
			(
				"spam_risk_user_banned_from_posting",
				SocialRefusal::NotAllowed,
			),
		] {
			state.creator().stopped = Some(code);
			let prepared = social.prepare(post.clone(), PublishTime::Now).await;
			reason(prepared.map(drop)).xpect_eq(expected);
		}
		OK
	})
	.await;
}

/// TikTok wants it chosen who sees a post, so nothing is posted until it is.
#[beet::test]
async fn wants_its_choices_made() {
	let mock = TikTokMock::new();
	for choices in ["", "visibility=Creator paid_partnership=true"] {
		with_scene(&mock, choices, async move |social, _| {
			let post = album("Peas", None, &["one.jpg"]).await;
			reason(social.check(&post, PublishTime::Now))
				.xpect_eq(SocialRefusal::NotAllowed);
			OK
		})
		.await;
	}
}

/// It signs in by TikTok's own words, and is named by its account.
#[beet::test]
async fn signs_in_as_tiktok_has_it() {
	let account = TikTokAccount {
		name: "garden".into(),
		client_id: "client-key".into(),
		client_secret: "GARDEN_TIKTOK_CLIENT".into(),
		secret: "GARDEN_TIKTOK".into(),
		redirect_port: None,
	};
	let store = SecretStore::new(MemorySecretStore::default());
	let VendorSignIn::Person { client, .. } = account.sign_in(&store).unwrap()
	else {
		panic!("a person signs in");
	};
	client.dialect.xpect_eq(OAuthDialect {
		client_id: "client_key",
		scope_separator: ",",
		revokes: RevokedToken::Access,
		..default()
	});
	let mock = TikTokMock::new();
	let api = account
		.api(Arc::new(NoAuth))
		.unwrap()
		.with_transport(Arc::new(move |request| {
			let answer = mock.reply(request.request_parts(), &[]);
			Box::pin(async move { answer.xok() })
		}));
	let identity = account.identity(api).await.unwrap();
	identity.name.as_deref().xpect_eq(Some("Community Garden"));
	identity.id.xpect_some();
}
