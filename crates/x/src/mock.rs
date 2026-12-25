//! [`XMock`], X answering as its
//! [reference](https://docs.x.com/x-api/introduction) has each call. What no
//! page says is marked `assumed`, and is the worst it could be.
use crate::api::*;
use crate::prelude::*;
use crate::weighed_text::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;

const USER_ID: &str = "2244994945";
/// A day of invented history, in seconds.
const DAY: i64 = 24 * 60 * 60;
const HISTORY: i64 = 1_780_000_000;
/// The files of [Initialize Media Upload](https://docs.x.com/x-api/media/initialize-media-upload)
/// that a post may hold.
const UPLOADABLE: [&str; 11] = [
	"video/mp4",
	"video/webm",
	"video/mp2t",
	"video/quicktime",
	"image/jpeg",
	"image/gif",
	"image/bmp",
	"image/png",
	"image/webp",
	"image/pjpeg",
	"image/tiff",
];

/// X, where a community garden has an account. A clone is the same.
#[derive(Clone)]
struct XMock(Arc<Mutex<Service>>);

struct Service {
	/// The oldest first, somebody else's among them.
	posts: Vec<StoredPost>,
	uploads: Vec<StoredUpload>,
	/// How often a new file is looked at before it is processed.
	processing: usize,
	/// Whether a file turns out to be broken.
	breaks_media: bool,
	longest_text: usize,
	/// Whether it calls a long text as the guides do, rather than as
	/// `openapi.json` does.
	follows_guides: bool,
	/// Whether it answers that a post was not removed.
	keeps_posts: bool,
	/// The scopes asked for by the calls so far.
	scopes: BTreeSet<&'static str>,
	/// How often it was asked who is signed in, which it bills.
	users_read: usize,
	made: u64,
}

#[derive(Clone)]
struct StoredPost {
	id: u64,
	time: Timestamp,
	/// As its author wrote it.
	text: String,
	/// Of the card of a video.
	title: Option<String>,
	media_ids: Vec<String>,
	/// Whether it repeats or answers another.
	is_excluded: bool,
	is_own: bool,
}

struct StoredUpload {
	id: String,
	media_type: String,
	category: String,
	total: usize,
	segments: Vec<Bytes>,
	alt_text: Option<String>,
	is_ended: bool,
	processing: usize,
	is_held: bool,
}

