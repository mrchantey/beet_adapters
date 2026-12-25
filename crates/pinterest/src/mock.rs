//! [`PinterestMock`], answering as the pages of Pinterest's
//! [reference](https://developers.pinterest.com/docs/api/v5/) and its guide to
//! [boards and Pins](https://developers.pinterest.com/docs/work-with-organic-content-and-users/create-boards-and-pins/)
//! have it.
//!
//! What no page says is assumed as follows: a listing is told the newest first,
//! a pin or a board that is not there or not the account's is a `404`, removing
//! what is gone is one too, a count over every device comes under `all`, a
//! search matches a pin's description, and a listing of boards naming no
//! `privacy` holds the secret ones.
use crate::prelude::*;
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;

/// The account of a community garden.
#[derive(Clone)]
struct PinterestMock(Arc<Mutex<Pinboard>>);

struct Pinboard {
	boards: Vec<Json>,
	/// Each with the board it is a section of.
	sections: Vec<(String, Json)>,
	/// The newest last.
	pins: Vec<Json>,
	/// What each pin made here shows, by its id.
	shown: Vec<(String, Json)>,
	videos: Vec<StoredVideo>,
	/// How many things were made, one removed being counted.
	made: u64,
}

struct StoredVideo {
	id: String,
	bytes: Option<Vec<u8>>,
	/// How often it is said to be `processing`.
	processing: usize,
	fails: bool,
}

#[derive(Debug)]
struct Refusal(u16, String);

impl Refusal {
	fn invalid(message: impl Into<String>) -> Self { Self(400, message.into()) }
	fn missing(what: &str) -> Self { Self(404, format!("{what} not found.")) }

	/// The one shape a refusal has. Only a bad token's code is documented.
	fn respond(self) -> Response {
		let Self(status, message) = self;
		Response::with_json(&json!({"code": 2, "message": message}))
			.unwrap()
			.with_status(StatusCode::new(status))
	}
}

type Answered = Result<Json, Refusal>;

impl PinterestMock {
	/// The board of the reference's example.
	const BOARD: &'static str = "549755885175";
	const SECRET: &'static str = "549755885176";
	/// Another gardener's, who shares it.
	const SHARED: &'static str = "549755885177";
	const SECTION: &'static str = "5195035116725909603";
	/// Of somebody else's, on no board here.
	const FOREIGN: &'static str = "900";
	const USER: &'static str = "beetmania";
	/// Items on a page, however many more are asked for.
	const LISTED: usize = 3;
	const UPLOADS: &'static str =
		"pinterest-media-upload.s3-accelerate.amazonaws.com";

	/// Ten pins on the board, one of them another's and one saved, and one on
	/// the board shared.
	fn new() -> Self {
		let board = |id: &str, name: &str, privacy: &str, owner: &str| {
			json!({
				"id": id, "name": name, "privacy": privacy,
				"description": null, "owner": {"username": owner},
				"pin_count": 10, "follower_count": 13, "is_ads_only": false,
				"created_at": "2020-01-01T20:10:40",
			})
		};
		let mut pinboard = Pinboard {
			boards: vec![
				board(Self::BOARD, "What we grow", "PUBLIC", Self::USER),
				board(Self::SECRET, "Winter plans", "SECRET", Self::USER),
				board(Self::SHARED, "Hedges", "PUBLIC", "wren"),
				board("549755885178", "Compost", "PUBLIC", Self::USER),
			],
			sections: vec![(
				Self::BOARD.into(),
				json!({"id": Self::SECTION, "name": "Beds"}),
			)],
			pins: Vec::new(),
			shown: Vec::new(),
			videos: Vec::new(),
			made: 0,
		};
		for index in 0..11_u64 {
			let (board, is_owner) = match index {
				4 => (Self::BOARD, false),
				10 => (Self::SHARED, true),
				_ => (Self::BOARD, true),
			};
			pinboard.pins.push(json!({
				"id": format!("{}", 813744226420795000 + index),
				"title": format!("Week {index}"),
				"description": match index {
					// one saved with nothing said of it
					6 => Json::Null,
					_ => format!("What we sowed in week {index}.").into(),
				},
				"alt_text": null,
				"link": "https://garden.example/open-day",
				"board_id": board,
				"board_section_id": match index {
					2 => Self::SECTION.into(),
					_ => Json::Null,
				},
				// no zone, as in the guide's example
				"created_at": format!("2025-05-{:02}T01:13:01", index + 1),
				"is_owner": is_owner,
				"parent_pin_id": match index {
					6 => "700".into(),
					_ => Json::Null,
				},
				"creative_type": "REGULAR",
			}));
		}
		Self(Arc::new(Mutex::new(pinboard)))
	}

