//! [`LinkedInMock`], answering as LinkedIn's pages of
//! [Posts](https://learn.microsoft.com/en-us/linkedin/marketing/community-management/shares/posts-api),
//! [Images](https://learn.microsoft.com/en-us/linkedin/marketing/community-management/shares/images-api),
//! [Videos](https://learn.microsoft.com/en-us/linkedin/marketing/community-management/shares/videos-api)
//! and [error responses](https://learn.microsoft.com/en-us/linkedin/marketing/error-responses)
//! have it. What no page says is marked `assumed`.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;

/// The page of a community garden, and the profile of one who tends it.
#[derive(Clone)]
struct LinkedInMock(Arc<Mutex<Feed>>);

#[derive(Default)]
struct Feed {
	/// The newest last.
	posts: Vec<Json>,
	/// How many were made, one removed being counted.
	made: usize,
	files: Vec<StoredFile>,
}

struct StoredFile {
	urn: String,
	owner: String,
	/// Of a video as it was said, none for an image.
	size: Option<usize>,
	/// What came, with the name each part was given.
	parts: Vec<Option<(String, Vec<u8>)>>,
	status: &'static str,
	/// How often it is said to be `PROCESSING` before it is `AVAILABLE`.
	processing: usize,
}

struct Refusal(u16, &'static str, String);

impl Refusal {
	fn invalid(message: impl Into<String>) -> Self {
		Self(400, "INVALID_REQUEST", message.into())
	}

	fn missing() -> Self {
		Self(404, "NOT_FOUND", "Could not find entity".into())
	}

	fn respond(self) -> Response {
		let Self(status, code, message) = self;
		Response::with_json(&json!({
			"status": status, "code": code, "message": message,
		}))
		.unwrap()
		.with_status(StatusCode::new(status))
	}
}

impl StoredFile {
	fn bytes(&self) -> Vec<u8> {
		self.parts
			.iter()
			.flatten()
			.flat_map(|(_, bytes)| bytes.iter().copied())
			.collect()
	}
}

impl LinkedInMock {
	const PAGE: &'static str = "urn:li:organization:2414183";
	/// By the sample of
	/// [Sign In with LinkedIn](https://learn.microsoft.com/en-us/linkedin/consumer/integrations/self-serve/sign-in-with-linkedin-v2).
	const MEMBER: &'static str = "urn:li:person:782bbtaQ";
	const PART: usize = 4_194_304;
	/// The most posts of an answer, however many are asked for.
	const LISTED: usize = 4;
	const FILES: &'static str = "https://www.linkedin.com/dms-uploads";

	/// Ten posts anybody sees, and two that an advertisement alone shows.
	fn new() -> Self {
		let mut feed = Feed::default();
		for index in 0..12_i64 {
			let created = 1_772_000_000_000 + index * 86_400_000;
			feed.posts.push(json!({
				"id": match index % 2 {
					0 => format!("urn:li:share:{}", 6844785523593134080 + index),
					_ => format!("urn:li:ugcPost:{}", 68447855235931240 + index),
				},
				"author": Self::PAGE,
				"commentary": format!(r"What we sowed in week {index} \(all of it\)."),
				"visibility": "PUBLIC",
				"lifecycleState": "PUBLISHED",
				"distribution": {
					"feedDistribution": match index {
						3 | 8 => "NONE",
						_ => "MAIN_FEED",
					},
				},
				"createdAt": created,
				// one that was processed for long comes out after the next
				"publishedAt": match index {
					5 => created + 90_000_000,
					_ => created,
				},
			}));
		}
		Self(Arc::new(Mutex::new(feed)))
	}

	fn feed(&self) -> MutexGuard<'_, Feed> { self.0.lock().unwrap() }

	async fn ids(&self) -> SocialMockIds {
		let mut posts = self
			.feed()
			.posts
			.iter()
			.filter(|post| post["distribution"]["feedDistribution"] != "NONE")
			.cloned()
			.collect::<Vec<_>>();
		posts.sort_by_key(|post| {
			core::cmp::Reverse(post["publishedAt"].as_i64())
		});
		SocialMockIds {
			posts: posts
				.iter()
				.map(|post| {
					SocialPostId::parse(post["id"].as_str().unwrap()).unwrap()
				})
				.collect(),
			// their store serves no url
			image: Some(Self::blob("seedling.png", b"png".to_vec()).await),
			video: Some(Self::blob("open.mp4", Self::film(80_000)).await),
			tells_lost: false,
		}
	}

	async fn blob(name: &str, bytes: Vec<u8>) -> Blob {
		let blob = BlobStore::temp().blob(FwdPath::new(name).unwrap());
		blob.insert(bytes).await.unwrap();
		blob
	}

	fn film(length: usize) -> Vec<u8> {
		(0..length).map(|index| (index % 251) as u8).collect()
	}

	fn reply(
		&self,
		parts: &RequestParts,
		body: &[u8],
	) -> Result<Response, Refusal> {
		let mut feed = self.feed();
		let path = parts
			.url()
			.path()
			.iter()
			.map(SmolStr::as_str)
			.collect::<Vec<_>>();
		match path.as_slice() {
			["v2", "userinfo"] => {
				return Self::json(json!({
					"sub": "782bbtaQ", "name": "John Doe",
					"given_name": "John", "family_name": "Doe",
				}));
			}
			["dms-uploads", place, part] => {
				return feed.upload(place, part, parts, body);
			}
			["rest", ..] => Self::check_rest(parts)?,
			_ => return Err(Refusal::missing()),
		}
		let is = |name: &str, value: &str| parts.get_param(name) == Some(value);
		let read = || {
			serde_json::from_slice::<Json>(body)
				.map_err(|err| Refusal::invalid(err.to_string()))
		};
		match (*parts.method(), &path[1..]) {
			(HttpMethod::Get, ["posts"]) => feed.list(parts),
			(HttpMethod::Post, ["posts"]) => feed.publish(read()?),
			(HttpMethod::Get, ["posts", id]) => {
				let index = feed.find(id)?;
				Self::json(feed.posts[index].clone())
			}
			(HttpMethod::Delete, ["posts", id]) => {
				// "Post deletions are idempotent"
				if let Ok(index) = feed.find(id) {
					feed.posts.remove(index);
				}
				Response::from_status(StatusCode::NO_CONTENT).xok()
			}
			(HttpMethod::Post, [resource @ ("images" | "videos")])
				if is("action", "initializeUpload") =>
			{
				feed.open(resource, read()?)
			}
			(HttpMethod::Post, ["videos"])
				if is("action", "finalizeUpload") =>
			{
				feed.finish(read()?)
			}
			(HttpMethod::Get, ["images" | "videos", id]) => feed.file(id),
			_ => Err(Refusal::invalid("no such call")),
		}
	}

	fn json(json: Json) -> Result<Response, Refusal> {
		Response::with_json(&json).unwrap().xok()
	}

	/// What each call beneath `rest` carries, an id's colons being escaped by
	/// [protocol 2.0.0](https://learn.microsoft.com/en-us/linkedin/shared/api-guide/concepts/protocol-version).
	fn check_rest(parts: &RequestParts) -> Result<(), Refusal> {
		match parts.headers.first_raw("linkedin-version") {
			Some("202611") => {}
			Some(version) => {
				return Err(Refusal(
					426,
					"NONEXISTENT_VERSION",
					format!("Requested version {version} is not active"),
				));
			}
			None => {
				return Err(Refusal(
					400,
					"VERSION_MISSING",
					"A version must be present. Please specify a version by \
					 adding the Linkedin-Version header."
						.into(),
				));
			}
		}
		if parts.headers.first_raw("x-restli-protocol-version") != Some("2.0.0")
		{
			return Err(Refusal::invalid("not of protocol 2.0.0"));
		}
		let url = parts.url().to_string();
		match url.trim_start_matches("https://").contains([':', '(', ',']) {
			true => Err(Refusal::invalid("Syntax exception in path variables")),
			false => Ok(()),
		}
	}
}

impl Feed {
	fn find(&self, id: &str) -> Result<usize, Refusal> {
		self.posts
			.iter()
			.position(|post| post["id"] == id)
			.ok_or_else(Refusal::missing)
	}

	/// By "Find Posts by Authors".
	fn list(&self, parts: &RequestParts) -> Result<Response, Refusal> {
		let number = |name: &str| {
			parts
				.get_param(name)
				.and_then(|number| number.parse::<usize>().ok())
				.ok_or(Refusal::invalid(format!("`{name}` is no number")))
		};
		let (start, count) = (number("start")?, number("count")?);
		let author = parts.get_param("author").unwrap_or_default();
		if parts.get_param("q") != Some("author")
			|| parts.get_param("sortBy") != Some("CREATED")
			|| parts.headers.first_raw("x-restli-method") != Some("FINDER")
			|| !(1..=100).contains(&count)
			|| author != LinkedInMock::PAGE
		{
			return Err(Refusal::invalid("no such finder"));
		}
		let page = count.min(LinkedInMock::LISTED);
		let elements = self
			.posts
			.iter()
			.rev()
			.filter(|post| post["author"] == author)
			.skip(start)
			.take(page)
			.cloned()
			.collect::<Vec<_>>();
		let mut links = Vec::new();
		let link = |rel: &str, start: usize| {
			json!({"type": "application/json", "rel": rel, "href": format!(
				"/rest/posts?author=urn%3Ali%3Aorganization%3A2414183&count={count}&q=author&start={start}",
			)})
		};
		if start > 0 {
			links.push(link("prev", start.saturating_sub(page)));
		}
		if start + page < self.posts.len() {
			links.push(link("next", start + page));
		}
		LinkedInMock::json(json!({
			"paging": {"start": start, "count": count, "links": links},
			"elements": elements,
		}))
	}

	fn publish(&mut self, mut post: Json) -> Result<Response, Refusal> {
		// 1. what every post says
		let is_whole = post["visibility"] == "PUBLIC"
			&& post["lifecycleState"] == "PUBLISHED"
			&& post["isReshareDisabledByAuthor"] == false
			&& post["distribution"]
				== json!({
					"feedDistribution": "MAIN_FEED",
					"targetEntities": [],
					"thirdPartyDistributionChannels": [],
				});
		let author = post["author"].as_str().unwrap_or_default().to_string();
		if !is_whole
			|| ![LinkedInMock::PAGE, LinkedInMock::MEMBER]
				.contains(&author.as_str())
		{
			return Err(Refusal::invalid("the post is not whole"));
		}
		// 2. what it holds
		self.check_content(&author, &post["content"])?;
		if let Some(same) = self.posts.iter().rev().take(10).find(|other| {
			other["author"] == post["author"]
				&& other["commentary"] == post["commentary"]
		}) {
			return Err(Refusal(
				422,
				"UNPROCESSABLE_ENTITY",
				format!(
					"Content is a duplicate of {}",
					same["id"].as_str().unwrap()
				),
			));
		}
		// 3. made
		self.made += 1;
		let id = format!("urn:li:share:{}", 7000000000000000000 + self.made);
		let now = Timestamp::now().millis();
		post["id"] = id.as_str().into();
		post["createdAt"] = now.into();
		post["publishedAt"] = now.into();
		self.posts.push(post);
		Response::from_status(StatusCode::CREATED)
			.with_header("x-restli-id", &id)
			.xok()
	}

	fn check_content(
		&self,
		author: &str,
		content: &Json,
	) -> Result<(), Refusal> {
		let Some(content) = content.as_object() else {
			return Ok(());
		};
		let is_ready = |media: &Json, kind: &str| {
			self.files.iter().any(|file| {
				media["id"] == file.urn.as_str()
					&& file.urn.starts_with(kind)
					&& file.owner == author
					&& file.status == "AVAILABLE"
			})
		};
		let is_taken = content.len() == 1
			&& match content.iter().next().unwrap() {
				(kind, article) if kind == "article" => {
					let title = article["title"].as_str().unwrap_or_default();
					article["source"].is_string()
						&& (1..400).contains(&title.chars().count())
				}
				(kind, media) if kind == "media" => {
					is_ready(media, "urn:li:image:")
						|| is_ready(media, "urn:li:video:")
				}
				(kind, album) if kind == "multiImage" => {
					album["images"].as_array().is_some_and(|images| {
						(2..=20).contains(&images.len())
							&& images
								.iter()
								.all(|image| is_ready(image, "urn:li:image:"))
					})
				}
				_ => false,
			};
		match is_taken {
			true => Ok(()),
			false => Err(Refusal(
				422,
				"UNPROCESSABLE_ENTITY",
				"Error validating the post".into(),
			)),
		}
	}

	/// By "Initialize Image Upload" and "Initialize Video Upload".
	fn open(
		&mut self,
		resource: &str,
		body: Json,
	) -> Result<Response, Refusal> {
		let asked = &body["initializeUploadRequest"];
		let owner = asked["owner"].as_str().unwrap_or_default().to_string();
		if ![LinkedInMock::PAGE, LinkedInMock::MEMBER].contains(&owner.as_str())
		{
			return Err(Refusal::invalid("no such owner"));
		}
		let place = self.files.len();
		let address = |part: usize| {
			format!("{}/{place}/{part}?ca=vector&v=beta", LinkedInMock::FILES)
		};
		let mut file = StoredFile {
			urn: format!("urn:li:image:C4E10AQFoyyAjHPM{place}"),
			owner,
			size: None,
			parts: vec![None],
			status: "WAITING_UPLOAD",
			processing: 1,
		};
		let value = if resource == "images" {
			json!({
				"uploadUrlExpiresAt": 1650567510704_i64,
				"uploadUrl": address(0),
				"image": file.urn,
			})
		} else {
			let size = asked["fileSizeBytes"]
				.as_u64()
				.filter(|size| (75_000..=500_000_000).contains(size))
				.ok_or(Refusal::invalid("no size of a video"))?
				as usize;
			file.urn = format!("urn:li:video:C5505AQH-oV1qvnFtK{place}");
			file.size = Some(size);
			file.parts = vec![None; size.div_ceil(LinkedInMock::PART)];
			let instructions = (0..file.parts.len())
				.map(|part| {
					let first = part * LinkedInMock::PART;
					json!({
						"uploadUrl": address(part),
						"firstByte": first,
						// as the sample has it, past the end of the file
						"lastByte": first + LinkedInMock::PART - 1,
					})
				})
				.collect::<Vec<_>>();
			json!({
				"uploadUrlsExpireAt": 1633122400000_i64,
				"video": file.urn,
				"uploadInstructions": instructions,
				"uploadToken": "",
			})
		};
		self.files.push(file);
		LinkedInMock::json(json!({ "value": value }))
	}

	/// An image comes with the token, a part of a video without one.
	fn upload(
		&mut self,
		place: &str,
		part: &str,
		parts: &RequestParts,
		body: &[u8],
	) -> Result<Response, Refusal> {
		let is_signed = parts.headers.first_raw("authorization").is_some();
		let file = place
			.parse::<usize>()
			.ok()
			.and_then(|place| self.files.get_mut(place))
			.ok_or_else(Refusal::missing)?;
		let index = part.parse::<usize>().map_err(|_| Refusal::missing())?;
		if *parts.method() != HttpMethod::Put
			|| is_signed != file.size.is_none()
		{
			return Err(Refusal(403, "ACCESS_DENIED", "Forbidden".into()));
		}
		if let Some(size) = file.size {
			let first = index * LinkedInMock::PART;
			if body.len() != LinkedInMock::PART.min(size - first) {
				return Err(Refusal::invalid("a part of another size"));
			}
		} else {
			file.status = "PROCESSING";
		}
		let etag = format!("/ambry-video/signedId/{place}-{index}");
		file.parts[index] = Some((etag.clone(), body.to_vec()));
		// an image is created, and a part of a video answers `200 OK`
		// (https://learn.microsoft.com/en-us/linkedin/marketing/community-management/shares/videos-api#upload-the-video)
		let status = match file.size {
			Some(_) => StatusCode::OK,
			None => StatusCode::CREATED,
		};
		Response::from_status(status)
			.with_header("etag", &format!("\"{etag}\""))
			.xok()
	}

	fn finish(&mut self, body: Json) -> Result<Response, Refusal> {
		let asked = &body["finalizeUploadRequest"];
		let file = self
			.files
			.iter_mut()
			.find(|file| asked["video"] == file.urn.as_str())
			.ok_or_else(Refusal::missing)?;
		let names = file
			.parts
			.iter()
			.map(|part| part.as_ref().map(|(etag, _)| etag))
			.collect::<Option<Vec<_>>>();
		if names.is_none()
			|| asked["uploadedPartIds"] != json!(names)
			|| asked["uploadToken"] != ""
		{
			return Err(Refusal::invalid("not the parts that came"));
		}
		file.status = "PROCESSING";
		Response::ok().xok()
	}

	/// A file of a person's own is spoken of to nobody, a token with only
	/// `w_member_social` being "unable to perform a GET call for rest/images"
	/// ([Permissions](https://learn.microsoft.com/en-us/linkedin/marketing/community-management/shares/images-api#permissions)),
	/// and a video assumed to be the same.
	fn file(&mut self, urn: &str) -> Result<Response, Refusal> {
		let file = self
			.files
			.iter_mut()
			.find(|file| file.urn == urn)
			.ok_or_else(Refusal::missing)?;
		if file.owner == LinkedInMock::MEMBER {
			return Err(Refusal(
				403,
				"ACCESS_DENIED",
				"Accessing this image resource is forbidden. Please check your \
				 permissions for this resource"
					.into(),
			));
		}
		match (file.status, file.processing) {
			("PROCESSING", 0) => file.status = "AVAILABLE",
			("PROCESSING", _) => file.processing -= 1,
			_ => {}
		}
		LinkedInMock::json(json!({
			"id": file.urn, "owner": file.owner, "status": file.status,
			"processingFailureReason": match file.status {
				"PROCESSING_FAILED" => json!("AUDIO_ONLY"),
				_ => Json::Null,
			},
		}))
	}
}

impl VendorMock for LinkedInMock {
	fn install(&self, app: &mut App) { app.add_plugins(LinkedInPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let sent = request.headers.first_raw("authorization");
			let is_known = match sent {
				Some(sent) => sent.contains(MockTransport::CREDENTIAL),
				// the address of a file is its own permission
				None => request
					.url()
					.path()
					.first()
					.is_some_and(|first| first == "dms-uploads"),
			};
			if !is_known {
				return this
					.refuse(&request, MockRefusal::LapsedToken)
					.unwrap()
					.xok();
			}
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			this.reply(&parts, &body)
				.unwrap_or_else(Refusal::respond)
				.xok()
		})
	}

	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		let (status, code, message) = match refusal {
			MockRefusal::LapsedToken => (
				401,
				"EXPIRED_ACCESS_TOKEN",
				"The token used in the request has expired",
			),
			MockRefusal::RefusedScope => (
				403,
				"ACCESS_DENIED",
				"Not enough permissions to access: partnerApiPostsExternal.CREATE",
			),
			MockRefusal::Forbidden => (
				403,
				"ACCESS_DENIED",
				"Accessing this image resource is forbidden. Please check your \
				 permissions for this resource",
			),
			MockRefusal::NotFound => {
				return Refusal::missing().respond().xsome();
			}
			MockRefusal::Unavailable => {
				(503, "SERVICE_UNAVAILABLE", "Service Unavailable")
			}
			MockRefusal::QuotaSpent => (
				429,
				"TOO_MANY_REQUESTS",
				"Resource level throttle APPLICATION DAY limit for calls to \
				 this resource is reached.",
			),
			// every limit is a day's, and a page is asked for by its number
			MockRefusal::Throttled { .. } | MockRefusal::CursorExpired => {
				return None;
			}
		};
		Refusal(status, code, message.into()).respond().xsome()
	}

	/// Nothing here is watched.
	fn happen(&self, _: MockEvent) {}
}

