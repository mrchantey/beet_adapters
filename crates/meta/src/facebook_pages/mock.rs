//! [`FacebookMock`], a Page as its documentation has it, and the suite run over
//! it.
use crate::prelude::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;

/// One Page in memory.
#[derive(Clone)]
struct FacebookMock(Arc<Mutex<PageState>>);

#[derive(Default)]
struct PageState {
	posts: Vec<StoredPost>,
	photos: BTreeMap<String, StoredPhoto>,
	videos: BTreeMap<String, StoredVideo>,
	/// How many ids were made.
	made: u64,
	/// When the last post was made, unix seconds.
	now: i64,
}

/// A [Page post](https://developers.facebook.com/docs/graph-api/reference/page-post/).
#[derive(Clone)]
struct StoredPost {
	id: String,
	message: String,
	created: i64,
	/// When it goes out, for one that waits.
	scheduled: Option<i64>,
	link: Option<String>,
	/// The photos it holds.
	media: Vec<String>,
	/// Left out of a page after it was cut, for one nobody may see any more.
	is_expired: bool,
}

/// An unpublished [Page photo](https://developers.facebook.com/docs/graph-api/reference/page/photos/).
struct StoredPhoto {
	alt_text: Option<String>,
	is_temporary: bool,
	bytes: Bytes,
}

/// A video, uploaded in chunks.
#[derive(Default)]
struct StoredVideo {
	session: String,
	size: usize,
	bytes: Vec<u8>,
	title: Option<String>,
	/// How often its state was asked for since it was published, `None` until
	/// it is.
	asked: Option<usize>,
}

/// A refusal in the body of
/// <https://developers.facebook.com/docs/graph-api/guides/error-handling>. No
/// page gives the status beside each, which is assumed.
struct MetaRefusal {
	status: u16,
	code: u32,
	subcode: Option<u32>,
	message: &'static str,
}

impl MetaRefusal {
	const fn new(status: u16, code: u32, message: &'static str) -> Self {
		Self {
			status,
			code,
			subcode: None,
			message,
		}
	}

	const INVALID: Self = Self::new(400, 100, "Invalid parameter");
	/// Its subcode is on no page, and assumed.
	const NOT_FOUND: Self = Self {
		subcode: Some(33),
		..Self::new(
			400,
			100,
			"Unsupported get request. Object with ID does not exist",
		)
	};

	fn respond(&self) -> Response {
		let mut error = json!({
			"message": format!("(#{}) {}", self.code, self.message),
			"type": "OAuthException",
			"code": self.code,
			"fbtrace_id": "EJplcsCHuLu",
		});
		if let Some(subcode) = self.subcode {
			error["error_subcode"] = subcode.into();
		}
		Response::with_json(&json!({ "error": error }))
			.unwrap()
			.with_status(StatusCode::new(self.status))
	}
}

/// The fields of a form, a file being one.
struct Form(Vec<MultipartPart>);

impl Form {
	fn read(parts: &RequestParts, body: &[u8]) -> Result<Self, MetaRefusal> {
		parts
			.headers
			.first_raw("content-type")
			.filter(|content| content.starts_with("multipart/form-data"))
			.and_then(|content| Multipart::parse(content, body).ok())
			.map(|form| Self(form.into_parts()))
			.ok_or(MetaRefusal::INVALID)
	}
	fn file(&self, name: &str) -> Result<Bytes, MetaRefusal> {
		self.0
			.iter()
			.find(|part| part.name() == Some(name))
			.filter(|part| part.filename().is_some())
			.map(|part| part.media().bytes().clone())
			.ok_or(MetaRefusal::INVALID)
	}
	fn text(&self, name: &str) -> Option<String> {
		self.0
			.iter()
			.find(|part| part.name() == Some(name))
			.map(|part| part.media().as_utf8().unwrap().to_string())
	}
	fn number<T: core::str::FromStr>(
		&self,
		name: &str,
	) -> Result<T, MetaRefusal> {
		self.text(name)
			.and_then(|text| text.parse().ok())
			.ok_or(MetaRefusal::INVALID)
	}
}