/// A status, and the name and words of a problem.
#[derive(Debug, Clone, PartialEq)]
struct Refusal(u16, &'static str, String);

impl Refusal {
	fn new(status: u16, name: &'static str, detail: impl Into<String>) -> Self {
		Self(status, name, detail.into())
	}
	/// An answer of `200` holding an error and nothing else, as
	/// [Partial errors](https://docs.x.com/x-api/fundamentals/response-codes-and-errors)
	/// has a post that is not there.
	fn missing() -> Self {
		Self::new(200, "resource-not-found", "Could not find the post")
	}
	fn invalid(detail: impl Into<String>) -> Self {
		Self::new(400, "invalid-request", detail)
	}

	fn respond(self) -> Response {
		let Self(status, name, detail) = self;
		let problem = json!({
			"type": match name {
				"" => "about:blank".to_string(),
				name => format!("https://api.x.com/2/problems/{name}"),
			},
			"title": "A problem",
			"detail": detail,
			"status": status,
		});
		let body = match status {
			200 => json!({ "errors": [problem] }),
			_ => problem,
		};
		Response::with_json(&body)
			.unwrap()
			.with_status(StatusCode::new(status))
	}
}

impl StoredPost {
	/// A text as X holds it, and its links: each a short address, those of
	/// files after the words.
	fn entities(&self, text: &str, has_files: bool) -> (String, Json) {
		let mut urls = Vec::new();
		let mut short = |address: String, media_key: Option<String>| {
			let url = format!("https://t.co/{:010}", urls.len() + 1);
			let mut entity = json!({
				"start": 0, "end": 23, "url": url,
				"expanded_url": address, "display_url": "a.com",
			});
			if let Some(media_key) = media_key {
				entity["media_key"] = json!(media_key);
			}
			urls.push(entity);
			url
		};
		let escaped = |word: &str| {
			word.replace('&', "&amp;")
				.replace('<', "&lt;")
				.replace('>', "&gt;")
		};
		let mut words = text
			.split_inclusive([' ', '\n'])
			.map(|word| match word.starts_with("https://") {
				true => {
					let address = word.trim_end();
					let rest = &word[address.len()..];
					format!("{}{rest}", short(address.into(), None))
				}
				false => escaped(word),
			})
			.collect::<String>();
		if has_files && !self.media_ids.is_empty() {
			// every file of a post under one address, as the examples have it
			let url = short(
				format!("https://x.com/garden/status/{}/photo/1", self.id),
				Some("3_1".into()),
			);
			words = format!("{words} {url}").trim_start().to_string();
		}
		(words, json!({ "urls": urls }))
	}

	/// With the `fields` asked for alone.
	fn json(&self, fields: &str, note: &str) -> Json {
		let has = |name: &str| fields.split(',').any(|field| field == name);
		let is_long = WeighedText::weigh(&self.text) > 280;
		let shown = match is_long {
			true => {
				let start = self.text.chars().take(270).collect::<String>();
				format!("{start}…")
			}
			false => self.text.clone(),
		};
		let (text, entities) = self.entities(&shown, true);
		let mut post = json!({
			"id": self.id.to_string(),
			"text": text,
			"edit_history_post_ids": [self.id.to_string()],
		});
		if has("created_at") {
			post["created_at"] = json!(self.time.format_iso8601());
		}
		if has("entities") {
			post["entities"] = entities;
		}
		if has("note_post") && is_long {
			let (text, entities) = self.entities(&self.text, false);
			post[note] = json!({ "text": text, "entities": entities });
		}
		post
	}
}

impl StoredUpload {
	fn bytes(&self) -> Vec<u8> { self.segments.concat() }

	fn json(&self, is_broken: bool) -> Json {
		let mut upload = json!({
			"id": self.id, "media_key": format!("3_{}", self.id),
			"expires_after_secs": 86_400,
		});
		let state = match (self.processing, is_broken) {
			(0, true) => "failed",
			(0, false) => return json!({ "data": upload }),
			(1, _) => "in_progress",
			_ => "pending",
		};
		upload["processing_info"] = json!({
			"state": state, "check_after_secs": 1, "progress_percent": 8,
		});
		json!({ "data": upload })
	}
}

impl XMock {
	/// An account of 170 posts, with a page of them that holds none to list.
	fn new() -> Self {
		let posts = (0..170_u64)
			.map(|index| StoredPost {
				id: 1_346_889_436_626_000_000 + index,
				time: Timestamp::from_secs(HISTORY + index as i64 * DAY),
				text: format!("What we sowed in week {index}."),
				title: None,
				media_ids: Vec::new(),
				is_excluded: index % 13 == 3 || (60..100).contains(&index),
				is_own: index != 120,
			})
			.collect();
		Self(Arc::new(Mutex::new(Service {
			posts,
			uploads: Vec::new(),
			processing: 0,
			breaks_media: false,
			longest_text: 280,
			follows_guides: false,
			keeps_posts: false,
			scopes: default(),
			users_read: 0,
			made: 0,
		})))
	}

	fn service(&self) -> MutexGuard<'_, Service> { self.0.lock().unwrap() }

	/// What the account wrote of its own, the newest first.
	fn posts(&self) -> Vec<SocialPostId> {
		self.service()
			.posts
			.iter()
			.rev()
			.filter(|post| post.is_own && !post.is_excluded)
			.map(|post| SocialPostId::parse(&post.id.to_string()).unwrap())
			.collect()
	}

	async fn ids(&self) -> SocialMockIds {
		SocialMockIds {
			posts: self.posts(),
			image: Some(blob("seedling.png").await),
			video: Some(blob("open-day.mp4").await),
			tells_lost: false,
		}
	}
}

/// A file whose store serves no url, and which holds its name.
async fn blob(name: &str) -> Blob {
	let blob = BlobStore::temp().blob(FwdPath::new(name).unwrap());
	blob.insert(name.as_bytes().to_vec()).await.unwrap();
	blob
}

type Answer = Result<Response, Refusal>;

impl Service {
	fn reply(&mut self, parts: &RequestParts, body: &Bytes) -> Answer {
		let path = parts.url().path().clone();
		let path = path.iter().map(SmolStr::as_str).collect::<Vec<_>>();
		let authorization = parts.headers.first_raw("authorization");
		if !authorization.is_some_and(|sent| {
			sent.starts_with(&format!("Bearer {}", MockTransport::CREDENTIAL))
		}) {
			return Err(Refusal::new(401, "", "Unauthorized"));
		}
		let method = *parts.method();
		self.scopes.extend(match (method, path.get(1)) {
			(_, Some(&"media")) => ["media"].as_slice(),
			(HttpMethod::Get, _) => &["tweet.read", "users.read"],
			_ => &["tweet.read", "tweet.write", "users.read"],
		});
		match (method, &path[1..]) {
			(HttpMethod::Get, ["users", "me"]) => {
				self.users_read += 1;
				Self::json(&json!({"data": {
					"id": USER_ID, "name": "The garden", "username": "garden",
				}}))
			}
			(HttpMethod::Get, ["users", USER_ID, "tweets"]) => self.page(parts),
			(HttpMethod::Post, ["tweets"]) => self.post(parts, body),
			(HttpMethod::Get, ["tweets", id]) => {
				let index = self.find(id)?;
				Self::json(&json!({
					"data": self.posts[index].json("", "note_post"),
				}))
			}
			(HttpMethod::Delete, ["tweets", id]) => {
				// assumed, no page saying what removing one twice answers
				let index = self.find(id)?;
				if !self.posts[index].is_own {
					return Err(Refusal::new(
						403,
						"",
						"You are not permitted to perform this action",
					));
				}
				if !self.keeps_posts {
					self.posts.remove(index);
				}
				Self::json(&json!({"data": {"deleted": !self.keeps_posts}}))
			}
			(HttpMethod::Post, ["media", "upload", "initialize"]) => {
				self.begin(body)
			}
			(HttpMethod::Post, ["media", "upload", id, "append"]) => {
				self.append(id, parts, body)
			}
			(HttpMethod::Post, ["media", "upload", id, "finalize"]) => {
				let index = self.upload(id)?;
				let processing = self.processing;
				let is_broken = self.breaks_media;
				let upload = &mut self.uploads[index];
				let size = upload.bytes().len();
				// assumed of one that was ended before
				if size != upload.total || upload.is_ended {
					return Err(Refusal::invalid("The upload is not whole"));
				}
				upload.is_ended = true;
				upload.processing = processing;
				Self::json(&upload.json(is_broken))
			}
			(HttpMethod::Get, ["media", "upload"]) => {
				parts.get_param("command").xpect_eq(Some("STATUS"));
				let index =
					self.upload(parts.get_param("media_id").unwrap())?;
				let is_broken = self.breaks_media;
				let upload = &mut self.uploads[index];
				assert!(upload.is_ended, "one is asked about once it ended");
				upload.processing = upload.processing.saturating_sub(1);
				let mut answer = upload.json(is_broken);
				if upload.processing == 0 && !is_broken {
					answer["data"]["processing_info"] =
						json!({"state": "succeeded", "progress_percent": 100});
				}
				Self::json(&answer)
			}
			(HttpMethod::Post, ["media", "metadata"]) => {
				let new = serde_json::from_slice::<Json>(body).unwrap();
				let index = self.upload(new["id"].as_str().unwrap())?;
				let text = new["metadata"]["alt_text"]["text"].as_str();
				let text = text.unwrap().to_string();
				if text.chars().count() > 1_000 {
					return Err(Refusal::invalid("The alt text is too long"));
				}
				self.uploads[index].alt_text = Some(text);
				Self::json(&json!({"data": {"id": new["id"]}}))
			}
			_ => panic!("no call of the reference is {method:?} {path:?}"),
		}
	}

	fn json(json: &Json) -> Answer {
		Response::with_json(json)
			.map_err(|err| Refusal::new(500, "internal-error", err.to_string()))
	}

	fn find(&self, id: &str) -> Result<usize, Refusal> {
		self.posts
			.iter()
			.position(|post| post.id.to_string() == id)
			.ok_or_else(Refusal::missing)
	}

	fn upload(&self, id: &str) -> Result<usize, Refusal> {
		self.uploads
			.iter()
			.position(|upload| upload.id == id && !upload.is_held)
			.ok_or_else(|| Refusal::invalid("Your media IDs are invalid."))
	}

	/// Assumed to leave out of a page what is excluded, so it may be short or
	/// empty with more to come.
	fn page(&self, parts: &RequestParts) -> Answer {
		let count = parts
			.get_param("max_results")
			.map_or(10, |count| count.parse::<usize>().unwrap());
		assert!((5..=100).contains(&count), "a page is of 5 to 100");
		parts
			.get_param("exclude")
			.xpect_eq(Some("retweets,replies"));
		let before = match parts.get_param("pagination_token") {
			None => u64::MAX,
			Some(token) => token
				.strip_prefix("7140w")
				.and_then(|id| id.parse::<u64>().ok())
				.ok_or_else(|| Refusal::invalid("The token is invalid"))?,
		};
		let rest = self
			.posts
			.iter()
			.rev()
			.filter(|post| post.is_own && post.id < before)
			.collect::<Vec<_>>();
		let page = &rest[..rest.len().min(count)];
		let note = match self.follows_guides {
			true => "note_tweet",
			false => "note_post",
		};
		// by the reference's name for them alone, `tweet.fields` being the
		// guides' and assumed to be passed over
		let fields = parts.get_param("post.fields").unwrap_or_default();
		let posts = page
			.iter()
			.filter(|post| !post.is_excluded)
			.map(|post| post.json(fields, note))
			.collect::<Vec<_>>();
		let mut meta = json!({ "result_count": posts.len() });
		if rest.len() > count {
			meta["next_token"] =
				json!(format!("7140w{}", page.last().unwrap().id));
		}
		Self::json(&match posts.is_empty() {
			true => json!({ "meta": meta }),
			false => json!({ "data": posts, "meta": meta }),
		})
	}

	fn begin(&mut self, body: &[u8]) -> Answer {
		let new = serde_json::from_slice::<Json>(body).unwrap();
		let media_type = new["media_type"].as_str().unwrap().to_string();
		let category = new["media_category"].as_str().unwrap().to_string();
		let total = new["total_bytes"].as_u64().unwrap() as usize;
		let (kind, most) = match category.as_str() {
			"tweet_image" => ("image/", 5_000_000),
			"tweet_gif" => ("image/gif", 15_000_000),
			"tweet_video" => ("video/", 512_000_000),
			_ => panic!("a post holds no `{category}`"),
		};
		if !UPLOADABLE.contains(&media_type.as_str())
			|| !media_type.starts_with(kind)
			|| total > most
		{
			return Err(Refusal::invalid("The file is not one X takes"));
		}
		self.made += 1;
		self.uploads.push(StoredUpload {
			id: (1_880_028_106_020_515_000 + self.made).to_string(),
			media_type,
			category,
			total,
			segments: Vec::new(),
			alt_text: None,
			is_ended: false,
			processing: 0,
			is_held: false,
		});
		Self::json(&self.uploads.last().unwrap().json(false))
	}

	fn append(
		&mut self,
		id: &str,
		parts: &RequestParts,
		body: &Bytes,
	) -> Answer {
		let index = self.upload(id)?;
		let content = parts.headers.first_raw("content-type").unwrap();
		let mut segment = None;
		let mut media = None;
		for part in Multipart::parse(content, body).unwrap().into_parts() {
			match part.name() {
				Some("segment_index") => {
					segment = part
						.media()
						.as_utf8()
						.unwrap()
						.parse::<usize>()
						.unwrap()
						.xsome()
				}
				Some("media") => media = part.media().bytes().clone().xsome(),
				name => panic!("a segment has no {name:?}"),
			}
		}
		let (segment, media) = (segment.unwrap(), media.unwrap());
		assert!(media.len() <= 8_000_000, "a segment is up to 8 MB");
		let segments = &mut self.uploads[index].segments;
		match segment.cmp(&segments.len()) {
			// one sent again, by "the segment's position in the file"
			core::cmp::Ordering::Less => segments[segment] = media,
			core::cmp::Ordering::Equal => segments.push(media),
			core::cmp::Ordering::Greater => panic!("a segment was left out"),
		}
		Self::json(&json!({"data": {"expires_at": 1_796_174_100}}))
	}

	fn post(&mut self, parts: &RequestParts, body: &[u8]) -> Answer {
		// 1. its key, ignored as it is for an app it is not enabled for
		let key = parts.headers.first_raw("idempotency-key").unwrap();
		assert!((1..=255).contains(&key.len()));
		// 2. what it says
		let new = serde_json::from_slice::<Json>(body).unwrap();
		for name in new.as_object().unwrap().keys() {
			["text", "media"].contains(&name.as_str()).xpect_true();
		}
		let text = new["text"].as_str().unwrap_or_default();
		let title = new["media"]["title"].as_str().map(str::to_string);
		let media_ids = match new.get("media") {
			None => Vec::new(),
			Some(media) => {
				for name in media.as_object().unwrap().keys() {
					["media_ids", "title"]
						.contains(&name.as_str())
						.xpect_true();
				}
				let ids = media["media_ids"].as_array().unwrap();
				assert!((1..=20).contains(&ids.len()));
				ids.iter()
					.map(|id| id.as_str().unwrap().to_string())
					.collect()
			}
		};
		if text.is_empty() && media_ids.is_empty() {
			return Err(Refusal::invalid("The post has no text"));
		}
		// assumed, no page having the words or the status of it
		if WeighedText::weigh(text) > self.longest_text {
			return Err(Refusal::invalid(format!(
				"The text is over {} characters",
				self.longest_text
			)));
		}
		// 3. the files it holds
		let mut held = Vec::new();
		for id in &media_ids {
			let index = self.upload(id)?;
			let upload = &self.uploads[index];
			if !upload.is_ended || upload.processing > 0 {
				return Err(Refusal::invalid("Your media IDs are invalid."));
			}
			held.push(index);
		}
		let is_image =
			|index: &usize| self.uploads[*index].category == "tweet_image";
		if held.len() > 1 && !held.iter().all(is_image) {
			return Err(Refusal::invalid("A post holds one GIF or video"));
		}
		// assumed, the reference giving a title to the card of a video and
		// saying nothing of one elsewhere
		if title.is_some()
			&& !held
				.iter()
				.all(|index| self.uploads[*index].category == "tweet_video")
		{
			return Err(Refusal::invalid("A title is for a video"));
		}
		// 4. out
		for index in held {
			self.uploads[index].is_held = true;
		}
		self.made += 1;
		let post = StoredPost {
			id: 1_346_889_436_627_000_000 + self.made,
			time: Timestamp::now(),
			text: text.into(),
			title,
			media_ids,
			is_excluded: false,
			is_own: true,
		};
		let answer = Self::json(&json!({
			"data": post.json("", "note_post"),
		}))?
		.with_status(StatusCode::new(201));
		self.posts.push(post);
		answer.xok()
	}
}

impl VendorMock for XMock {
	fn install(&self, app: &mut App) { app.add_plugins(XPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			let answer = this.service().reply(&parts, &body);
			answer.unwrap_or_else(Refusal::respond).xok()
		})
	}

	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		match refusal {
			MockRefusal::LapsedToken => Refusal::new(401, "", "Unauthorized"),
			MockRefusal::RefusedScope => Refusal::new(
				403,
				"missing-scopes",
				"The token lacks a scope of the call",
			),
			MockRefusal::Forbidden => Refusal::new(
				403,
				"",
				"You are not permitted to perform this action",
			),
			MockRefusal::NotFound => Refusal::missing(),
			MockRefusal::Unavailable => {
				Refusal::new(503, "", "Service Unavailable")
			}
			MockRefusal::QuotaSpent => Refusal::new(
				402,
				"credits-depleted",
				"The account has no credits left",
			),
			MockRefusal::Throttled { wait } => {
				let reset = Timestamp::now() + wait;
				return Refusal::new(429, "", "Rate limit exceeded")
					.respond()
					.with_header("x-rate-limit-remaining", "0")
					.with_header(
						"x-rate-limit-reset",
						&reset.secs().to_string(),
					)
					.with_header("retry-after", &wait.as_secs().to_string())
					.xsome();
			}
			// no page says how long a token of a page lasts
			MockRefusal::CursorExpired => return None,
		}
		.respond()
		.xsome()
	}

	/// Nothing here is watched.
	fn happen(&self, _: MockEvent) {}
}

