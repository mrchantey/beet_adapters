//! [`MastodonMock`], a server answering as the
//! [reference](https://docs.joinmastodon.org/methods/statuses/) has each call,
//! its refusals in the words of its
//! [Error](https://docs.joinmastodon.org/entities/Error/). What no page says is
//! marked `assumed`, and is the worst it could be.
use crate::prelude::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;

const SERVER: &str = "https://social.example.org";
const USER_ID: &str = "14715";
/// A day of invented history, in seconds.
const DAY: i64 = 24 * 60 * 60;
const HISTORY: i64 = 1_780_000_000;
/// The pictures and films of `supported_mime_types`
/// ([Instance](https://docs.joinmastodon.org/entities/Instance/)).
const UPLOADABLE: [&str; 11] = [
	"image/jpeg",
	"image/png",
	"image/gif",
	"image/heic",
	"image/heif",
	"image/webp",
	"image/avif",
	"video/webm",
	"video/mp4",
	"video/quicktime",
	"video/ogg",
];

/// A server where a community garden has an account. A clone is the same.
#[derive(Clone)]
struct MastodonMock(Arc<Mutex<Server>>);

struct Server {
	/// The oldest first, somebody else's among them.
	statuses: Vec<StoredStatus>,
	/// Those that wait, by id.
	scheduled: Vec<Json>,
	media: Vec<StoredMedia>,
	/// What each `Idempotency-Key` was answered.
	keys: HashMap<String, Json>,
	/// How often a new file is looked at before it is processed.
	processing: usize,
	/// Whether a file, once processed, turns out to be broken.
	breaks_media: bool,
	longest_text: usize,
	/// Whether a listing links to its next page, which the page of this one
	/// does not show.
	links_pages: bool,
	/// Whether it is of before 4.4, and drops no file.
	is_old: bool,
	/// The scopes asked for by the calls so far.
	scopes: BTreeSet<&'static str>,
	made: usize,
}

#[derive(Clone)]
struct StoredStatus {
	json: Json,
	is_boost: bool,
	/// Whose post it answers.
	answers: Option<&'static str>,
	is_own: bool,
}

struct StoredMedia {
	id: String,
	description: Option<String>,
	filename: String,
	media: MediaBytes,
	processing: usize,
	is_held: bool,
}

/// A status, and its words.
#[derive(Debug, Clone, PartialEq)]
struct Refusal(u16, String);

impl Refusal {
	fn new(status: u16, error: impl Into<String>) -> Self {
		Self(status, error.into())
	}
	fn missing() -> Self { Self::new(404, "Record not found") }
	fn invalid(what: &str) -> Self {
		Self::new(422, format!("Validation failed: {what}"))
	}

	fn respond(self) -> Response {
		Response::with_json(&json!({"error": self.1}))
			.unwrap()
			.with_status(StatusCode::new(self.0))
	}
}

impl StoredStatus {
	fn new(id: usize, time: Timestamp, text: &str, visibility: &str) -> Self {
		// ids "are cast from integers" and not to be counted on as such
		let id = (103_254_962_155_000_000 + id).to_string();
		Self {
			json: json!({
				"id": id,
				"created_at": time.format_iso8601(),
				"in_reply_to_id": null,
				"in_reply_to_account_id": null,
				"sensitive": false,
				"spoiler_text": "",
				"visibility": visibility,
				"language": "en",
				"uri": format!("{SERVER}/users/garden/statuses/{id}"),
				"url": format!("{SERVER}/@garden/{id}"),
				"content": Self::html(text),
				"reblog": null,
				"media_attachments": [],
				"card": null,
			}),
			is_boost: false,
			answers: None,
			is_own: true,
		}
	}

	fn id(&self) -> &str { self.json["id"].as_str().unwrap() }

	fn is_public(&self) -> bool {
		self.is_own
			&& matches!(
				self.json["visibility"].as_str(),
				Some("public" | "unlisted")
			)
	}

	/// A text as the server shows it, a link in three spans.
	fn html(text: &str) -> String {
		let escape = |text: &str| {
			text.replace('&', "&amp;")
				.replace('<', "&lt;")
				.replace('>', "&gt;")
		};
		let word = |word: &str| match word.strip_prefix("https://") {
			None => escape(word),
			Some(address) => {
				let (shown, rest) = address.split_at(address.len().min(30));
				format!(
					"<a href=\"{}\" target=\"_blank\" rel=\"nofollow noopener \
					 noreferrer\"><span class=\"invisible\">https://</span>\
					 <span class=\"ellipsis\">{}</span>\
					 <span class=\"invisible\">{}</span></a>",
					escape(word),
					escape(shown),
					escape(rest)
				)
			}
		};
		text.split("\n\n")
			.map(|paragraph| {
				let lines = paragraph
					.split('\n')
					.map(|line| {
						line.split(' ').map(word).collect::<Vec<_>>().join(" ")
					})
					.collect::<Vec<_>>();
				format!("<p>{}</p>", lines.join("<br />"))
			})
			.collect()
	}
}