const PAGE: &str = r#"
<LinkedInAccount bx:ref="garden" name="garden" client_id="86abc"
	client_secret="LINKEDIN_CLIENT" secret="GARDEN_LINKEDIN"/>
<Router>
	<LinkedInPage account=$entity:garden organization="2414183"/>
</Router>
"#;

const PROFILE: &str = r#"
<LinkedInAccount bx:ref="ann" name="ann" client_id="86abc"
	client_secret="LINKEDIN_CLIENT" secret="ANN_LINKEDIN"/>
<Router>
	<LinkedInProfile account=$entity:ann/>
</Router>
"#;

async fn with_scene<Fut>(
	mock: &LinkedInMock,
	scene: &'static str,
	test: impl 'static + FnOnce(SocialClient, MockScene) -> Fut,
) where
	Fut: 'static + Future<Output = Result>,
{
	MockTransport::new(mock.clone())
		.run(scene, |scene| async move {
			test(scene.handle::<SocialClient>().await?, scene).await
		})
		.await
		.unwrap();
}

fn post(text: &str, title: Option<&str>, embed: SocialEmbed) -> SocialPost {
	SocialPost {
		text: text.into(),
		title: title.map(SmolStr::from),
		embed: Some(embed),
	}
}

fn images(blobs: Vec<Blob>) -> SocialEmbed {
	blobs
		.into_iter()
		.map(|blob| SocialImage {
			blob,
			alt_text: "A seedling".into(),
		})
		.collect::<Vec<_>>()
		.xmap(SocialEmbed::Images)
}