const SCENE: &str = r#"
<XAccount bx:ref="garden" name="garden" client_id="garden-app" client_secret="X_CLIENT" secret="session"/>
<Router>
	<XPosts account=$entity:garden/>
</Router>
"#;

const SCOPES: &str = "media offline.access tweet.read tweet.write users.read";

async fn with_scene<Fut>(
	mock: &XMock,
	test: impl 'static + FnOnce(SocialClient, MockScene) -> Fut,
) where
	Fut: 'static + Future<Output = Result>,
{
	MockTransport::new(mock.clone())
		.with_scope(SCOPES)
		.run(SCENE, |scene| async move {
			test(scene.handle::<SocialClient>().await?, scene).await
		})
		.await
		.unwrap();
}

fn post(text: &str, embed: Option<SocialEmbed>) -> SocialPost {
	SocialPost {
		text: text.into(),
		title: None,
		embed,
	}
}

fn link(text: &str, url: &str) -> SocialPost {
	post(text, Some(SocialEmbed::Link(Url::parse(url).unwrap())))
}

async fn images(files: &[(&str, &str)]) -> SocialPost {
	let mut images = Vec::new();
	for (name, alt_text) in files {
		images.push(SocialImage {
			blob: blob(name).await,
			alt_text: (*alt_text).into(),
		});
	}
	post("Up at last", Some(SocialEmbed::Images(images)))
}