	fn pinboard(&self) -> MutexGuard<'_, Pinboard> { self.0.lock().unwrap() }

	/// What the last pin made shows.
	fn shown(&self) -> Json { self.pinboard().shown.last().unwrap().1.clone() }

	async fn ids(&self) -> SocialMockIds {
		let posts = self
			.pinboard()
			.pins
			.iter()
			.rev()
			.filter(|pin| {
				pin["board_id"] == Self::BOARD && pin["is_owner"] == true
			})
			.map(|pin| SocialPostId::parse(pin["id"].as_str().unwrap()))
			.collect::<Result<_, _>>()
			.unwrap();
		SocialMockIds {
			posts,
			// their store serves no url
			image: Some(Self::blob("seedling.png", b"png").await),
			video: Some(Self::blob("open-day.mov", b"film").await),
			tells_lost: false,
		}
	}

	async fn blob(name: &str, bytes: &'static [u8]) -> Blob {
		let blob = BlobStore::temp().blob(FwdPath::new(name).unwrap());
		blob.insert(bytes.to_vec()).await.unwrap();
		blob
	}
}

impl Pinboard {
	fn reply(&mut self, parts: &RequestParts, body: &[u8]) -> Answered {
		let path = parts
			.url()
			.path()
			.iter()
			.map(SmolStr::as_str)
			.collect::<Vec<_>>();
		let Some(path) = path.strip_prefix(&["v5"]) else {
			return Err(Refusal::missing("Route"));
		};
		let read = || {
			serde_json::from_slice::<Json>(body)
				.map_err(|err| Refusal::invalid(err.to_string()))
		};
		match (*parts.method(), path) {
			(HttpMethod::Get, ["user_account"]) => json!({
				"id": "2783136121146311751", "username": PinterestMock::USER,
				"account_type": "BUSINESS",
			})
			.xok(),
			// ---- boards ----
			(HttpMethod::Get, ["boards"]) => self.list_boards(parts),
			(HttpMethod::Post, ["boards"]) => self.create_board(read()?),
			(HttpMethod::Get, ["boards", board]) => self.board(board).cloned(),
			(HttpMethod::Get, ["boards", board, "sections"]) => {
				self.board(board)?;
				Self::page(
					parts,
					self.sections
						.iter()
						.filter(|(of, _)| of == board)
						.map(|(_, section)| section.clone())
						.collect(),
				)
			}
			(HttpMethod::Post, ["boards", board, "sections"]) => {
				self.board(board)?;
				let section = json!({
					"id": self.mint(), "name": read()?["name"],
				});
				self.sections.push((board.to_string(), section.clone()));
				section.xok()
			}
			// ---- pins ----
			(HttpMethod::Get, ["pins"]) => {
				self.list(parts, |pin| pin["is_owner"] == true)
			}
			(HttpMethod::Get, ["boards", board, "pins"]) => {
				self.board(board)?;
				self.list(parts, |pin| pin["board_id"] == *board)
			}
			(
				HttpMethod::Get,
				["boards", board, "sections", section, "pins"],
			) => {
				self.board(board)?;
				self.list(parts, |pin| {
					pin["board_id"] == *board
						&& pin["board_section_id"] == *section
				})
			}
			(HttpMethod::Get, ["search", "pins"]) => {
				if parts.get_param("page_size").is_some() {
					return Err(Refusal::invalid("no such parameter"));
				}
				let query = parts.get_param("query").unwrap_or_default();
				self.list(parts, |pin| {
					pin["is_owner"] == true
						&& pin["description"]
							.as_str()
							.is_some_and(|text| text.contains(query))
				})
			}
			(HttpMethod::Get, ["pins", pin]) => self.pin(pin).cloned(),
			(HttpMethod::Delete, ["pins", pin]) => {
				let pin = self.pin(pin)?["id"].clone();
				self.pins.retain(|other| other["id"] != pin);
				Json::Null.xok()
			}
			(HttpMethod::Post, ["pins"]) => self.create_pin(read()?),
			(HttpMethod::Post, ["pins", pin, "save"]) => {
				self.save_pin(pin, read()?)
			}
			(HttpMethod::Get, ["pins", pin, "analytics"]) => {
				self.pin(pin)?;
				Self::count(parts)
			}
			// ---- videos ----
			(HttpMethod::Post, ["media"]) => self.register(read()?),
			(HttpMethod::Get, ["media", id]) => {
				let video = self
					.videos
					.iter_mut()
					.find(|video| video.id == *id)
					.ok_or_else(|| Refusal::missing("Media"))?;
				let status = match (&video.bytes, video.processing) {
					(None, _) => "registered",
					(Some(_), 0) if video.fails => "failed",
					(Some(_), 0) => "succeeded",
					(Some(_), _) => {
						video.processing -= 1;
						"processing"
					}
				};
				json!({"media_id": id, "media_type": "video", "status": status})
					.xok()
			}
			_ => Err(Refusal::missing("Route")),
		}
	}