fn reason<T>(answer: Result<T>) -> SocialRefusal {
	answer
		.err()
		.unwrap()
		.downcast_ref::<SocialRefused>()
		.unwrap()
		.reason
		.clone()
}

#[beet::test(timeout_ms = 60_000)]
async fn conforms() {
	let mock = LinkedInMock::new();
	let ids = mock.ids().await;
	with_scene(&mock, PAGE, |social, scene| async move {
		SocialClient::run(social, scene.mock.clone(), ids).await
	})
	.await;
}

/// What a reader is shown of a listed post, and where.
#[beet::test]
async fn lists_what_a_reader_sees() {
	with_scene(&LinkedInMock::new(), PAGE, async move |social, _| {
		let page = social.list(None).await?;
		page.items[0]
			.text
			.as_str()
			.xpect_eq("What we sowed in week 11 (all of it).");
		page.items[0].url.clone().unwrap().to_string().xpect_eq(
			"https://www.linkedin.com/feed/update/urn:li:ugcPost:68447855235931251/",
		);
		OK
	})
	.await;
}

/// Every file is whole and ready before a post holds it, a video of over a part
/// in two.
#[beet::test(timeout_ms = 60_000)]
async fn publishes_files_whole() {
	let mock = LinkedInMock::new();
	let state = mock.clone();
	with_scene(&mock, PAGE, async move |social, _| {
		let film = LinkedInMock::film(LinkedInMock::PART + 1000);
		let video = LinkedInMock::blob("open.mp4", film.clone()).await;
		let embed = SocialEmbed::Video(video);
		social
			.post(
				post("Come along", Some("Open day"), embed),
				PublishTime::Now,
				CallToken::mint(),
			)
			.await?;
		let album = images(vec![
			LinkedInMock::blob("one.png", b"one".to_vec()).await,
			LinkedInMock::blob("two.gif", b"two".to_vec()).await,
		]);
		social
			.post(
				post("Two of them", None, album),
				PublishTime::Now,
				CallToken::mint(),
			)
			.await?;
		let feed = state.feed();
		feed.files[0].bytes().xpect_eq(film);
		feed.files[1].bytes().xpect_eq(b"one".to_vec());
		feed.posts[12]["content"].clone().xpect_eq(json!({
			"media": {"id": feed.files[0].urn, "title": "Open day"},
		}));
		feed.posts[13]["content"].clone().xpect_eq(json!({
			"multiImage": {"images": [
				{"id": feed.files[1].urn, "altText": "A seedling"},
				{"id": feed.files[2].urn, "altText": "A seedling"},
			]},
		}));
		OK
	})
	.await;
}