fn reason(err: BevyError) -> SocialRefusal {
	err.downcast_ref::<SocialRefused>().unwrap().reason.clone()
}

fn kind(err: &BevyError) -> ApiFailureKind {
	err.downcast_ref::<ApiError>().unwrap().failure.kind
}

#[beet::test(timeout_ms = 60_000)]
async fn conforms() {
	let mock = XMock::new();
	let ids = mock.ids().await;
	ids.posts.len().xpect_greater_than(80);
	with_scene(&mock, |social, scene| async move {
		SocialClient::run(social, scene.mock.clone(), ids).await
	})
	.await;
}

#[beet::test]
async fn says_whose_it_is() {
	with_scene(&XMock::new(), async |_, scene| {
		let account = scene
			.world()
			.with_state::<Query<&VendorAccount>, _>(|query| {
				query.iter().next().cloned()
			})
			.await
			.unwrap();
		let identity = account.check().await?;
		identity.id.xpect_eq(Some(USER_ID.into()));
		identity.name.xpect_eq(Some("garden".into()));
		OK
	})
	.await;
}

/// Whose posts they are is asked once for all the pages, being billed, and a
/// page with none is not the last.
#[beet::test]
async fn reads_every_page() {
	let mock = XMock::new();
	let state = mock.clone();
	let expected = mock.posts();
	with_scene(&mock, async move |social, _| {
		let mut listed = Vec::new();
		let mut empty = 0;
		let mut page = None;
		loop {
			let read = social.list(page).await?;
			empty += usize::from(read.items.is_empty());
			listed.extend(read.items.into_iter().map(|entry| entry.id));
			page = read.next;
			if page.is_none() {
				break;
			}
		}
		listed.xpect_eq(expected);
		empty.xpect_greater_than(0);
		state.service().users_read.xpect_eq(1);
		social
			.list(Some(PageCursor::new("7140w")))
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("no page of X's");
		OK
	})
	.await;
}