impl MastodonMock {
	/// An account with 100 public posts, over three pages with what is not to
	/// be listed among them.
	fn new() -> Self {
		let mut statuses = Vec::new();
		for index in 0..130_usize {
			let time = Timestamp::from_secs(HISTORY + index as i64 * DAY);
			let text = format!("What we sowed in week {index}.");
			let visibility = match index % 13 {
				3 => "unlisted",
				5 => "private",
				7 => "direct",
				_ => "public",
			};
			let mut status = StoredStatus::new(index, time, &text, visibility);
			match index % 13 {
				9 => {
					status.is_boost = true;
					status.json["content"] = json!("");
					status.json["reblog"] = json!({"id": "1"});
				}
				11 => {
					status.answers = Some("103641");
					status.json["in_reply_to_id"] = json!("108880209317577809");
				}
				// one of a thread of its own
				12 => status.answers = Some(USER_ID),
				_ => {}
			}
			status.is_own = index != 70;
			statuses.push(status);
		}
		Self(Arc::new(Mutex::new(Server {
			statuses,
			scheduled: Vec::new(),
			media: Vec::new(),
			keys: default(),
			processing: 0,
			breaks_media: false,
			longest_text: 500,
			links_pages: true,
			is_old: false,
			scopes: default(),
			made: 0,
		})))
	}

	fn server(&self) -> MutexGuard<'_, Server> { self.0.lock().unwrap() }

	/// The public posts of the account, the newest first.
	fn posts(&self) -> Vec<SocialPostId> {
		self.server()
			.statuses
			.iter()
			.rev()
			.filter(|status| status.is_public())
			.filter(|status| !status.is_boost)
			.filter(|status| {
				status.answers.is_none() || status.answers == Some(USER_ID)
			})
			.map(|status| SocialPostId::parse(status.id()).unwrap())
			.collect()
	}