/// A link is called by its address unless the post says otherwise, and a text
/// is what was typed, its hashtags being LinkedIn's.
#[beet::test]
async fn publishes_links_and_hashtags() {
	let mock = LinkedInMock::new();
	let state = mock.clone();
	with_scene(&mock, PAGE, async move |social, _| {
		let link = || {
			Url::parse("https://example.com/open-day/").map(SocialEmbed::Link)
		};
		for (text, title) in [
			("Sow (now) #open_day", None),
			("And again", Some("Open day")),
		] {
			social
				.post(
					post(text, title, link()?),
					PublishTime::Now,
					CallToken::mint(),
				)
				.await?;
		}
		social.list(None).await?.items[1]
			.text
			.as_str()
			.xpect_eq("Sow (now) #open_day");
		let feed = state.feed();
		feed.posts[12]["commentary"]
			.clone()
			.xpect_eq(json!(r"Sow \(now\) {hashtag|\#|open\_day}"));
		feed.posts[12]["content"]["article"]["title"]
			.clone()
			.xpect_eq(json!("example.com/open-day"));
		feed.posts[13]["content"]["article"]["title"]
			.clone()
			.xpect_eq(json!("Open day"));
		OK
	})
	.await;
}

/// A person's own posts are written and removed, and never read.
#[beet::test(timeout_ms = 30_000)]
async fn a_profile_is_written_alone() {
	let mock = LinkedInMock::new();
	let state = mock.clone();
	with_scene(&mock, PROFILE, async move |social, scene| {
		// 1. an image whose readiness LinkedIn will not speak of, which the
		// mock holds to be ready once it came
		let image = LinkedInMock::blob("one.png", b"one".to_vec()).await;
		let new = post("Mine", None, images(vec![image]));
		let prepared = social.prepare(new, PublishTime::Now).await?;
		state.feed().files[0].status = "AVAILABLE";
		let token = CallToken::mint();
		let receipt = social.publish(prepared, token).await?;
		state.feed().posts[12]["author"]
			.clone()
			.xpect_eq(json!(LinkedInMock::MEMBER));
		// 2. nothing is asked that would be refused
		let asked = scene.mock.calls().len();
		matches!(
			social.status(receipt.id.clone()).await?,
			SocialPostState::Unknown(_)
		)
		.xpect_true();
		social
			.list(None)
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("no new app read the posts of a person");
		scene.mock.calls().len().xpect_eq(asked);
		// 3. and it is gone
		social.remove(receipt.id).await?;
		state.feed().posts.len().xpect_eq(12);
		OK
	})
	.await;
}