/// What was written is read back, whatever X makes of it.
#[beet::test]
async fn lists_the_words_written() {
	for follows_guides in [false, true] {
		let mock = XMock::new();
		mock.service().longest_text = 25_000;
		mock.service().follows_guides = follows_guides;
		let scene = SCENE.replace("garden/>", "garden longest_text=25000/>");
		MockTransport::new(mock.clone())
			.with_scope(SCOPES)
			.run(&scene, async |scene| {
				let social = scene.handle::<SocialClient>().await?;
				social.text_limit().chars.xpect_eq(25_000);
				let long = "Peas & beans. ".repeat(60);
				let url = "https://garden.example.com/open-day?a=1&b=2";
				for (post, expected) in [
					(post("Peas & <beans>", None), "Peas & <beans>".into()),
					(link("Come", url), format!("Come\n\n{url}")),
					(link(&long, url), format!("{}\n\n{url}", long.trim())),
					(
						images(&[("a.png", "A bed"), ("b.png", "A pea")]).await,
						"Up at last".into(),
					),
				] {
					social
						.post(post, PublishTime::Now, CallToken::mint())
						.await?;
					let entry = social.list(None).await?.items.swap_remove(0);
					entry.text.xpect_eq(expected);
					entry.url.unwrap().to_string().xpect_eq(format!(
						"https://x.com/i/web/status/{}",
						entry.id
					));
				}
				OK
			})
			.await
			.unwrap();
	}
}