	/// By [Pagination](https://developers.pinterest.com/docs/reference/pagination/).
	fn page(parts: &RequestParts, items: Vec<Json>) -> Answered {
		if let Some(size) = parts.get_param("page_size")
			&& !size
				.parse::<usize>()
				.is_ok_and(|size| (1..=250).contains(&size))
		{
			return Err(Refusal::invalid("page_size is not in 1 to 250"));
		}
		let start = match parts.get_param("bookmark") {
			Some(bookmark) => bookmark
				.strip_prefix("Y2JV")
				.and_then(|start| start.parse::<usize>().ok())
				.ok_or_else(|| Refusal::invalid("bookmark is invalid"))?,
			None => 0,
		};
		let end = start + PinterestMock::LISTED;
		json!({
			"bookmark": (end < items.len()).then(|| format!("Y2JV{end}")),
			"items": items
				.into_iter()
				.skip(start)
				.take(PinterestMock::LISTED)
				.collect::<Vec<_>>(),
		})
		.xok()
	}

	fn list(
		&self,
		parts: &RequestParts,
		is_listed: impl Fn(&Json) -> bool,
	) -> Answered {
		let pins = self
			.pins
			.iter()
			.rev()
			.filter(|pin| is_listed(pin))
			.cloned()
			.collect();
		Self::page(parts, pins)
	}

	/// By [List boards](https://developers.pinterest.com/docs/api/v5/boards-list/),
	/// which with no `privacy` named answers all the token's scopes reach, at
	/// the worst the secret ones too.
	fn list_boards(&self, parts: &RequestParts) -> Answered {
		let asked = parts.get_param("privacy");
		let is_listed: fn(&str) -> bool = match asked {
			None | Some("ALL") => |_| true,
			Some("PUBLIC") => |privacy| privacy == "PUBLIC",
			Some("PROTECTED") => |privacy| privacy == "PROTECTED",
			Some("SECRET") => |privacy| privacy == "SECRET",
			Some("PUBLIC_AND_SECRET") => |privacy| privacy != "PROTECTED",
			Some(_) => return Err(Refusal::invalid("privacy is invalid")),
		};
		let boards = self
			.boards
			.iter()
			.filter(|board| {
				is_listed(board["privacy"].as_str().unwrap_or_default())
			})
			.cloned()
			.collect();
		Self::page(parts, boards)
	}

	fn board(&self, id: &str) -> Result<&Json, Refusal> {
		self.boards
			.iter()
			.find(|board| board["id"] == id)
			.ok_or_else(|| Refusal::missing("Board"))
	}

	fn pin(&self, id: &str) -> Result<&Json, Refusal> {
		self.pins
			.iter()
			.find(|pin| pin["id"] == id)
			.ok_or_else(|| Refusal::missing("Pin"))
	}

	fn mint(&mut self) -> String {
		self.made += 1;
		format!("{}", 913744226420795000 + self.made)
	}

	fn create_board(&mut self, mut board: Json) -> Answered {
		if board["name"].as_str().is_none_or(str::is_empty) {
			return Err(Refusal::invalid("name is required"));
		}
		board["id"] = self.mint().into();
		board["owner"] = json!({"username": PinterestMock::USER});
		board["pin_count"] = 0.into();
		self.boards.push(board.clone());
		board.xok()
	}