impl StoredPost {
	/// The `fields` asked for, and its id with any.
	fn json(&self, parts: &RequestParts) -> Json {
		let mut json = json!({ "id": self.id });
		let fields =
			parts.get_param("fields").unwrap_or("message,created_time");
		for field in fields.split(',') {
			let value = match field {
				"message" if self.message.is_empty() => continue,
				"message" => self.message.as_str().into(),
				"created_time" => Self::time(self.created).into(),
				"permalink_url" => format!(
					"https://www.facebook.com/{}",
					self.id.replace('_', "/posts/")
				)
				.into(),
				"is_published" => self.scheduled.is_none().into(),
				// left out where there is none, and a float where there is
				"scheduled_publish_time" => match self.scheduled {
					Some(time) => (time as f64).into(),
					None => continue,
				},
				"id" => continue,
				_ => panic!("the mock has no field `{field}`"),
			};
			json[field] = value;
		}
		json
	}

	/// As every page's sample has one, ie `2019-01-02T18:31:28+0000`.
	fn time(secs: i64) -> String {
		Timestamp::from_secs(secs)
			.format_iso8601_secs()
			.replace('Z', "+0000")
	}
}

impl PageState {
	/// Posts on a page, however many more are asked for, `limit` being the most
	/// there may be.
	const PAGE: usize = 3;
	/// Bytes of a chunk, which Facebook chooses.
	const CHUNK: usize = 5;

	fn next_id(&mut self) -> String {
		self.made += 1;
		(1002088839990 + self.made).to_string()
	}

	fn add(
		&mut self,
		message: String,
		scheduled: Option<i64>,
		link: Option<String>,
		media: Vec<String>,
	) -> String {
		self.now += 60;
		let id = format!("{}_{}", FacebookMock::PAGE_ID, self.next_id());
		self.posts.push(StoredPost {
			id: id.clone(),
			message,
			created: self.now,
			scheduled,
			link,
			media,
			is_expired: false,
		});
		id
	}

	/// When a post waits for, within the narrowest window
	/// (<https://developers.facebook.com/documentation/pages-api/posts>).
	fn schedule(
		published: Option<bool>,
		time: Option<i64>,
	) -> Result<Option<i64>, MetaRefusal> {
		match (published.unwrap_or(true), time) {
			(true, None) => Ok(None),
			(false, Some(time)) => {
				let ahead = time - Timestamp::now().secs();
				(10 * 60..=30 * 24 * 60 * 60)
					.contains(&ahead)
					.then_some(Some(time))
					.ok_or(MetaRefusal::INVALID)
			}
			_ => Err(MetaRefusal::INVALID),
		}
	}

	/// `GET /{page-id}/published_posts`, by cursors
	/// (<https://developers.facebook.com/docs/graph-api/results>), a page of
	/// which may be empty and not the last.
	fn list(&self, parts: &RequestParts) -> Result<Json, MetaRefusal> {
		let published = self
			.posts
			.iter()
			.rev()
			.filter(|post| post.scheduled.is_none())
			.collect::<Vec<_>>();
		let number = |name| {
			parts
				.get_param(name)
				.map(|value| value.parse::<usize>())
				.transpose()
				.map_err(|_| MetaRefusal::INVALID)
		};
		let limit = number("limit")?.unwrap_or(25);
		if limit > 100 {
			return Err(MetaRefusal::INVALID);
		}
		let start = number("after")?.unwrap_or_default();
		let end = (start + limit.min(Self::PAGE)).min(published.len());
		let mut paging = json!({"cursors": {
			"before": start.to_string(), "after": end.to_string(),
		}});
		if end < published.len() {
			paging["next"] = format!(
				"https://graph.facebook.com/v27.0/{}/published_posts?after={end}",
				FacebookMock::PAGE_ID
			)
			.into();
		}
		let data = published[start..end]
			.iter()
			.filter(|post| !post.is_expired)
			.map(|post| post.json(parts))
			.collect::<Vec<_>>();
		Ok(json!({ "data": data, "paging": paging }))
	}