/// Every image arrives with what it shows, whole and in its order.
#[beet::test]
async fn publishes_images() {
	let mock = XMock::new();
	let state = mock.clone();
	with_scene(&mock, async move |social, _| {
		let new = images(&[
			("seedling.png", "Two leaves"),
			("beds/peas.jpg", "Peas \"in\" flower"),
			("rain.gif", "Rain"),
		])
		.await;
		let receipt = social
			.post(new, PublishTime::Now, CallToken::mint())
			.await?;
		{
			let service = state.service();
			let made = service.posts.last().unwrap();
			made.id.to_string().as_str().xpect_eq(receipt.id.as_str());
			made.text.as_str().xpect_eq("Up at last");
			let uploads = &service.uploads;
			made.media_ids.xpect_eq(
				uploads
					.iter()
					.map(|upload| upload.id.clone())
					.collect::<Vec<_>>(),
			);
			for (upload, (name, media_type, alt_text)) in uploads.iter().zip([
				("seedling.png", "image/png", "Two leaves"),
				("beds/peas.jpg", "image/jpeg", "Peas \"in\" flower"),
				("rain.gif", "image/gif", "Rain"),
			]) {
				upload.bytes().xpect_eq(name.as_bytes().to_vec());
				upload.media_type.as_str().xpect_eq(media_type);
				upload.category.as_str().xpect_eq("tweet_image");
				upload.alt_text.as_deref().xpect_eq(Some(alt_text));
			}
		}
		// one GIF is animated
		social
			.post(
				images(&[("rain.gif", "Rain")]).await,
				PublishTime::Now,
				CallToken::mint(),
			)
			.await?;
		let service = state.service();
		let last = service.uploads.last().unwrap();
		last.category.as_str().xpect_eq("tweet_gif");
		OK
	})
	.await;
}