	async fn ids(&self) -> SocialMockIds {
		SocialMockIds {
			posts: self.posts(),
			image: Some(blob("seedling.png").await),
			video: Some(blob("open-day.mp4").await),
			tells_lost: true,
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

impl Server {
	fn reply(&mut self, parts: &RequestParts, body: &Bytes) -> Answer {
		let path = parts.url().path().clone();
		let path = path.iter().map(SmolStr::as_str).collect::<Vec<_>>();
		let authorization = parts.headers.first_raw("authorization");
		if !authorization.is_some_and(|sent| {
			sent.starts_with(&format!("Bearer {}", MockTransport::CREDENTIAL))
		}) {
			return Err(Refusal::new(401, "The access token is invalid"));
		}
		let method = *parts.method();
		match (method, path.as_slice()) {
			(
				HttpMethod::Get,
				["api", "v1", "accounts", "verify_credentials"],
			) => {
				self.scopes.insert("profile");
				Self::json(&json!({
					"id": USER_ID, "username": "garden", "acct": "garden",
					"display_name": "The garden", "locked": false,
					"url": format!("{SERVER}/@garden"),
					// which every post here goes against
					"source": {"privacy": "private", "sensitive": false},
				}))
			}
			(
				HttpMethod::Get,
				["api", "v1", "accounts", USER_ID, "statuses"],
			) => {
				self.scopes.insert("read:statuses");
				self.page(parts)
			}
			(HttpMethod::Post, ["api", "v2", "media"]) => {
				self.scopes.insert("write:media");
				self.upload(parts, body)
			}
			(method, ["api", "v1", "media", id]) => {
				self.scopes.insert("write:media");
				self.file(method, id)
			}
			(HttpMethod::Post, ["api", "v1", "statuses"]) => {
				self.scopes.insert("write:statuses");
				self.post(parts, body)
			}
			(HttpMethod::Get, ["api", "v1", "statuses", id]) => {
				self.scopes.insert("read:statuses");
				let status = self
					.statuses
					.iter()
					.find(|status| status.id() == *id)
					.ok_or_else(Refusal::missing)?;
				Self::json(&status.json)
			}
			(HttpMethod::Delete, ["api", "v1", "statuses", id]) => {
				self.scopes.insert("write:statuses");
				parts.get_param("delete_media").xpect_eq(Some("true"));
				let index = self
					.statuses
					.iter()
					.position(|status| status.id() == *id && status.is_own)
					.ok_or_else(Refusal::missing)?;
				Self::json(&self.statuses.remove(index).json)
			}
			(method, ["api", "v1", "scheduled_statuses", id]) => {
				let index = self
					.scheduled
					.iter()
					.position(|status| status["id"] == **id);
				match method {
					HttpMethod::Get => {
						self.scopes.insert("read:statuses");
						let index = index.ok_or_else(Refusal::missing)?;
						Self::json(&self.scheduled[index])
					}
					HttpMethod::Delete => {
						self.scopes.insert("write:statuses");
						let index = index.ok_or_else(Refusal::missing)?;
						self.scheduled.remove(index);
						Self::json(&json!({}))
					}
					_ => panic!("nothing here asks {method:?} of one waiting"),
				}
			}
			_ => panic!("no call of the reference is {method:?} {path:?}"),
		}
	}

	/// A link is 23 characters, and of a mention "the domain is not counted"
	/// ([Posting](https://docs.joinmastodon.org/user/posting/#mentions)),
	/// a full stop after it being no part of the domain.
	fn counted(word: &str) -> usize {
		if word.starts_with("https://") {
			return 23;
		}
		match word.strip_prefix('@').and_then(|rest| rest.split_once('@')) {
			Some((name, domain)) => {
				let stops = domain.len() - domain.trim_end_matches('.').len();
				1 + name.chars().count() + stops
			}
			None => word.chars().count(),
		}
	}

	fn json(json: &Json) -> Answer {
		Response::with_json(json)
			.map_err(|err| Refusal::new(500, err.to_string()))
	}

	fn page(&self, parts: &RequestParts) -> Answer {
		let is_set = |name: &str| parts.get_param(name) == Some("true");
		let limit = parts
			.get_param("limit")
			.map_or(20, |limit| limit.parse::<usize>().unwrap());
		assert!(limit <= 40, "a page is of 40 at most");
		let before = parts
			.get_param("max_id")
			.map(|id| id.parse::<u64>().unwrap());
		let mut rest = self
			.statuses
			.iter()
			.rev()
			.filter(|status| status.is_own)
			.filter(|status| {
				let id = status.id().parse::<u64>().unwrap();
				before.is_none_or(|before| id < before)
			})
			.filter(|status| !(is_set("exclude_reblogs") && status.is_boost))
			.filter(|status| {
				let is_reply =
					status.answers.is_some_and(|account| account != USER_ID);
				!(is_set("exclude_replies") && is_reply)
			})
			.map(|status| status.json.clone())
			.collect::<Vec<_>>();
		let has_more = rest.len() > limit;
		rest.truncate(limit);
		let mut response = Self::json(&json!(rest))?;
		if self.links_pages
			&& let (Some(first), Some(last)) = (rest.first(), rest.last())
		{
			let id = |status: &Json| status["id"].as_str().unwrap().to_string();
			let url = format!(
				"{SERVER}/api/v1/accounts/{USER_ID}/statuses?limit={limit}"
			);
			// the one before stands first, which is the worst it could be
			let mut links =
				format!("<{url}&min_id={}>; rel=\"prev\"", id(first));
			if has_more {
				links = format!(
					"{links}, <{url}&max_id={}>; rel=\"next\"",
					id(last)
				);
			}
			response = response.with_header("link", &links);
		}
		response.xok()
	}

	fn upload(&mut self, parts: &RequestParts, body: &Bytes) -> Answer {
		let content = parts.headers.first_raw("content-type").unwrap();
		let mut file = None;
		let mut description = None;
		for part in Multipart::parse(content, body).unwrap().into_parts() {
			match part.name() {
				Some("file") => file = part.xsome(),
				Some("description") => {
					description =
						part.media().as_utf8().unwrap().to_string().xsome()
				}
				name => panic!("a file has no {name:?}"),
			}
		}
		let file =
			file.ok_or_else(|| Refusal::invalid("File can't be blank"))?;
		let media = file.media().clone();
		if !UPLOADABLE.contains(&media.media_type().as_str()) {
			return Err(Refusal::invalid(
				"File content type is invalid, File is invalid",
			));
		}
		self.made += 1;
		let id = format!("2234{}", self.made);
		self.media.push(StoredMedia {
			id: id.clone(),
			description,
			filename: file.filename().unwrap().to_string(),
			media,
			processing: self.processing,
			is_held: false,
		});
		let status = match self.processing {
			0 => 200,
			_ => 202,
		};
		Self::json(&self.attachment(self.media.len() - 1))?
			.with_status(StatusCode::new(status))
			.xok()
	}

	fn attachment(&self, index: usize) -> Json {
		let media = &self.media[index];
		json!({
			"id": media.id,
			"type": match media.media.media_type().as_str() {
				"image/gif" => "gifv",
				name if name.starts_with("video/") => "video",
				_ => "image",
			},
			"url": (media.processing == 0)
				.then(|| format!("https://files.example.org/{}", media.id)),
			"description": media.description,
		})
	}

	fn file(&mut self, method: HttpMethod, id: &str) -> Answer {
		let index = self
			.media
			.iter()
			.position(|media| media.id == id && !media.is_held)
			.ok_or_else(Refusal::missing)?;
		match method {
			// assumed, the reference not saying what an older server answers
			HttpMethod::Delete if self.is_old => Err(Refusal::missing()),
			HttpMethod::Delete => {
				self.media.remove(index);
				Self::json(&json!({}))
			}
			HttpMethod::Get => {
				let media = &mut self.media[index];
				let was_processing = media.processing > 0;
				media.processing = media.processing.saturating_sub(1);
				if self.breaks_media && !was_processing {
					return Err(Refusal::invalid(
						"File content type is invalid, File is invalid",
					));
				}
				let status = match was_processing {
					true => 206,
					false => 200,
				};
				Self::json(&self.attachment(index))?
					.with_status(StatusCode::new(status))
					.xok()
			}
			_ => panic!("nothing here asks {method:?} of a file"),
		}
	}

	fn post(&mut self, parts: &RequestParts, body: &[u8]) -> Answer {
		// 1. one sent before
		let key = parts
			.headers
			.first_raw("idempotency-key")
			.unwrap()
			.to_string();
		// assumed of one that is scheduled too
		if let Some(answer) = self.keys.get(&key) {
			return Self::json(answer);
		}
		// 2. what it says
		let new = serde_json::from_slice::<Json>(body).unwrap();
		for name in new.as_object().unwrap().keys() {
			["status", "media_ids", "visibility", "scheduled_at"]
				.contains(&name.as_str())
				.xpect_true();
		}
		let text = new["status"].as_str().unwrap_or_default();
		let media_ids = new["media_ids"].as_array().cloned();
		let media_ids = media_ids.unwrap_or_default();
		if text.is_empty() && media_ids.is_empty() {
			return Err(Refusal::invalid("Text can't be blank"));
		}
		let count = text.split([' ', '\n']).map(Self::counted).sum::<usize>()
			+ text.matches([' ', '\n']).count();
		// assumed, the words of this and of the two below
		if count > self.longest_text {
			return Err(Refusal::invalid(&format!(
				"Text character limit of {} exceeded",
				self.longest_text
			)));
		}
		// 3. the files it holds
		let mut held = Vec::new();
		for id in &media_ids {
			let index = self
				.media
				.iter()
				.position(|media| media.id == *id)
				.ok_or_else(Refusal::missing)?;
			if self.media[index].processing > 0 || self.media[index].is_held {
				return Err(Refusal::invalid(
					"Cannot attach files that have not finished processing. \
					 Try again in a moment!",
				));
			}
			held.push(index);
		}
		let is_video = |index: &usize| {
			let media = self.media[*index].media.media_type();
			media.as_str().starts_with("video/")
		};
		if held.len() > 4 || (held.len() > 1 && held.iter().any(is_video)) {
			return Err(Refusal::invalid("Cannot attach more than 4 files"));
		}
		let attachments = held
			.iter()
			.map(|index| self.attachment(*index))
			.collect::<Vec<_>>();
		// 4. when it is out
		self.made += 1;
		let answer = match new["scheduled_at"].as_str() {
			Some(scheduled_at) => {
				let time = Timestamp::parse_rfc3339(scheduled_at).unwrap();
				if time < Timestamp::now() + Duration::from_secs(5 * 60) {
					return Err(Refusal::invalid(
						"Scheduled at The scheduled date must be in the future",
					));
				}
				let status = json!({
					"id": self.made.to_string(),
					"scheduled_at": scheduled_at,
					"params": {"text": text, "visibility": new["visibility"]},
					"media_attachments": attachments,
				});
				self.scheduled.push(status.clone());
				status
			}
			None => {
				let mut status = StoredStatus::new(
					1_000 + self.made,
					Timestamp::now(),
					text,
					// the account's own preference is another
					new["visibility"].as_str().unwrap_or("private"),
				);
				status.json["media_attachments"] = json!(attachments);
				self.statuses.push(status.clone());
				status.json
			}
		};
		for index in held {
			self.media[index].is_held = true;
		}
		self.keys.insert(key, answer.clone());
		Self::json(&answer)
	}
}

impl VendorMock for MastodonMock {
	fn install(&self, app: &mut App) { app.add_plugins(MastodonPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			let answer = this.server().reply(&parts, &body);
			answer.unwrap_or_else(Refusal::respond).xok()
		})
	}

	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		match refusal {
			MockRefusal::LapsedToken => {
				Refusal::new(401, "The access token is invalid")
			}
			MockRefusal::RefusedScope => Refusal::new(
				403,
				"This action is outside the authorized scopes",
			),
			MockRefusal::Forbidden => {
				Refusal::new(403, "This action is not allowed")
			}
			MockRefusal::NotFound => Refusal::missing(),
			MockRefusal::Unavailable => {
				Refusal::new(503, "Remote data could not be fetched")
			}
			MockRefusal::Throttled { wait } => {
				let reset = Timestamp::now() + wait;
				return Refusal::new(429, "Too many requests")
					.respond()
					.with_header("x-ratelimit-limit", "300")
					.with_header("x-ratelimit-remaining", "0")
					// assumed, "Timestamp" being all that is said of it
					.with_header("x-ratelimit-reset", &reset.format_iso8601())
					.xsome();
			}
			// no limit here is but a rate, and a page is an id's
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

const SCENE: &str = r#"
<MastodonAccount bx:ref="garden" name="garden" server="https://social.example.org" client_id="garden-app" client_secret="MASTODON_CLIENT" secret="session"/>
<Router>
	<Mastodon account=$entity:garden/>
</Router>
"#;

const SCOPES: &str = "profile read:statuses write:media write:statuses";

async fn with_scene<Fut>(
	mock: &MastodonMock,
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

async fn image(name: &str, alt_text: &str) -> SocialImage {
	SocialImage {
		blob: blob(name).await,
		alt_text: alt_text.into(),
	}
}

fn in_a_week() -> Timestamp {
	Timestamp::from_secs(Timestamp::now().secs() + 7 * DAY)
}

fn reason(err: BevyError) -> SocialRefusal {
	err.downcast_ref::<SocialRefused>().unwrap().reason.clone()
}

fn kind(err: &BevyError) -> ApiFailureKind {
	err.downcast_ref::<ApiError>().unwrap().failure.kind
}

#[beet::test(timeout_ms = 60_000)]
async fn conforms() {
	let mock = MastodonMock::new();
	let ids = mock.ids().await;
	ids.posts.len().xpect_greater_than(80);
	with_scene(&mock, |social, scene| async move {
		SocialClient::run(social, scene.mock.clone(), ids).await
	})
	.await;
}

/// Whose it is, by the address of a profile.
#[beet::test]
async fn says_whose_it_is() {
	with_scene(&MastodonMock::new(), async |_, scene| {
		let account = scene
			.world()
			.with_state::<Query<&VendorAccount>, _>(|query| {
				query.iter().next().cloned()
			})
			.await
			.unwrap();
		let identity = account.check().await?;
		identity
			.id
			.xpect_eq(Some(format!("{SERVER}/@garden").into()));
		identity.name.xpect_eq(Some("garden".into()));
		OK
	})
	.await;
}

/// A server that links to no page is read until a page has no post.
#[beet::test]
async fn reads_every_page_without_links() {
	let mock = MastodonMock::new();
	mock.server().links_pages = false;
	let expected = mock.posts();
	with_scene(&mock, async move |social, _| {
		let mut listed = Vec::new();
		let mut page = None;
		loop {
			let read = social.list(page).await?;
			listed.extend(read.items.into_iter().map(|entry| entry.id));
			page = read.next;
			if page.is_none() {
				break;
			}
		}
		listed.xpect_eq(expected);
		OK
	})
	.await;
}

/// Every image arrives with what it shows, whole and in its order, and the post
/// is public whatever the account prefers.
#[beet::test]
async fn publishes_images() {
	let mock = MastodonMock::new();
	let state = mock.clone();
	with_scene(&mock, async move |social, _| {
		let images = vec![
			image("seedling.png", "Two leaves").await,
			image("beds/peas.jpg", "Peas \"in\" flower").await,
		];
		let new = post("Up at last", Some(SocialEmbed::Images(images)));
		let receipt = social
			.post(new, PublishTime::Now, CallToken::mint())
			.await?;
		let server = state.server();
		let made = server.statuses.last().unwrap();
		made.id().xpect_eq(receipt.id.as_str());
		made.json["visibility"].xpect_eq(json!("public"));
		made.json["content"].xpect_eq(json!("<p>Up at last</p>"));
		let [first, second] = server.media.as_slice() else {
			panic!("two files");
		};
		made.json["media_attachments"][0]["id"]
			.xpect_eq(json!(first.id.as_str()));
		made.json["media_attachments"][1]["id"]
			.xpect_eq(json!(second.id.as_str()));
		first.description.as_deref().xpect_eq(Some("Two leaves"));
		first.filename.as_str().xpect_eq("seedling.png");
		first.media.media_type().xpect_eq(MediaType::Png);
		first
			.media
			.bytes()
			.as_ref()
			.xpect_eq(b"seedling.png".as_slice());
		second
			.description
			.as_deref()
			.xpect_eq(Some("Peas \"in\" flower"));
		second.filename.as_str().xpect_eq("peas.jpg");
		OK
	})
	.await;
}

/// A link is the last of the text, and counted as 23 characters however long.
#[beet::test]
async fn publishes_a_link() {
	let mock = MastodonMock::new();
	let state = mock.clone();
	with_scene(&mock, async move |social, _| {
		let url = format!("https://garden.example.com/{}", "a".repeat(400));
		let link = |text: &str| {
			post(text, Some(SocialEmbed::Link(Url::parse(&url).unwrap())))
		};
		// 475 characters, two line breaks and a link
		let longest = "b".repeat(475);
		let publish = async |post: SocialPost| -> Result<Json> {
			social
				.post(post, PublishTime::Now, CallToken::mint())
				.await?;
			let server = state.server();
			server.statuses.last().unwrap().json["content"]
				.clone()
				.xok()
		};
		publish(link(&longest))
			.await?
			.xpect_eq(json!(StoredStatus::html(&format!(
				"{longest}\n\n{url}"
			))));
		publish(link(""))
			.await?
			.xpect_eq(json!(StoredStatus::html(&url)));
		let over = social
			.check(&link(&"b".repeat(476)), PublishTime::Now)
			.unwrap_err();
		let SocialRefusal::TextTooLong { found, .. } = reason(over) else {
			panic!("too long");
		};
		found.chars.xpect_eq(501);
		OK
	})
	.await;
}

/// Each file is sent under the type the server lists for its name.
#[beet::test]
async fn sends_each_file_with_its_type() {
	let mock = MastodonMock::new();
	let state = mock.clone();
	with_scene(&mock, async move |social, _| {
		let images =
			vec![image("a.heic", "One").await, image("b.HEIF", "Two").await];
		let new = post("", Some(SocialEmbed::Images(images)));
		social
			.post(new, PublishTime::Now, CallToken::mint())
			.await?;
		for name in ["c.mov", "d.m4v"] {
			let video = SocialEmbed::Video(blob(name).await);
			social
				.post(
					post("", Some(video)),
					PublishTime::Now,
					CallToken::mint(),
				)
				.await?;
		}
		state
			.server()
			.media
			.iter()
			.map(|file| file.media.media_type().as_str().to_string())
			.collect::<Vec<_>>()
			.xpect_eq(vec![
				"image/heic".to_string(),
				"image/heif".to_string(),
				"video/quicktime".to_string(),
				"video/mp4".to_string(),
			]);
		OK
	})
	.await;
}

/// A mention is counted without its domain, and the full stop after it is.
#[beet::test]
async fn counts_the_stop_after_a_mention() {
	with_scene(&MastodonMock::new(), async |social, _| {
		let mention = |length: usize| {
			let filler = "a".repeat(length);
			post(&format!("{filler} @ann@social.example.org."), None)
		};
		// 494 characters, a space, `@ann` and the stop
		social
			.post(mention(494), PublishTime::Now, CallToken::mint())
			.await?;
		let over = social.check(&mention(495), PublishTime::Now).unwrap_err();
		let SocialRefusal::TextTooLong { found, .. } = reason(over) else {
			panic!("too long");
		};
		found.chars.xpect_eq(501);
		OK
	})
	.await;
}

/// The paragraph a server puts before a quote is not the author's words
/// ([Quote posts](https://docs.joinmastodon.org/client/quotes/)).
#[beet::test]
async fn lists_a_quote_without_its_fallback() {
	let mock = MastodonMock::new();
	{
		let mut server = mock.server();
		let newest = server.statuses.last_mut().unwrap();
		newest.json["quote"] = json!({"state": "accepted"});
		newest.json["content"] = json!(
			"<p class=\"quote-inline\">RE: <a href=\"https://social.example.org/@ann/1\">\
			https://social.example.org/@ann/1</a></p><p>Well grown</p>"
		);
	}
	with_scene(&mock, async |social, _| {
		social.list(None).await?.items[0]
			.text
			.as_str()
			.xpect_eq("Well grown");
		OK
	})
	.await;
}

/// A file is waited for until it is processed, and one that breaks is refused
/// before anything is public.
#[beet::test(timeout_ms = 30_000)]
async fn waits_for_a_file() {
	let mock = MastodonMock::new();
	mock.server().processing = 2;
	let state = mock.clone();
	with_scene(&mock, async move |social, _| {
		let count = state.server().statuses.len();
		let film = || async {
			let video = SocialEmbed::Video(blob("open-day.mp4").await);
			post("Come along", Some(video))
		};
		social
			.post(film().await, PublishTime::Now, CallToken::mint())
			.await?;
		state.server().media[0].processing.xpect_eq(0);
		state.server().media[0].description.is_none().xpect_true();
		state.server().statuses.len().xpect_eq(count + 1);

		state.server().breaks_media = true;
		let err = social
			.prepare(film().await, PublishTime::Now)
			.await
			.unwrap_err();
		err.to_string()
			.xpect_contains("File content type is invalid");
		reason(err).xpect_eq(SocialRefusal::Media);
		state.server().statuses.len().xpect_eq(count + 1);
		OK
	})
	.await;
}

/// What is prepared and dropped leaves nothing, where the server can drop it.
#[beet::test]
async fn discards_its_files() {
	for is_old in [false, true] {
		let mock = MastodonMock::new();
		mock.server().is_old = is_old;
		let state = mock.clone();
		with_scene(&mock, async move |social, _| {
			let images =
				vec![image("a.png", "One").await, image("b.png", "Two").await];
			let new = post("", Some(SocialEmbed::Images(images)));
			let prepared = social.prepare(new, PublishTime::Now).await?;
			state.server().media.len().xpect_eq(2);
			social.discard(prepared).await?;
			state.server().media.is_empty().xpect_eq(!is_old);
			OK
		})
		.await;
	}
}

/// One that waits is read and removed by an id of its own, and once it is out
/// nothing says which post it became.
#[beet::test]
async fn schedules_a_post() {
	let mock = MastodonMock::new();
	let state = mock.clone();
	with_scene(&mock, async move |social, scene| {
		let at = in_a_week();
		let schedule = || {
			social.post(
				post("Open day tomorrow", None),
				PublishTime::At(at),
				CallToken::mint(),
			)
		};
		let first = schedule().await?;
		let second = schedule().await?;
		first.state.xpect_eq(SocialPostState::Scheduled(at));
		first.id.as_str().starts_with("scheduled:").xpect_true();
		state.server().scheduled[0]["params"]["visibility"]
			.xpect_eq(json!("public"));
		// removed though its answer is lost, once
		scene.mock.fail_next(MockFault::LoseReply);
		social.remove(first.id.clone()).await?;
		state.server().scheduled.len().xpect_eq(1);
		social
			.remove(first.id.clone())
			.await
			.unwrap_err()
			.xmap(|err| kind(&err))
			.xpect_eq(ApiFailureKind::NotFound);
		// it went out
		state.server().scheduled.clear();
		let SocialPostState::Unknown(why) =
			social.status(second.id.clone()).await?
		else {
			panic!("nobody knows");
		};
		why.as_str().xpect_contains("scheduled no longer");
		OK
	})
	.await;
}

/// Whatever became of the answer, a post is removed, and only one of the
/// account's own.
#[beet::test(timeout_ms = 30_000)]
async fn removes_a_post() {
	let mock = MastodonMock::new();
	let state = mock.clone();
	let posts = mock.posts();
	let other = mock.server().statuses[70].id().to_string();
	with_scene(&mock, async move |social, scene| {
		let is_there = |id: &SocialPostId| {
			state
				.server()
				.statuses
				.iter()
				.any(|status| status.id() == id.as_str())
		};
		scene.mock.fail_next(MockFault::LoseReply);
		social.remove(posts[0].clone()).await?;
		is_there(&posts[0]).xpect_false();
		// not removed, and asked again
		scene
			.mock
			.fail_next(MockFault::Refuse(MockRefusal::Unavailable));
		social.remove(posts[1].clone()).await?;
		is_there(&posts[1]).xpect_false();

		let other = SocialPostId::parse(&other)?;
		let err = social.remove(other.clone()).await.unwrap_err();
		kind(&err).xpect_eq(ApiFailureKind::NotFound);
		is_there(&other).xpect_true();
		OK
	})
	.await;
}

/// What is refused is said, by whom it is known first.
#[beet::test]
async fn says_why_a_post_is_refused() {
	let mock = MastodonMock::new();
	let state = mock.clone();
	with_scene(&mock, async move |social, scene| {
		let check = |post: &SocialPost, time: PublishTime| {
			social.check(post, time).unwrap_err().xmap(reason)
		};
		let now = PublishTime::Now;
		let images = async |names: &[&str]| {
			let mut images = Vec::new();
			for name in names {
				images.push(image(name, "A bed").await);
			}
			post("Look", Some(SocialEmbed::Images(images)))
		};
		// 1. what is known beforehand
		let titled = SocialPost {
			title: Some("Open day".into()),
			..post("Come along", None)
		};
		check(&titled, now).xpect_eq(SocialRefusal::NotAllowed);
		for names in [
			["a.png", "b.png", "c.png", "d.png", "e.png"].as_slice(),
			&["a.gif", "b.gif"],
			&["a.svg"],
			&["a.pdf"],
			// pictures Mastodon does not list
			&["a.bmp"],
			&["a.tiff"],
			&["a.mov"],
		] {
			check(&images(names).await, now).xpect_eq(SocialRefusal::Media);
		}
		for names in [
			["a.png", "b.jpg", "c.webp", "d.avif"].as_slice(),
			&["a.gif"],
			// the server's to judge
			&["photo"],
		] {
			social.check(&images(names).await, now)?;
		}
		let words = image("a.png", &"a".repeat(1_501)).await;
		let words = post("Look", Some(SocialEmbed::Images(vec![words])));
		check(&words, now).xpect_eq(SocialRefusal::Media);
		for name in ["song.mp3", "photo.heic"] {
			let video = SocialEmbed::Video(blob(name).await);
			check(&post("", Some(video)), now).xpect_eq(SocialRefusal::Media);
		}
		let text = post("Come along", None);
		let soon = Timestamp::now() + Duration::from_secs(4 * 60);
		check(&text, PublishTime::At(soon)).xpect_eq(SocialRefusal::NotAllowed);
		// 2. a file or a post the server judges
		let unknown = images(&["notes"]).await;
		social
			.prepare(unknown, now)
			.await
			.unwrap_err()
			.xmap(reason)
			.xpect_eq(SocialRefusal::Media);
		let publish =
			|| social.post(post("Come along", None), now, CallToken::mint());
		state.server().longest_text = 5;
		let err = publish().await.unwrap_err();
		err.to_string().xpect_contains("limit of 5");
		reason(err).xpect_eq(SocialRefusal::Unknown("422".into()));
		// 3. or whoever asks
		for (refusal, expected) in [
			(MockRefusal::Forbidden, SocialRefusal::NotAllowed),
			(MockRefusal::RefusedScope, SocialRefusal::NotAllowed),
		] {
			scene.mock.fail_next(MockFault::Refuse(refusal));
			reason(publish().await.unwrap_err()).xpect_eq(expected);
		}
		OK
	})
	.await;
}

/// One published again with its token is the post it was, whoever remembers.
#[beet::test]
async fn publishes_once_for_a_token() {
	let mock = MastodonMock::new();
	let state = mock.clone();
	with_scene(&mock, async move |social, _| {
		let count = state.server().statuses.len();
		let new = post("Come along", None);
		let prepared = social.prepare(new, PublishTime::Now).await?;
		let token = CallToken::mint();
		let first = social.publish(prepared.clone(), token.clone()).await?;
		social
			.publish(prepared.clone(), token)
			.await?
			.xpect_eq(first.clone());
		state.server().statuses.len().xpect_eq(count + 1);
		social
			.publish(prepared, CallToken::mint())
			.await?
			.id
			.xpect_not_eq(first.id);
		OK
	})
	.await;
}

/// A post not prepared is not published without its files.
#[beet::test]
async fn publishes_what_is_prepared_alone() {
	let mock = MastodonMock::new();
	let state = mock.clone();
	with_scene(&mock, async move |social, _| {
		let count = state.server().statuses.len();
		let video = SocialEmbed::Video(blob("open-day.mp4").await);
		let prepared = PreparedSocialPost {
			post: post("Come along", Some(video)),
			time: PublishTime::Now,
			upload_ids: Vec::new(),
		};
		social
			.publish(prepared, CallToken::mint())
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("once it is prepared");
		state.server().statuses.len().xpect_eq(count);
		OK
	})
	.await;
}

/// A server whose admin lets a post be longer is told by the tag.
#[beet::test]
async fn takes_the_limit_of_a_server() {
	let mock = MastodonMock::new();
	mock.server().longest_text = 5_000;
	let scene = SCENE.replace("garden/>", "garden longest_text=5000/>");
	MockTransport::new(mock.clone())
		.with_scope(SCOPES)
		.run(&scene, async |scene| {
			let social = scene.handle::<SocialClient>().await?;
			social.text_limit().chars.xpect_eq(5_000);
			social
				.post(
					post(&"a".repeat(5_000), None),
					PublishTime::Now,
					CallToken::mint(),
				)
				.await?;
			OK
		})
		.await
		.unwrap();
}

/// Each verb needs the scopes of the calls it makes, and none beside them.
#[beet::test(timeout_ms = 30_000)]
async fn needs_the_scopes_it_uses() {
	let mock = MastodonMock::new();
	let state = mock.clone();
	let posts = mock.posts();
	with_scene(&mock, async move |social, scene| {
		let expect_scopes = |verb: &str| {
			let needs = Mastodon::scopes();
			let need = needs.iter().find(|need| need.used_by == verb).unwrap();
			let used = std::mem::take(&mut state.server().scopes);
			need.any_of.as_slice().xpect_eq(
				[ScopeSet::parse(
					&used.into_iter().collect::<Vec<_>>().join(" "),
				)]
				.as_slice(),
			);
		};
		state.server().scopes.clear();
		social.list(None).await?;
		expect_scopes("social/list");
		social.status(posts[0].clone()).await?;
		expect_scopes("social/status");
		let images = vec![image("a.png", "A bed").await];
		let receipt = social
			.post(
				post("Look", Some(SocialEmbed::Images(images))),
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