	/// `POST /{page-id}/feed`
	/// (<https://developers.facebook.com/docs/graph-api/reference/page/feed/#publish>),
	/// its photos by
	/// <https://developers.facebook.com/docs/graph-api/reference/page/photos/>.
	fn publish(&mut self, new: &Json) -> Result<Json, MetaRefusal> {
		let text = |name: &str| new[name].as_str().map(ToString::to_string);
		let message = text("message");
		let link = text("link");
		let media = new["attached_media"]
			.as_array()
			.into_iter()
			.flatten()
			.map(|media| media["media_fbid"].as_str().unwrap().to_string())
			.collect::<Vec<_>>();
		if message.is_none() && link.is_none() && media.is_empty() {
			return Err(MetaRefusal::INVALID);
		}
		let scheduled = Self::schedule(
			new["published"].as_bool(),
			new["scheduled_publish_time"].as_i64(),
		)?;
		// the photos of one that waits were uploaded for it, and it says so
		let is_held = media.iter().all(|id| {
			self.photos
				.get(id)
				.is_some_and(|photo| photo.is_temporary == scheduled.is_some())
		});
		let is_said = media.is_empty()
			|| scheduled.is_none()
			|| new["unpublished_content_type"] == "SCHEDULED";
		if !is_held || !is_said {
			return Err(MetaRefusal::INVALID);
		}
		let message = message.unwrap_or_default();
		if self.posts.last().is_some_and(|last| {
			last.message == message && last.link == link && last.media == media
		}) {
			return Err(MetaRefusal::new(400, 506, "Duplicate Post"));
		}
		Ok(json!({ "id": self.add(message, scheduled, link, media) }))
	}

	/// `POST /{page-id}/photos`, unpublished
	/// (<https://developers.facebook.com/docs/graph-api/reference/page/photos/>).
	fn upload_photo(&mut self, form: &Form) -> Result<Json, MetaRefusal> {
		let bytes = form.file("source")?;
		if form.text("published").as_deref() != Some("false") {
			return Err(MetaRefusal::INVALID);
		}
		if !bytes.starts_with(FacebookMock::PHOTO) {
			return Err(MetaRefusal::new(
				400,
				324,
				"Missing or invalid image file",
			));
		}
		let id = self.next_id();
		self.photos.insert(id.clone(), StoredPhoto {
			alt_text: form.text("alt_text_custom"),
			is_temporary: form.text("temporary").as_deref() == Some("true"),
			bytes,
		});
		Ok(json!({ "id": id }))
	}

	/// `POST /{page-id}/videos` by `upload_phase`, its fields as
	/// <https://developers.facebook.com/docs/graph-api/reference/page/videos/>
	/// has them. No page walks through them, so which phase answers which is
	/// assumed.
	fn upload_video(&mut self, form: &Form) -> Result<Json, MetaRefusal> {
		let phase = form.text("upload_phase").ok_or(MetaRefusal::INVALID)?;
		if phase == "start" {
			let (id, session) = (self.next_id(), self.next_id());
			let size = form.number("file_size")?;
			self.videos.insert(id.clone(), StoredVideo {
				session: session.clone(),
				size,
				..default()
			});
			return Ok(json!({
				"upload_session_id": session, "video_id": id,
				"start_offset": "0",
				"end_offset": Self::CHUNK.min(size).to_string(),
			}));
		}
		let session =
			form.text("upload_session_id").ok_or(MetaRefusal::INVALID)?;
		let (id, video) = self
			.videos
			.iter_mut()
			.find(|(_, video)| {
				video.session == session && video.asked.is_none()
			})
			.ok_or(MetaRefusal::INVALID)?;
		match phase.as_str() {
			"transfer" => {
				let start = form.number::<usize>("start_offset")?;
				let end = (start + Self::CHUNK).min(video.size);
				let chunk = form.file("video_file_chunk")?;
				if start != video.bytes.len() || chunk.len() != end - start {
					return Err(MetaRefusal::new(
						400,
						6001,
						"There was a problem uploading your video. Please try \
						 again.",
					));
				}
				video.bytes.extend_from_slice(&chunk);
				Ok(json!({
					"start_offset": end.to_string(),
					"end_offset":
						(end + Self::CHUNK).min(video.size).to_string(),
				}))
			}
			"finish" if video.bytes.len() == video.size => {
				let published = form.text("published");
				let time = form.number("scheduled_publish_time").ok();
				let scheduled = Self::schedule(
					published.map(|published| published == "true"),
					time,
				)?;
				video.title = form.text("title");
				video.asked = Some(0);
				let media = vec![id.clone()];
				let message = form.text("description").unwrap_or_default();
				self.add(message, scheduled, None, media);
				Ok(json!({ "success": true }))
			}
			"cancel" => {
				let id = id.clone();
				self.videos.remove(&id);
				Ok(json!({ "success": true }))
			}
			_ => Err(MetaRefusal::INVALID),
		}
	}