/// Why each post was refused, those known to be before anybody is asked.
#[beet::test]
async fn says_why_a_post_is_refused() {
	let mock = LinkedInMock::new();
	let state = mock.clone();
	with_scene(&mock, PAGE, async move |social, scene| {
		// 1. before
		let blob = |name| LinkedInMock::blob(name, Vec::new());
		let asked = scene.mock.calls().len();
		let long = "a".repeat(400);
		let link = SocialEmbed::Link(Url::parse("https://example.com")?);
		let mut titled = post("Plain", Some("Titled"), link.clone());
		titled.embed = None;
		for (post, expected) in [
			(titled, SocialRefusal::NotAllowed),
			(post("Long", Some(&long), link), SocialRefusal::NotAllowed),
			(
				post("Shed", None, images(vec![blob("shed.webp").await])),
				SocialRefusal::Media,
			),
			(
				post("Many", None, images(vec![blob("a.png").await; 21])),
				SocialRefusal::Media,
			),
			(
				post("Film", None, SocialEmbed::Video(blob("a.webm").await)),
				SocialRefusal::Media,
			),
		] {
			reason(social.check(&post, PublishTime::Now)).xpect_eq(expected);
		}
		let short = LinkedInMock::blob("a.mp4", vec![0; 74_999]).await;
		let short = post("Short", None, SocialEmbed::Video(short));
		reason(social.prepare(short, PublishTime::Now).await)
			.xpect_eq(SocialRefusal::Media);
		scene.mock.calls().len().xpect_eq(asked);

		// 2. by LinkedIn
		let plain = || SocialPost {
			text: "Twice".into(),
			title: None,
			embed: None,
		};
		let say = || social.post(plain(), PublishTime::Now, CallToken::mint());
		say().await?;
		reason(say().await).xpect_eq(SocialRefusal::Duplicate);
		scene
			.mock
			.fail_next(MockFault::Refuse(MockRefusal::QuotaSpent));
		reason(say().await).xpect_eq(SocialRefusal::Quota);
		state.feed().posts.len().xpect_eq(13);

		OK
	})
	.await;
}