/// A video goes in segments of the size X takes, each in its place though one
/// is sent twice, and is waited for.
#[beet::test(timeout_ms = 60_000)]
async fn uploads_a_video_in_segments() {
	let mock = XMock::new();
	mock.service().processing = 2;
	let state = mock.clone();
	with_scene(&mock, async move |social, scene| {
		let bytes = (0..XApi::SEGMENT * 2 + 5)
			.map(|index| (index / 1_000) as u8)
			.collect::<Vec<_>>();
		let film = BlobStore::temp().blob(FwdPath::new("open-day.mov")?);
		film.insert(bytes.clone()).await?;
		let new = post("Come along", Some(SocialEmbed::Video(film)));
		// the answer to its first segment
		scene.mock.fail_after(1, MockFault::LoseReply);
		social
			.post(new, PublishTime::Now, CallToken::mint())
			.await?;
		let service = state.service();
		let [upload] = service.uploads.as_slice() else {
			panic!("one upload");
		};
		upload.segments.len().xpect_eq(3);
		(upload.bytes() == bytes).xpect_true();
		upload.media_type.as_str().xpect_eq("video/quicktime");
		upload.category.as_str().xpect_eq("tweet_video");
		upload.alt_text.is_none().xpect_true();
		service.posts.last().unwrap().media_ids.len().xpect_eq(1);
		OK
	})
	.await;
}

/// One that X cannot process is refused before anything is public.
#[beet::test(timeout_ms = 30_000)]
async fn refuses_a_broken_video() {
	let mock = XMock::new();
	mock.service().processing = 1;
	mock.service().breaks_media = true;
	let state = mock.clone();
	with_scene(&mock, async move |social, _| {
		let count = state.service().posts.len();
		let video = SocialEmbed::Video(blob("open-day.mp4").await);
		let new = post("Come along", Some(video));
		social
			.prepare(new, PublishTime::Now)
			.await
			.unwrap_err()
			.xmap(reason)
			.xpect_eq(SocialRefusal::Media);
		state.service().posts.len().xpect_eq(count);
		OK
	})
	.await;
}

/// A title is for the card of a video, and goes with it.
#[beet::test(timeout_ms = 30_000)]
async fn titles_a_video() {
	let mock = XMock::new();
	let state = mock.clone();
	with_scene(&mock, async move |social, _| {
		let video = SocialEmbed::Video(blob("open-day.mp4").await);
		let new = SocialPost {
			title: Some("Open day".into()),
			..post("Come along", Some(video))
		};
		social
			.post(new, PublishTime::Now, CallToken::mint())
			.await?;
		let service = state.service();
		let made = service.posts.last().unwrap();
		made.title.as_deref().xpect_eq(Some("Open day"));
		OK
	})
	.await;
}

/// A link is the last of the text, and counted as 23 characters however long.
#[beet::test]
async fn publishes_a_link() {
	let mock = XMock::new();
	let state = mock.clone();
	with_scene(&mock, async move |social, _| {
		let url = format!("https://garden.example.com/{}", "a".repeat(400));
		// 255 characters, two line breaks and a link
		let longest = "b".repeat(255);
		for (text, expected) in [
			(longest.as_str(), format!("{longest}\n\n{url}")),
			("", url.clone()),
		] {
			social
				.post(link(text, &url), PublishTime::Now, CallToken::mint())
				.await?;
			let service = state.service();
			service
				.posts
				.last()
				.unwrap()
				.text
				.clone()
				.xpect_eq(expected);
		}
		let over = social
			.check(&link(&"b".repeat(256), &url), PublishTime::Now)
			.unwrap_err();
		let SocialRefusal::TextTooLong { found, .. } = reason(over) else {
			panic!("too long");
		};
		found.chars.xpect_eq(281);
		OK
	})
	.await;
}

/// Whatever became of the answer, a post is removed, and only one of the
/// account's own.
#[beet::test(timeout_ms = 30_000)]
async fn removes_a_post() {
	let mock = XMock::new();
	let state = mock.clone();
	let posts = mock.posts();
	let other = mock.service().posts[120].id.to_string();
	with_scene(&mock, async move |social, scene| {
		let is_there =
			|id: &SocialPostId| state.service().find(id.as_str()).is_ok();
		scene.mock.fail_next(MockFault::LoseReply);
		social.remove(posts[0].clone()).await?;
		is_there(&posts[0]).xpect_false();
		// not removed, and asked again
		scene
			.mock
			.fail_next(MockFault::Refuse(MockRefusal::Unavailable));
		social.remove(posts[1].clone()).await?;
		is_there(&posts[1]).xpect_false();
		let err = social.remove(posts[1].clone()).await.unwrap_err();
		kind(&err).xpect_eq(ApiFailureKind::NotFound);

		let other = SocialPostId::parse(&other)?;
		let err = social.remove(other.clone()).await.unwrap_err();
		kind(&err).xpect_eq(ApiFailureKind::Forbidden);
		is_there(&other).xpect_true();

		state.service().keeps_posts = true;
		social
			.remove(posts[2].clone())
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("did not remove");
		OK
	})
	.await;
}