	/// By [Create Pin](https://developers.pinterest.com/docs/api/v5/pins-create/).
	fn create_pin(&mut self, mut pin: Json) -> Answered {
		// 1. what is said
		for (field, most) in [
			("title", 100),
			("description", 800),
			("alt_text", 500),
			("link", 2048),
		] {
			if pin[field]
				.as_str()
				.is_some_and(|text| text.chars().count() > most)
			{
				return Err(Refusal::invalid(format!("{field} is too long")));
			}
		}
		self.check_place(&pin)?;
		// 2. what is shown
		let source = pin
			.as_object_mut()
			.unwrap()
			.remove("media_source")
			.ok_or_else(|| Refusal::invalid("media_source is required"))?;
		let is_picture = |item: &Json| {
			["image/jpeg", "image/png"]
				.contains(&item["content_type"].as_str().unwrap_or_default())
				&& item["data"].as_str().is_some_and(|data| {
					BASE64_STANDARD
						.decode(data)
						.is_ok_and(|bytes| !bytes.is_empty())
				})
		};
		let is_shown = match source["source_type"].as_str() {
			Some("image_base64") => is_picture(&source),
			Some("image_url") => source["url"].is_string(),
			Some("multiple_image_base64") => {
				source["items"].as_array().is_some_and(|items| {
					(2..=5).contains(&items.len())
						&& items.iter().all(is_picture)
				})
			}
			Some("video_id") => {
				source["cover_image_key_frame_time"].is_u64()
					&& self.videos.iter().any(|video| {
						source["media_id"] == video.id.as_str()
							&& video.bytes.is_some()
							&& video.processing == 0
							&& !video.fails
					})
			}
			_ => false,
		};
		if !is_shown {
			return Err(Refusal::invalid("media_source is invalid"));
		}
		// 3. made
		let id = self.mint();
		self.shown.push((id.clone(), source));
		self.keep(id, pin, Json::Null)
	}

	/// Any public pin may be saved
	/// ([Save Pin](https://developers.pinterest.com/docs/api/v5/pins-save/)).
	fn save_pin(&mut self, pin: &str, place: Json) -> Answered {
		self.check_place(&place)?;
		if self.pin(pin).is_err() && pin != PinterestMock::FOREIGN {
			return Err(Refusal::missing("Pin"));
		}
		let id = self.mint();
		self.keep(id, place, pin.into())
	}

	fn keep(&mut self, id: String, mut pin: Json, parent: Json) -> Answered {
		let now = Timestamp::now().format_iso8601_secs();
		pin["id"] = id.into();
		pin["created_at"] = now.trim_end_matches('Z').into();
		pin["is_owner"] = true.into();
		pin["parent_pin_id"] = parent;
		pin["creative_type"] = "REGULAR".into();
		self.pins.push(pin.clone());
		pin.xok()
	}

	fn check_place(&self, place: &Json) -> Result<(), Refusal> {
		let board = place["board_id"].as_str().unwrap_or_default();
		self.board(board)?;
		match place["board_section_id"].as_str() {
			Some(section)
				if !self
					.sections
					.iter()
					.any(|(of, kept)| of == board && kept["id"] == section) =>
			{
				Err(Refusal::missing("Board section"))
			}
			_ => Ok(()),
		}
	}

	/// By [Get Pin analytics](https://developers.pinterest.com/docs/api/v5/pins-analytics/).
	fn count(parts: &RequestParts) -> Answered {
		let day = |name: &str| {
			parts
				.get_param(name)
				.and_then(|day| Date::parse(day).ok())
				.ok_or_else(|| Refusal::invalid(format!("{name} is no date")))
		};
		let (first, last) = (day("start_date")?, day("end_date")?);
		let metrics = parts.get_param("metric_types").unwrap_or_default();
		if first.days_until(Date::today()) > 90
			|| !(0..=90).contains(&first.days_until(last))
			|| metrics.is_empty()
		{
			return Err(Refusal::invalid("no such report"));
		}
		json!({"all": {
			"summary_metrics": {"IMPRESSION": 240, "SAVE": 20, "SAVE_RATE": 0.18},
			"lifetime_metrics": {"TOTAL_COMMENTS": 10, "TOTAL_REACTIONS": 12},
			"daily_metrics": [],
		}})
		.xok()
	}