/// A post says what became of it, as its author alone is told, one still
/// `PROCESSING` included.
#[beet::test]
async fn tells_a_post_that_failed() {
	let mock = LinkedInMock::new();
	let state = mock.clone();
	with_scene(&mock, PAGE, async move |social, _| {
		let id = {
			let mut feed = state.feed();
			feed.posts[11]["lifecycleState"] = "PUBLISH_FAILED".into();
			feed.posts[11]["lifecycleStateInfo"] =
				json!({"contentStatus": "FAILED"});
			SocialPostId::parse(feed.posts[11]["id"].as_str().unwrap())?
		};
		match social.status(id.clone()).await? {
			SocialPostState::Rejected(reason) => {
				reason.as_str().xpect_contains("could not process");
			}
			other => bevybail!("{other:?}"),
		}
		state.feed().posts[11]["lifecycleState"] = "PROCESSING".into();
		social
			.status(id)
			.await?
			.xpect_eq(SocialPostState::Processing);
		OK
	})
	.await;
}

/// A version LinkedIn no longer serves names its cure, and an account may ask
/// for another.
#[beet::test]
async fn a_lapsed_version_says_so() {
	const LAPSED: &str = r#"
<LinkedInAccount bx:ref="garden" name="garden" client_id="86abc"
	client_secret="LINKEDIN_CLIENT" secret="GARDEN_LINKEDIN"
	api_version="202401"/>
<Router>
	<LinkedInPage account=$entity:garden organization="2414183"/>
</Router>
"#;
	with_scene(&LinkedInMock::new(), LAPSED, async move |social, _| {
		social
			.list(None)
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("202401")
			.xpect_contains("`api_version`");
		OK
	})
	.await;
}