/// What is refused is said, by whom it is known first.
#[beet::test]
async fn says_why_a_post_is_refused() {
	let mock = XMock::new();
	let state = mock.clone();
	with_scene(&mock, async move |social, scene| {
		let now = PublishTime::Now;
		let check = |post: &SocialPost| {
			social.check(post, now).unwrap_err().xmap(reason)
		};
		// 1. what is known beforehand
		let embedded = [
			None,
			Some(SocialEmbed::Link(Url::parse("https://a.com")?)),
			images(&[("a.png", "A bed")]).await.embed,
		];
		for embed in embedded {
			let titled = SocialPost {
				title: Some("Open day".into()),
				..post("Come along", embed)
			};
			check(&titled).xpect_eq(SocialRefusal::NotAllowed);
		}
		let most = [("a.png", "A bed"); 21];
		check(&images(&most).await).xpect_eq(SocialRefusal::Media);
		social.check(&images(&most[..20]).await, now)?;
		let words = "a".repeat(1_001);
		check(&images(&[("a.png", &words)]).await)
			.xpect_eq(SocialRefusal::Media);
		social.check(&images(&[("a.png", &words[..1_000])]).await, now)?;
		for name in ["a.svg", "a.avif", "photo"] {
			check(&images(&[(name, "A bed")]).await)
				.xpect_eq(SocialRefusal::Media);
		}
		for name in ["song.mp3", "film"] {
			let video = SocialEmbed::Video(blob(name).await);
			check(&post("", Some(video))).xpect_eq(SocialRefusal::Media);
		}
		// 2. a file or a post X judges
		let huge = BlobStore::temp().blob(FwdPath::new("a.png")?);
		huge.insert(vec![0; 5_000_001]).await?;
		let huge = post(
			"",
			Some(SocialEmbed::Images(vec![SocialImage {
				blob: huge,
				alt_text: "A bed".into(),
			}])),
		);
		social
			.prepare(huge, now)
			.await
			.unwrap_err()
			.xmap(reason)
			.xpect_eq(SocialRefusal::Media);
		let publish =
			|| social.post(post("Come along", None), now, CallToken::mint());
		state.service().longest_text = 5;
		let err = publish().await.unwrap_err();
		err.to_string().xpect_contains("over 5 characters");
		reason(err).xpect_eq(SocialRefusal::Unknown("invalid-request".into()));
		// 3. or whoever asks
		for (refusal, expected) in [
			(MockRefusal::Forbidden, SocialRefusal::NotAllowed),
			(MockRefusal::RefusedScope, SocialRefusal::NotAllowed),
			(MockRefusal::QuotaSpent, SocialRefusal::Quota),
		] {
			scene.mock.fail_next(MockFault::Refuse(refusal));
			reason(publish().await.unwrap_err()).xpect_eq(expected);
		}
		OK
	})
	.await;
}

/// A post not prepared is not published without its files.
#[beet::test]
async fn publishes_what_is_prepared_alone() {
	let mock = XMock::new();
	let state = mock.clone();
	with_scene(&mock, async move |social, _| {
		let count = state.service().posts.len();
		let prepared = PreparedSocialPost {
			post: images(&[("a.png", "A bed")]).await,
			time: PublishTime::Now,
			upload_ids: Vec::new(),
		};
		social
			.publish(prepared, CallToken::mint())
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("once it is prepared");
		state.service().posts.len().xpect_eq(count);
		OK
	})
	.await;
}

/// Each verb needs the scopes of the calls it makes, and none beside them.
#[beet::test(timeout_ms = 30_000)]
async fn needs_the_scopes_it_uses() {
	let mock = XMock::new();
	let state = mock.clone();
	let posts = mock.posts();
	with_scene(&mock, async move |social, scene| {
		let expect_scopes = |verb: &str| {
			let needs = XPosts::scopes();
			let need = needs.iter().find(|need| need.used_by == verb).unwrap();
			let used = std::mem::take(&mut state.service().scopes);
			need.any_of.as_slice().xpect_eq(
				[ScopeSet::parse(
					&used.into_iter().collect::<Vec<_>>().join(" "),
				)]
				.as_slice(),
			);
		};
		state.service().scopes.clear();
		social.list(None).await?;
		expect_scopes("social/list");
		social.status(posts[0].clone()).await?;
		expect_scopes("social/status");
		let receipt = social
			.post(
				images(&[("a.png", "A bed")]).await,
				PublishTime::Now,
				CallToken::mint(),
			)
			.await?;
		social.status(receipt.id.clone()).await?;
		expect_scopes("social/publish");
		scene.mock.fail_next(MockFault::LoseReply);
		social.remove(receipt.id).await?;
		expect_scopes("social/remove");
		OK
	})
	.await;
}