	/// `GET /{video-id}?fields=status`, processed by the second time it is
	/// asked for
	/// (<https://developers.facebook.com/documentation/video-api/guides/reels-publishing>).
	fn video(&mut self, id: &str) -> Result<Json, MetaRefusal> {
		let is_waiting = self.posts.iter().any(|post| {
			post.scheduled.is_some() && post.media == [id.to_string()]
		});
		let video = self.videos.get_mut(id).ok_or(MetaRefusal::NOT_FOUND)?;
		let is_ready = video.asked.is_some_and(|asked| asked > 0);
		video.asked = video.asked.map(|asked| asked + 1);
		let phase = |is_done: bool| match is_done {
			true => "complete",
			false => "not_started",
		};
		Ok(json!({ "id": id, "status": {
			"video_status": match is_ready {
				true => "ready",
				false => "processing",
			},
			"uploading_phase": {"status": phase(true)},
			"processing_phase": {"status": phase(is_ready)},
			"publishing_phase": {"status": phase(is_ready && !is_waiting)},
		}}))
	}
}

impl FacebookMock {
	const PAGE_ID: &'static str = "1755847768034402";
	/// What a photo starts with, as a PNG does.
	const PHOTO: &'static [u8] = b"\x89PNG";
	const VIDEO: &'static [u8] = b"twelve bytes";

	fn new() -> Self {
		let mut state = PageState {
			now: 1_700_000_000,
			..default()
		};
		for index in 1..=10 {
			state.add(format!("Seedling {index}"), None, None, Vec::new());
			// the whole second page
			state.posts.last_mut().unwrap().is_expired =
				(5..=7).contains(&index);
		}
		// what a photo alone reads as
		state.posts[0].message.clear();
		let later = Timestamp::now().secs() + 60 * 60;
		state.add("Seedling 11".into(), Some(later), None, Vec::new());
		Self(Arc::new(Mutex::new(state)))
	}

	async fn ids(&self) -> Result<SocialMockIds> {
		let posts = self
			.0
			.lock()
			.unwrap()
			.posts
			.iter()
			.rev()
			.filter(|post| post.scheduled.is_none() && !post.is_expired)
			.map(|post| SocialPostId::parse(&post.id))
			.collect::<Result<Vec<_>>>()?;
		SocialMockIds {
			posts,
			image: Some(MockFiles::file("seedling.png", Self::PHOTO).await?),
			video: Some(MockFiles::file("seedling.mp4", Self::VIDEO).await?),
		}
		.xok()
	}

	fn reply(
		&self,
		parts: &RequestParts,
		body: &[u8],
	) -> Result<Json, MetaRefusal> {
		let mut state = self.0.lock().unwrap();
		let path = parts
			.url()
			.path()
			.iter()
			.map(SmolStr::as_str)
			.collect::<Vec<_>>();
		let host = parts.url().host().unwrap_or_default();
		match (host, *parts.method(), path.as_slice()) {
			(_, HttpMethod::Get, ["v27.0", "me"]) => Ok(json!({
				"id": Self::PAGE_ID, "name": "Community Garden",
			})),
			(_, HttpMethod::Get, ["v27.0", "me", "published_posts"]) => {
				state.list(parts)
			}
			(_, HttpMethod::Post, ["v27.0", "me", "feed"]) => {
				let new = serde_json::from_slice::<Json>(body)
					.map_err(|_| MetaRefusal::INVALID)?;
				state.publish(&new)
			}
			(_, HttpMethod::Post, ["v27.0", "me", "photos"]) => {
				state.upload_photo(&Form::read(parts, body)?)
			}
			(
				"graph-video.facebook.com",
				HttpMethod::Post,
				["v27.0", "me", "videos"],
			) => state.upload_video(&Form::read(parts, body)?),
			(_, HttpMethod::Get, ["v27.0", id]) if id.contains('_') => state
				.posts
				.iter()
				.find(|post| post.id == *id)
				.map(|post| post.json(parts))
				.ok_or(MetaRefusal::NOT_FOUND),
			(_, HttpMethod::Get, ["v27.0", id]) => state.video(id),
			_ => Err(MetaRefusal::INVALID),
		}
	}
}