	/// By [Register media upload](https://developers.pinterest.com/docs/api/v5/media-create/).
	fn register(&mut self, body: Json) -> Answered {
		if body["media_type"] != "video" {
			return Err(Refusal::invalid("media_type is invalid"));
		}
		let id = self.mint();
		self.videos.push(StoredVideo {
			id: id.clone(),
			bytes: None,
			processing: 1,
			fails: false,
		});
		json!({
			"media_id": id,
			"media_type": "video",
			"upload_url": format!("https://{}/", PinterestMock::UPLOADS),
			"upload_parameters": {
				"x-amz-date": "20220127T185143Z",
				"x-amz-signature": "mock-signature",
				"key": format!("uploads/{id}"),
				"policy": "mock-policy",
				"Content-Type": "multipart/form-data",
			},
		})
		.xok()
	}

	/// The storage a video goes to, which reads nothing after the file.
	fn upload(&mut self, content_type: &str, body: &[u8]) -> Result<Response> {
		let form = Multipart::parse(content_type, body)?;
		let field = |name: &str| {
			form.parts()
				.iter()
				.find(|part| part.name() == Some(name))
				.map(|part| part.media().as_utf8().unwrap().to_string())
		};
		field("policy").xpect_eq(Some("mock-policy".into()));
		field("x-amz-signature").xpect_eq(Some("mock-signature".into()));
		let file = form.parts().last().unwrap();
		file.name().xpect_eq(Some("file"));
		let key = field("key").unwrap();
		let video = self
			.videos
			.iter_mut()
			.find(|video| key == format!("uploads/{}", video.id))
			.unwrap();
		let bytes = file.media().bytes().to_vec();
		video.fails = bytes == b"broken";
		video.bytes = Some(bytes);
		Response::from_status(StatusCode::NO_CONTENT).xok()
	}
}

impl VendorMock for PinterestMock {
	fn install(&self, app: &mut App) { app.add_plugins(PinterestPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let sent = request.headers.first_raw("authorization");
			if request.url().host() == Some(Self::UPLOADS) {
				// "No Bearer Authorization is needed for this step"
				sent.xpect_none();
				let (parts, body) = request.into_parts();
				let content = parts.headers.first_raw("content-type").unwrap();
				let body = body.into_bytes().await?;
				return this.pinboard().upload(content, &body);
			}
			let is_known = sent
				.and_then(|sent| sent.strip_prefix("Bearer "))
				.is_some_and(|sent| sent.contains(MockTransport::CREDENTIAL));
			if !is_known {
				return this
					.refuse(&request, MockRefusal::LapsedToken)
					.unwrap()
					.xok();
			}
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			let status = match *parts.method() {
				HttpMethod::Post => StatusCode::CREATED,
				_ => StatusCode::OK,
			};
			match this.pinboard().reply(&parts, &body) {
				Ok(Json::Null) => Response::from_status(StatusCode::NO_CONTENT),
				Ok(answer) => Response::with_json(&answer)?.with_status(status),
				Err(refusal) => refusal.respond(),
			}
			.xok()
		})
	}

	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		let limited = |wait: Duration| {
			Refusal(429, "The user has sent too many requests".into())
				.respond()
				.with_header("x-ratelimit-reset", &wait.as_secs().to_string())
		};
		match refusal {
			MockRefusal::LapsedToken => {
				Refusal(401, "Authentication failed.".into()).respond()
			}
			MockRefusal::RefusedScope | MockRefusal::Forbidden => Refusal(
				403,
				"The request was valid, but the server is refusing action. \
				 The user might not have the necessary permissions for a \
				 resource."
					.into(),
			)
			.respond(),
			MockRefusal::Throttled { wait } => limited(wait),
			// what trial access is counted by
			MockRefusal::QuotaSpent => limited(Duration::from_secs(40_000)),
			MockRefusal::NotFound => Refusal::missing("Resource").respond(),
			// no page says one lapses
			MockRefusal::CursorExpired => return None,
			MockRefusal::Unavailable => {
				Refusal(503, "Service Unavailable".into()).respond()
			}
		}
		.xsome()
	}

	/// Nothing here is watched.
	fn happen(&self, _: MockEvent) {}
}

const VERBS: &str = r#"board="549755885175" verbs=["social", "social/publish",
	"social/remove", "pinterest", "pinterest/create-board",
	"pinterest/create-section", "pinterest/create-pin", "pinterest/save-pin"]"#;

/// Run `test` with the garden signed in and its tag declaring `tag` too.
async fn with_scene<Fut>(
	mock: &PinterestMock,
	tag: &str,
	test: impl 'static + FnOnce(MockScene) -> Fut,
) where
	Fut: 'static + Future<Output = Result>,
{
	let scene = format!(
		r#"
<PinterestAccount bx:ref="garden" name="garden" client_id="1234567"
	client_secret="PINTEREST_CLIENT" secret="GARDEN_PINTEREST"/>
<Router>
	<Pinterest account=$entity:garden {tag}/>
</Router>
"#
	);
	MockTransport::new(mock.clone())
		.run(&scene, test)
		.await
		.unwrap();
}