impl VendorMock for FacebookMock {
	fn install(&self, app: &mut App) { app.add_plugins(MetaPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let is_known = parts
				.headers
				.first_raw("authorization")
				.and_then(|sent| sent.strip_prefix("Bearer "))
				.is_some_and(|sent| {
					sent.starts_with(MockTransport::CREDENTIAL)
				});
			if !is_known {
				return MetaRefusal::new(
					401,
					190,
					"Invalid OAuth 2.0 Access Token",
				)
				.respond()
				.xok();
			}
			let body = body.into_bytes().await?;
			match this.reply(&parts, &body) {
				Ok(reply) => Response::with_json(&reply),
				Err(refusal) => refusal.respond().xok(),
			}
		})
	}

	/// By <https://developers.facebook.com/docs/graph-api/guides/error-handling>
	/// and
	/// <https://developers.facebook.com/docs/graph-api/overview/rate-limiting>.
	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		match refusal {
			MockRefusal::LapsedToken => MetaRefusal {
				subcode: Some(463),
				..MetaRefusal::new(401, 190, "Access token has expired")
			},
			MockRefusal::RefusedScope => MetaRefusal::new(
				403,
				283,
				"Requires extended permission: pages_read_engagement",
			),
			MockRefusal::Forbidden => MetaRefusal::new(
				400,
				368,
				"The action attempted has been deemed abusive or is otherwise \
				 disallowed",
			),
			// it is told in whole minutes, so never as seconds
			MockRefusal::Throttled { wait } if wait.as_secs() < 60 => {
				return None;
			}
			MockRefusal::Throttled { wait } => {
				let usage = json!({ (Self::PAGE_ID): [{
					"type": "pages",
					"call_count": 100,
					"total_cputime": 25,
					"total_time": 25,
					"estimated_time_to_regain_access": wait.as_secs() / 60,
				}]});
				return MetaRefusal::new(
					400,
					80001,
					"There have been too many calls to this Page account. Wait \
					 a bit and try again.",
				)
				.respond()
				.with_header("x-business-use-case-usage", &usage.to_string())
				.xsome();
			}
			MockRefusal::NotFound => MetaRefusal::NOT_FOUND,
			MockRefusal::Unavailable => {
				MetaRefusal::new(500, 2, "Service temporarily unavailable")
			}
			// on no page
			MockRefusal::QuotaSpent | MockRefusal::CursorExpired => {
				return None;
			}
		}
		.respond()
		.xsome()
	}

	/// Nothing here is watched.
	fn happen(&self, _: MockEvent) {}
}

/// Run `test` with a Page, its account and its tag.
async fn with_scene<Fut>(
	mock: FacebookMock,
	test: impl 'static + FnOnce(SocialClient, MockScene) -> Fut,
) -> Result
where
	Fut: 'static + Future<Output = Result>,
{
	MockTransport::new(mock)
		.run(
			r#"
<MetaAccount bx:ref="garden" name="garden" secret="GARDEN_PAGE"/>
<Router>
	<FacebookPages account=$entity:garden/>
</Router>
"#,
			|scene| async move {
				test(scene.handle::<SocialClient>().await?, scene).await
			},
		)
		.await
}

#[beet::test(timeout_ms = 30_000)]
async fn conforms() {
	let mock = FacebookMock::new();
	let ids = mock.ids().await.unwrap();
	with_scene(mock, |social, scene| async move {
		SocialClient::run(social, scene.mock.clone(), ids).await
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

/// Each photo of a scheduled post is uploaded for it, in order and described.
#[beet::test]
async fn schedules_an_album() {
	let mock = FacebookMock::new();
	let state = mock.0.clone();
	with_scene(mock, |social, _| async move {
		let mut images = Vec::new();
		for name in ["bed", "shed"] {
			let photo = [FacebookMock::PHOTO, name.as_bytes()].concat();
			images.push(SocialImage {
				blob: MockFiles::file(&format!("{name}.png"), photo).await?,
				alt_text: format!("A {name}"),
			});
		}
		let at = Timestamp::from_secs(Timestamp::now().secs() + 60 * 60);
		let receipt = social
			.post(
				post("", Some(SocialEmbed::Images(images))),
				PublishTime::At(at),
				CallToken::mint(),
			)
			.await?;
		receipt.state.xpect_eq(SocialPostState::Scheduled(at));
		let state = state.lock().unwrap();
		let stored = state.posts.last().unwrap();
		stored.scheduled.xpect_eq(Some(at.secs()));
		stored
			.media
			.iter()
			.map(|id| {
				let photo = &state.photos[id];
				(photo.alt_text.clone().unwrap(), photo.bytes[4..].to_vec())
			})
			.collect::<Vec<_>>()
			.xpect_eq(vec![
				("A bed".to_string(), b"bed".to_vec()),
				("A shed".to_string(), b"shed".to_vec()),
			]);
		OK
	})
	.await
	.unwrap();
}

/// A video arrives whole and with its title, is processed, and is then public.
#[beet::test]
async fn publishes_a_video() {
	let mock = FacebookMock::new();
	let state = mock.0.clone();
	with_scene(mock, |social, _| async move {
		let video = MockFiles::file("open.mp4", FacebookMock::VIDEO).await?;
		let receipt = social
			.post(
				SocialPost {
					title: Some("Open day".into()),
					..post("Come along", Some(SocialEmbed::Video(video)))
				},
				PublishTime::Now,
				CallToken::mint(),
			)
			.await?;
		receipt.state.xpect_eq(SocialPostState::Processing);
		{
			let state = state.lock().unwrap();
			let stored = &state.videos[receipt.id.as_str()];
			stored.bytes.as_slice().xpect_eq(FacebookMock::VIDEO);
			stored.title.as_deref().xpect_eq(Some("Open day"));
		}
		social
			.settled(receipt.id, Duration::from_secs(5))
			.await?
			.xpect_eq(SocialPostState::Published { url: None });
		OK
	})
	.await
	.unwrap();
}

/// An upload that is discarded is given up at Facebook too.
#[beet::test]
async fn cancels_a_video() {
	let mock = FacebookMock::new();
	let state = mock.0.clone();
	with_scene(mock, |social, _| async move {
		let video = MockFiles::file("open.mp4", FacebookMock::VIDEO).await?;
		let post = post("Come along", Some(SocialEmbed::Video(video)));
		let prepared = social.prepare(post, PublishTime::Now).await?;
		state.lock().unwrap().videos.len().xpect_eq(1);
		social.discard(prepared).await?;
		state.lock().unwrap().videos.len().xpect_eq(0);
		OK
	})
	.await
	.unwrap();
}

/// Why each post was refused.
#[beet::test]
async fn says_why_a_post_is_refused() {
	with_scene(FacebookMock::new(), |social, scene| async move {
		let reason = |answer: Result<()>| {
			answer
				.unwrap_err()
				.downcast_ref::<SocialRefused>()
				.unwrap()
				.reason
				.clone()
		};
		let photo = |name: &'static str, bytes: Vec<u8>| async move {
			SocialEmbed::Images(vec![SocialImage {
				blob: MockFiles::file(name, bytes).await?,
				alt_text: "A shed".into(),
			}])
			.xok::<BevyError>()
		};
		// 1. before anybody is asked
		let asked = scene.mock.calls().len();
		let minutes = |minutes: u64| {
			PublishTime::At(
				Timestamp::now() + Duration::from_secs(minutes * 60),
			)
		};
		for (post, time, expected) in [
			(
				SocialPost {
					title: Some("Open day".into()),
					..post("Come along", None)
				},
				PublishTime::Now,
				SocialRefusal::NotAllowed,
			),
			(
				post("", Some(photo("shed.webp", vec![0]).await?)),
				PublishTime::Now,
				SocialRefusal::Media,
			),
			(
				post(
					"",
					Some(SocialEmbed::Video(
						MockFiles::file("shed.png", "").await?,
					)),
				),
				PublishTime::Now,
				SocialRefusal::Media,
			),
			(post("Soon", None), minutes(5), SocialRefusal::NotAllowed),
			(
				post("Late", None),
				minutes(31 * 24 * 60),
				SocialRefusal::NotAllowed,
			),
		] {
			reason(social.check(&post, time)).xpect_eq(expected);
		}
		scene.mock.calls().len().xpect_eq(asked);
		// 2. a file too large, or no photo whatever its name
		for bytes in [vec![0; 10 * 1024 * 1024 + 1], vec![0]] {
			let post = post("", Some(photo("shed.png", bytes).await?));
			let prepared = social.prepare(post, PublishTime::Now).await;
			reason(prepared.map(drop)).xpect_eq(SocialRefusal::Media);
		}
		// 3. the same twice in a row
		let publish = || {
			let post = post("Come along", None);
			social.post(post, PublishTime::Now, CallToken::mint())
		};
		publish().await?;
		reason(publish().await.map(drop)).xpect_eq(SocialRefusal::Duplicate);
		OK
	})
	.await
	.unwrap();
}