/// What a verb answers, asked as a command is.
async fn ask(scene: &MockScene, path: &str) -> Result<Json> {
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
		.exchange(Request::get(path))
		.await
		.into_result()
		.await?
		.json()
		.await
}

fn post(title: Option<&str>, embed: SocialEmbed) -> SocialPost {
	SocialPost {
		text: "Open day".into(),
		title: title.map(SmolStr::from),
		embed: Some(embed),
	}
}

fn images(blobs: Vec<Blob>) -> SocialEmbed {
	blobs
		.into_iter()
		.enumerate()
		.map(|(index, blob)| SocialImage {
			blob,
			alt_text: format!("Seedling {index}"),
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
	let mock = PinterestMock::new();
	let ids = mock.ids().await;
	with_scene(&mock, VERBS, |scene| async move {
		let social = scene.handle::<SocialClient>().await?;
		SocialClient::run(social, scene.mock.clone(), ids).await
	})
	.await;
}

/// A reply of a client's own, which a check asks for over and over.
macro_rules! reply {
	($client:ident, $call:expr) => {{
		let $client = $client.clone();
		Box::pin(async move { $call.await })
	}};
}

#[beet::test(timeout_ms = 60_000)]
async fn reads_conform() {
	with_scene(&PinterestMock::new(), VERBS, |scene| async move {
		let checks = ContractChecks::new(&scene.mock);
		let client = scene.own::<PinterestClient>().await?;
		const BOARD: &str = PinterestMock::BOARD;
		const PIN: &str = "813744226420795003";
		const OWN: PinPlace = PinPlace::Account;
		// 1. each kind of answer, in every way it may be refused
		checks
			.read("boards", || reply!(client, client.boards(None)))
			.await?;
		checks
			.read("sections", || reply!(client, client.sections(BOARD, None)))
			.await?;
		checks
			.read("pins", || reply!(client, client.pins(&OWN, None)))
			.await?;
		checks
			.read("search", || reply!(client, client.search("sowed", None)))
			.await?;
		checks
			.read("count", || reply!(client, client.counted(PIN, 7)))
			.await?;
		// 2. what is not there
		checks
			.missing("pin", || reply!(client, client.pin(PIN)))
			.await?;
		checks
			.missing("board", || reply!(client, client.board(BOARD)))
			.await?;
		checks
			.missing_parent("sections", || {
				reply!(client, client.sections(BOARD, None))
			})
			.await?;
		client.pin("404").await?.xpect_none();
		// 3. whole over their pages, a pin of another's being on no list of the
		// account's own
		let pins = checks
			.pages("pins", |page| reply!(client, client.pins(&OWN, page)))
			.await?;
		pins.len().xpect_eq(10);
		pins.iter().all(|pin| pin.is_own == Some(true)).xpect_true();
		let section = PinPlace::Section {
			board: BOARD.into(),
			section: PinterestMock::SECTION.into(),
		};
		client.pins(&section, None).await?.items.len().xpect_eq(1);
		OK
	})
	.await;
}

/// What a command answers of what there is.
#[beet::test]
async fn answers_commands() {
	with_scene(&PinterestMock::new(), VERBS, |scene| async move {
		let boards = ask(&scene, "pinterest/boards").await?;
		boards["items"][0].xpect_eq(json!({
			"id": PinterestMock::BOARD, "name": "What we grow",
			"description": "", "privacy": "PUBLIC", "owner": "beetmania",
			"pins": 10, "followers": 13,
		}));
		// no secret one, though the tag's `pinterest/search` may read them
		boards["items"]
			.as_array()
			.unwrap()
			.iter()
			.all(|board| board["privacy"] == "PUBLIC")
			.xpect_true();
		// the tag's own board, where none is named
		let sections = ask(&scene, "pinterest/sections").await?;
		sections["items"][0]["name"].xpect_eq(json!("Beds"));
		let pin = ask(&scene, "pinterest/pin?pin=813744226420795006").await?;
		pin["saved_from"].xpect_eq(json!("700"));
		pin["description"].xpect_eq(json!(""));
		ask(&scene, "pinterest/pin?pin=404")
			.await?
			.xpect_eq(json!(null));
		ask(&scene, "pinterest/pin?pin=what").await.xpect_err();
		let counted =
			ask(&scene, "pinterest/analytics?pin=813744226420795006&days=7")
				.await?;
		counted["period"]["SAVE_RATE"].xpect_eq(json!(0.18));
		counted["lifetime"]["TOTAL_REACTIONS"].xpect_eq(json!(12.0));
		ask(&scene, "pinterest/analytics?pin=404&days=91")
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("1 to 90 days");
		OK
	})
	.await;
}

/// A pin with a link, one saved, a board and a section, each once for its
/// token.
#[beet::test]
async fn makes_each_once() {
	let mock = PinterestMock::new();
	let pinterest = mock.clone();
	with_scene(&mock, VERBS, |scene| async move {
		// 1. a board and a section of it
		let make = "pinterest/create-board?name=Herbs&token=one";
		let board = ask(&scene, make).await?;
		ask(&scene, make).await?["id"].xpect_eq(board["id"].clone());
		board["privacy"].xpect_eq(json!("PUBLIC"));
		let board = board["id"].as_str().unwrap().to_string();
		let make = format!(
			"pinterest/create-section?name=Mint&board={board}&token=one"
		);
		let section = ask(&scene, &make).await?;
		ask(&scene, &make).await?.xpect_eq(section.clone());
		let section = section["id"].as_str().unwrap().to_string();
		// 2. a pin in it
		let make = format!(
			"pinterest/create-pin?image=https://garden.example/mint.jpg\
			 &link=https://garden.example/mint&alt_text=Mint&title=Mint\
			 &board={board}&section={section}&token=one"
		);
		let pin = ask(&scene, &make).await?;
		ask(&scene, &make).await?["id"].xpect_eq(pin["id"].clone());
		pin["link"].xpect_eq(json!("https://garden.example/mint"));
		pin["section"].xpect_eq(json!(section));
		pinterest.shown().xpect_eq(json!({
			"source_type": "image_url", "url": "https://garden.example/mint.jpg",
		}));
		// 3. another's, saved to the tag's own board
		let make = "pinterest/save-pin?pin=900&token=one";
		let saved = ask(&scene, make).await?;
		ask(&scene, make).await?["id"].xpect_eq(saved["id"].clone());
		saved["saved_from"].xpect_eq(json!("900"));
		saved["board"].xpect_eq(json!(PinterestMock::BOARD));
		pinterest.pinboard().made.xpect_eq(4);
		// 4. refused before it is asked
		ask(
			&scene,
			"pinterest/create-pin?image=https://garden.example/a.jpg&alt_text=",
		)
		.await
		.unwrap_err()
		.to_string()
		.xpect_contains("no alt text");
		pinterest.pinboard().made.xpect_eq(4);
		OK
	})
	.await;
}

/// One picture, several and a video, each whole and with the words said of it.
#[beet::test(timeout_ms = 30_000)]
async fn publishes_files_whole() {
	let mock = PinterestMock::new();
	let pinterest = mock.clone();
	let tag = r#"board="549755885175" ai_modified=true
		verbs=["social", "social/publish"]"#;
	with_scene(&mock, tag, |scene| async move {
		let social = scene.handle::<SocialClient>().await?;
		let publish =
			|post| social.post(post, PublishTime::Now, CallToken::mint());
		let made = || pinterest.pinboard().pins.last().unwrap().clone();
		// 1. a picture
		let one = PinterestMock::blob("one.png", b"one").await;
		let two = PinterestMock::blob("two.jpg", b"two").await;
		publish(post(Some("Come by"), images(vec![one.clone()]))).await?;
		pinterest.shown().xpect_eq(json!({
			"source_type": "image_base64", "content_type": "image/png",
			"data": BASE64_STANDARD.encode("one"),
		}));
		let pin = made();
		pin["title"].xpect_eq(json!("Come by"));
		pin["description"].xpect_eq(json!("Open day"));
		pin["alt_text"].xpect_eq(json!("Seedling 0"));
		pin["ai_disclosures"].xpect_eq(json!({"values": ["AI_MODIFIED"]}));
		// 2. two, whose words are said together
		publish(post(None, images(vec![one, two]))).await?;
		let shown = pinterest.shown();
		shown["source_type"].xpect_eq(json!("multiple_image_base64"));
		shown["items"][1].xpect_eq(json!({
			"content_type": "image/jpeg", "data": BASE64_STANDARD.encode("two"),
		}));
		made()["alt_text"].xpect_eq(json!("Seedling 0\nSeedling 1"));
		// 3. a video, processed before the pin
		let film = PinterestMock::blob("film.mp4", b"film").await;
		publish(post(None, SocialEmbed::Video(film))).await?;
		let shown = pinterest.shown();
		shown["source_type"].xpect_eq(json!("video_id"));
		shown["cover_image_key_frame_time"].xpect_eq(json!(0));
		pinterest.pinboard().videos[0]
			.bytes
			.clone()
			.xpect_eq(Some(b"film".to_vec()));
		OK
	})
	.await;
}

/// Each refusal says what of the post it is of, and none leaves a pin.
#[beet::test(timeout_ms = 30_000)]
async fn says_why_a_post_is_refused() {
	let mock = PinterestMock::new();
	let pinterest = mock.clone();
	with_scene(&mock, VERBS, |scene| async move {
		let social = scene.handle::<SocialClient>().await?;
		let check = |post| reason(social.check(&post, PublishTime::Now));
		let one = PinterestMock::blob("one.png", b"one").await;
		// 1. before anything is asked
		check(post(None, images(vec![one.clone(); 6])))
			.xpect_eq(SocialRefusal::Media);
		let gif = PinterestMock::blob("one.gif", b"one").await;
		check(post(None, images(vec![gif]))).xpect_eq(SocialRefusal::Media);
		let long = "a".repeat(101);
		check(post(Some(&long), images(vec![one.clone()])))
			.xpect_eq(SocialRefusal::NotAllowed);
		let webm = PinterestMock::blob("film.webm", b"film").await;
		check(post(None, SocialEmbed::Video(webm)))
			.xpect_eq(SocialRefusal::Media);
		scene.mock.calls().len().xpect_eq(0);
		// 2. a video Pinterest cannot process
		let publish =
			|post| social.post(post, PublishTime::Now, CallToken::mint());
		let broken = PinterestMock::blob("broken.mp4", b"broken").await;
		reason(publish(post(None, SocialEmbed::Video(broken))).await)
			.xpect_eq(SocialRefusal::Media);
		// 3. an app that made as much as a day allows
		scene
			.mock
			.fail_after(1, MockFault::Refuse(MockRefusal::QuotaSpent));
		reason(publish(post(None, images(vec![one]))).await)
			.xpect_eq(SocialRefusal::Quota);
		pinterest.pinboard().pins.len().xpect_eq(11);
		OK
	})
	.await;
}

/// A board nobody else sees takes no post, and one that is not there says so.
#[beet::test]
async fn posts_to_a_public_board_alone() {
	for (board, said) in [
		(PinterestMock::SECRET, "`SECRET`"),
		("404", "no board `404`"),
	] {
		let tag =
			format!(r#"board="{board}" verbs=["social", "social/publish"]"#);
		with_scene(&PinterestMock::new(), &tag, move |scene| async move {
			let social = scene.handle::<SocialClient>().await?;
			let one = PinterestMock::blob("one.png", b"one").await;
			let post = post(None, images(vec![one]));
			social
				.post(post, PublishTime::Now, CallToken::mint())
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains(said);
			OK
		})
		.await;
	}
}

/// Without a board there are no posts, and a call names its own.
#[beet::test]
async fn needs_no_board() {
	let tag = r#"verbs=["pinterest", "pinterest/save-pin"]"#;
	with_scene(&PinterestMock::new(), tag, |scene| async move {
		scene.handle::<SocialClient>().await.xpect_err();
		ask(&scene, "pinterest/save-pin?pin=900")
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("name a `board`");
		let save = format!(
			"pinterest/save-pin?pin=900&board={}",
			PinterestMock::SHARED
		);
		ask(&scene, &save).await?["saved_from"].xpect_eq(json!("900"));
		OK
	})
	.await;
}

/// Whoever it is, by the name others know them by.
#[beet::test]
async fn names_the_account() {
	with_scene(&PinterestMock::new(), VERBS, |scene| async move {
		let account = scene
			.world()
			.with_state::<Query<&VendorAccount>, _>(|accounts| {
				accounts.iter().next().cloned()
			})
			.await
			.unwrap();
		account
			.check()
			.await?
			.name
			.xpect_eq(Some("beetmania".into()));
		OK
	})
	.await;
}
