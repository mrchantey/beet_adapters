//! [`TwitchMock`], Twitch as its documentation has it, and the suites run over
//! it.
use crate::prelude::*;
use crate::socket::test::Setup;
use crate::socket::test::mention;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;

/// One user, their channel and those they follow in memory, by the
/// [reference](https://dev.twitch.tv/docs/api/reference).
///
/// What the reference leaves unsaid is assumed as follows: a channel with no
/// category has empty text for one, a schedule asked for ids it does not hold
/// is one with none of them rather than a `404`, a parameter it does not list
/// is a `400`, and so is a message replying to one that is not in the room.
#[derive(Clone)]
pub(crate) struct TwitchMock(Arc<Mutex<TwitchState>>);

pub(crate) struct TwitchState {
	channels: BTreeMap<String, StoredChannel>,
	/// Whoever the user follows and is followed by, the last first.
	following: Vec<(String, Timestamp)>,
	followers: Vec<(String, Timestamp)>,
	/// The schedule of the user's own channel, the first first.
	segments: Vec<StoredSegment>,
	/// Every clip, Twitch's own and those cut since.
	clips: Vec<Json>,
	markers: Vec<Json>,
	/// Every message that was let through, with its room.
	pub said: Vec<(String, Json)>,
	pub announced: Vec<Json>,
	pub deleted: Vec<String>,
	/// Each subscription, by its session, type and room.
	pub subscriptions: Vec<(String, String, String)>,
	/// Why the next message is dropped.
	pub drop: Option<&'static str>,
	/// The rooms the user is banned from.
	pub banned: Vec<String>,
	/// Whether the user is neither a partner nor an affiliate.
	is_unaffiliated: bool,
	/// From when to when the user says they are away.
	vacation: Option<(Timestamp, Timestamp)>,
	/// Whether so many left a chat that a cursor into it is past the end.
	has_emptied: bool,
	/// Whether the token is good.
	pub is_revoked: bool,
	pub validated: usize,
	made: usize,
}

#[derive(Clone)]
struct StoredChannel {
	login: String,
	name: String,
	title: String,
	category: Option<&'static str>,
	tags: Vec<String>,
	language: String,
	/// When its stream started.
	live: Option<Timestamp>,
	viewers: u64,
}

#[derive(Clone)]
struct StoredSegment {
	id: String,
	/// What every week of one shares.
	series: String,
	start: Timestamp,
	minutes: u64,
	title: String,
	category: Option<String>,
	is_weekly: bool,
	is_canceled: bool,
}

impl StoredSegment {
	fn end(&self) -> Timestamp {
		self.start + Duration::from_secs(self.minutes * 60)
	}
}

/// A refusal by its status and message, in the
/// [shape](https://dev.twitch.tv/docs/api/guide) of every one.
#[derive(Debug, Clone, Copy)]
struct TwitchRefusal(u16, &'static str);

impl TwitchRefusal {
	const INVALID: Self = Self(400, "The parameter is not valid.");
	const CURSOR: Self = Self(400, "The cursor is not valid.");
	const TOKEN: Self = Self(401, "Invalid OAuth token");
	const USER: Self =
		Self(401, "The ID must match the user ID in the access token.");
	const FORBIDDEN: Self = Self(403, "The user may not do this.");
	const NOT_FOUND: Self = Self(404, "It was not found.");

	fn respond(self) -> Response {
		let error = match self.0 {
			400 => "Bad Request",
			401 => "Unauthorized",
			403 => "Forbidden",
			404 => "Not Found",
			409 => "Conflict",
			429 => "Too Many Requests",
			_ => "Service Unavailable",
		};
		Response::with_json(&json!({
			"error": error, "status": self.0, "message": self.1,
		}))
		.unwrap()
		.with_status(StatusCode::new(self.0))
	}
}

type Answer = Result<(u16, Json), TwitchRefusal>;

impl TwitchMock {
	pub const ME: &'static str = "1337";
	pub const LOGIN: &'static str = "beetmania";
	/// One the user moderates and follows, live.
	pub const ROBIN: &'static str = "7734";
	/// One the user follows, live and of no category.
	pub const BILLY: &'static str = "7735";
	/// One that is not live, and has no schedule.
	pub const QUIET: &'static str = "7736";
	const CLIENT_ID: &'static str = "AppClientId";
	/// How many a page holds, whatever is asked for: "the API may return fewer"
	/// (<https://dev.twitch.tv/docs/api/guide>).
	const PAGE: usize = 2;
	const CATEGORIES: [(&'static str, &'static str); 5] = [
		("509670", "Science & Technology"),
		("33214", "Pond Life"),
		("33215", "Pond Life 2"),
		("33216", "The Pond"),
		("33217", "Ponds of the North"),
	];

	pub fn new() -> Self {
		let channel = |login: &str, name: &str, category, live| StoredChannel {
			login: login.into(),
			name: name.into(),
			title: format!("{name} says hello"),
			category,
			tags: vec!["Allotment".into()],
			language: "en".into(),
			live,
			viewers: 0,
		};
		let secs = Timestamp::from_secs;
		let mut channels = BTreeMap::new();
		let began = Some(secs(1_790_000_000));
		for (id, viewers, channel) in [
			(
				Self::ME,
				12,
				channel(Self::LOGIN, "Beetmania", Some("509670"), began),
			),
			(
				Self::ROBIN,
				99,
				channel("robin_reed", "Robin_Reed", Some("33214"), began),
			),
			(Self::BILLY, 5, channel("billy", "Billy", None, began)),
			(Self::QUIET, 0, channel("quiet", "Quiet", None, None)),
		] {
			channels
				.insert(id.to_string(), StoredChannel { viewers, ..channel });
		}
		for index in 0..3 {
			let login = format!("viewer{index}");
			channels.insert(
				format!("800{index}"),
				channel(&login, &login, Some("33214"), began),
			);
		}
		let everybody = [Self::ROBIN, Self::BILLY, "8000", "8001", "8002"];
		let follows = |ids: &[&str]| {
			ids.iter()
				.enumerate()
				.map(|(index, id)| {
					(id.to_string(), secs(1_780_000_000 - index as i64 * 60))
				})
				.collect::<Vec<_>>()
		};
		let clip = |index: usize| {
			Self::clip(&format!("Clip{index}"), Self::ME, "A splash", 30.0, 9)
		};
		let mut state = TwitchState {
			channels,
			following: follows(&everybody),
			followers: follows(&everybody),
			segments: Vec::new(),
			clips: (0..5).map(clip).collect(),
			markers: (0..5)
				.map(|index| {
					json!({
						"id": format!("marker{index}"),
						"created_at": "2026-12-20T09:00:00Z",
						// "Is an empty string if the user didn't provide one"
						"description": "",
						"position_seconds": index * 60,
						"URL": "https://www.twitch.tv/beetmania/manager/highlighter/1",
					})
				})
				.collect(),
			said: Vec::new(),
			announced: Vec::new(),
			deleted: Vec::new(),
			subscriptions: Vec::new(),
			drop: None,
			banned: Vec::new(),
			is_unaffiliated: false,
			vacation: None,
			has_emptied: false,
			is_revoked: false,
			validated: 0,
			made: 0,
		};
		// one by itself, then each week of one that recurs, the first tomorrow
		let hour = 60 * 60;
		let now = Timestamp::now().secs() / hour * hour;
		state.segments = vec![StoredSegment {
			id: "alone".into(),
			series: "alone".into(),
			start: secs(now + 2 * hour),
			minutes: 90,
			title: "Planting out".into(),
			category: None,
			is_weekly: false,
			is_canceled: false,
		}];
		state.repeat("weekly", secs(now + 24 * hour), 60, "Weeding", None);
		Self(Arc::new(Mutex::new(state)))
	}

	pub fn state(&self) -> MutexGuard<'_, TwitchState> {
		self.0.lock().unwrap()
	}

	/// <https://dev.twitch.tv/docs/api/reference/clips#get-clips>
	fn clip(id: &str, of: &str, title: &str, secs: f64, views: u64) -> Json {
		json!({
			"id": id,
			"url": format!("https://clips.twitch.tv/{id}"),
			"embed_url": format!("https://clips.twitch.tv/embed?clip={id}"),
			"broadcaster_id": of,
			"broadcaster_name": "Beetmania",
			"creator_id": Self::ROBIN,
			"creator_name": "Robin_Reed",
			"video_id": "",
			"game_id": "509670",
			"language": "en",
			"title": title,
			"view_count": views,
			"created_at": "2026-12-20T09:00:00Z",
			"thumbnail_url": "https://clips-media-assets2.twitch.tv/a.jpg",
			"duration": secs,
			"vod_offset": null,
			"is_featured": false,
		})
	}

	fn category(id: &str) -> (String, String) {
		Self::CATEGORIES
			.iter()
			.find(|(category, _)| *category == id)
			.map(|(id, name)| (id.to_string(), name.to_string()))
			.unwrap_or_default()
	}

	/// The parameters each request [lists](https://dev.twitch.tv/docs/api/reference)
	/// that the adapter has any use for, `None` for one there is no such of.
	fn params(
		method: HttpMethod,
		path: &str,
	) -> Option<&'static [&'static str]> {
		match (method, path) {
			(HttpMethod::Get, "users") => &["id", "login"][..],
			(HttpMethod::Get | HttpMethod::Patch, "channels") => {
				&["broadcaster_id"]
			}
			(HttpMethod::Get, "channels/followed") => {
				&["user_id", "broadcaster_id", "first", "after"]
			}
			(HttpMethod::Get, "channels/followers") => {
				&["user_id", "broadcaster_id", "first", "after"]
			}
			(HttpMethod::Get, "streams") => &[
				"user_id",
				"user_login",
				"game_id",
				"type",
				"language",
				"first",
				"after",
			],
			(HttpMethod::Get, "streams/followed") => {
				&["user_id", "first", "after"]
			}
			(HttpMethod::Get, "streams/markers") => {
				&["user_id", "video_id", "first", "after"]
			}
			(HttpMethod::Post, "streams/markers") => &[],
			(HttpMethod::Get, "search/channels") => {
				&["query", "live_only", "first", "after"]
			}
			(HttpMethod::Get, "search/categories") => {
				&["query", "first", "after"]
			}
			(HttpMethod::Get, "games") => &["id", "name", "igdb_id"],
			(HttpMethod::Get, "schedule") => {
				&["broadcaster_id", "id", "start_time", "first", "after"]
			}
			(HttpMethod::Post, "schedule/segment") => &["broadcaster_id"],
			(HttpMethod::Patch | HttpMethod::Delete, "schedule/segment") => {
				&["broadcaster_id", "id"]
			}
			(HttpMethod::Get, "clips") => &[
				"broadcaster_id",
				"game_id",
				"id",
				"started_at",
				"ended_at",
				"first",
				"after",
				"is_featured",
			],
			(HttpMethod::Post, "clips") => {
				&["broadcaster_id", "title", "duration"]
			}
			(HttpMethod::Get, "videos") => &[
				"id", "user_id", "game_id", "language", "period", "sort",
				"type", "first", "after",
			],
			(HttpMethod::Post, "chat/messages") => &[],
			(HttpMethod::Post, "chat/announcements") => {
				&["broadcaster_id", "moderator_id"]
			}
			(HttpMethod::Get, "chat/chatters") => {
				&["broadcaster_id", "moderator_id", "first", "after"]
			}
			(HttpMethod::Delete, "moderation/chat") => {
				&["broadcaster_id", "moderator_id", "message_id"]
			}
			(HttpMethod::Post, "eventsub/subscriptions") => &[],
			_ => return None,
		}
		.xsome()
	}

	/// The fields of each body, as [`params`](Self::params).
	fn fields(path: &str) -> &'static [&'static str] {
		match path {
			"channels" => &["game_id", "broadcaster_language", "title", "tags"],
			"streams/markers" => &["user_id", "description"],
			"schedule/segment" => &[
				"start_time",
				"timezone",
				"duration",
				"is_recurring",
				"is_canceled",
				"category_id",
				"title",
			],
			"chat/messages" => &[
				"broadcaster_id",
				"sender_id",
				"message",
				"reply_parent_message_id",
			],
			"chat/announcements" => &["message", "color"],
			"eventsub/subscriptions" => {
				&["type", "version", "condition", "transport"]
			}
			_ => &[],
		}
	}

	/// A page of `items`, one of nothing with more to come after the first.
	///
	/// "The object is empty if there are no more pages left"
	/// (<https://dev.twitch.tv/docs/api/guide>).
	fn page(
		parts: &RequestParts,
		most: usize,
		items: Vec<Json>,
	) -> Result<Json, TwitchRefusal> {
		let first = match parts.get_param("first") {
			Some(first) => first
				.parse::<usize>()
				.ok()
				.filter(|first| (1..=most).contains(first))
				.ok_or(TwitchRefusal::INVALID)?,
			None => 20,
		};
		let after = parts.get_param("after").unwrap_or("0");
		let (start, is_passed) = match after.strip_suffix("-passed") {
			Some(start) => (start, true),
			None => (after, false),
		};
		let start = start
			.parse::<usize>()
			.ok()
			.filter(|start| *start <= items.len())
			.ok_or(TwitchRefusal::CURSOR)?;
		let count = items.len();
		if start == Self::PAGE && !is_passed && start < count {
			let cursor = format!("{start}-passed");
			return Ok(json!({
				"data": [], "pagination": { "cursor": cursor },
			}));
		}
		let end = count.min(start + first.min(Self::PAGE));
		let items = items.into_iter().skip(start).take(end - start);
		Ok(json!({
			"data": items.collect::<Vec<_>>(),
			"pagination": match end < count {
				true => json!({ "cursor": end.to_string() }),
				false => json!({}),
			},
		}))
	}

	fn counted(mut page: Json, total: usize) -> Json {
		page["total"] = total.into();
		page
	}
}

impl TwitchState {
	/// Add a stream every week of the next three.
	fn repeat(
		&mut self,
		series: &str,
		start: Timestamp,
		minutes: u64,
		title: &str,
		category: Option<String>,
	) {
		for week in 0..3 {
			let later = week * 7 * 24 * 60 * 60;
			self.segments.push(StoredSegment {
				id: format!("{series}-{week}"),
				series: series.into(),
				start: Timestamp::from_secs(start.secs() + later),
				minutes,
				title: title.into(),
				category: category.clone(),
				is_weekly: true,
				is_canceled: false,
			});
		}
		self.segments.sort_by_key(|segment| segment.start);
	}

	/// Those who mark a room's owner and its moderators.
	fn moderates(room: &str) -> bool {
		[TwitchMock::ME, TwitchMock::ROBIN].contains(&room)
	}

	/// Whose `prefix_id`, `prefix_login` and `prefix_name` it is.
	fn person(&self, prefix: &str, id: &str) -> Json {
		let channel = &self.channels[id];
		json!({
			format!("{prefix}_id"): id,
			format!("{prefix}_login"): channel.login,
			format!("{prefix}_name"): channel.name,
		})
	}

	/// <https://dev.twitch.tv/docs/api/reference/users#get-users>
	fn user(&self, id: &str) -> Json {
		let channel = &self.channels[id];
		json!({
			"id": id,
			"login": channel.login,
			"display_name": channel.name,
			"type": "",
			"broadcaster_type": "",
			"description": "",
			"profile_image_url": "https://static-cdn.jtvnw.net/a.png",
			"offline_image_url": "",
			"view_count": 0,
			"created_at": "2016-12-14T20:32:28Z",
		})
	}

	/// <https://dev.twitch.tv/docs/api/reference/streams#get-streams>
	fn stream(&self, id: &str) -> Option<Json> {
		let channel = &self.channels[id];
		let started = channel.live?;
		let (game_id, game_name) =
			TwitchMock::category(channel.category.unwrap_or_default());
		json!({
			"id": format!("4{id}"),
			"user_id": id,
			"user_login": channel.login,
			"user_name": channel.name,
			"game_id": game_id,
			"game_name": game_name,
			"type": "live",
			"title": channel.title,
			"viewer_count": channel.viewers,
			"started_at": started.format_iso8601_secs(),
			"language": channel.language,
			"thumbnail_url": "https://static-cdn.jtvnw.net/{width}x{height}.jpg",
			"tag_ids": [],
			"tags": match channel.category {
				Some(_) => json!(channel.tags),
				None => Json::Null,
			},
			"is_mature": false,
		})
		.xsome()
	}

	/// The streams of `ids`, the most watched first.
	fn streams<'a>(&self, ids: impl Iterator<Item = &'a String>) -> Vec<Json> {
		let mut streams =
			ids.filter_map(|id| self.stream(id)).collect::<Vec<_>>();
		streams.sort_by_key(|stream| {
			core::cmp::Reverse(stream["viewer_count"].as_u64())
		});
		streams
	}

	/// <https://dev.twitch.tv/docs/api/reference/schedule#get-channel-stream-schedule>
	fn segment(&self, segment: &StoredSegment) -> Json {
		let end = segment.end().format_iso8601_secs();
		let category = segment.category.as_deref().map(TwitchMock::category);
		json!({
			"id": segment.id,
			"start_time": segment.start.format_iso8601_secs(),
			"end_time": end,
			"title": segment.title,
			"canceled_until": segment.is_canceled.then_some(end),
			"category": category.map(|(id, name)| {
				json!({ "id": id, "name": name })
			}),
			"is_recurring": segment.is_weekly,
		})
	}

	fn schedule(&self, segments: Json) -> Json {
		let mut schedule = self.person("broadcaster", TwitchMock::ME);
		schedule["segments"] = segments;
		schedule["vacation"] = match self.vacation {
			Some((start, end)) => json!({
				"start_time": start.format_iso8601_secs(),
				"end_time": end.format_iso8601_secs(),
			}),
			None => Json::Null,
		};
		schedule
	}

	/// What each request answers, its parameters and fields being ones it has.
	fn reply(
		&mut self,
		method: HttpMethod,
		path: &str,
		parts: &RequestParts,
		body: &Json,
	) -> Answer {
		let param = |name: &str| parts.get_param(name);
		let need = |name: &str| param(name).ok_or(TwitchRefusal::INVALID);
		let own = |id: Option<&str>| match id {
			Some(TwitchMock::ME) => Ok(()),
			Some(_) => Err(TwitchRefusal::USER),
			None => Err(TwitchRefusal::INVALID),
		};
		let listed = |items: Vec<Json>| json!({ "data": items });
		match (method, path) {
			(HttpMethod::Get, "users") => {
				let logins = parts
					.get_params("login")
					.into_iter()
					.map(SmolStr::from)
					.collect::<Vec<_>>();
				if logins.len() > 100 {
					return Err(TwitchRefusal::INVALID);
				}
				let users = self
					.channels
					.iter()
					.filter(|(id, channel)| match logins.is_empty() {
						true => id.as_str() == TwitchMock::ME,
						false => {
							logins.contains(&channel.login.as_str().into())
						}
					})
					.map(|(id, _)| self.user(id));
				Ok((200, listed(users.collect())))
			}
			(HttpMethod::Get, "channels") => {
				let id = need("broadcaster_id")?;
				let Some(channel) = self.channels.get(id) else {
					return Ok((200, listed(Vec::new())));
				};
				let (game_id, game_name) =
					TwitchMock::category(channel.category.unwrap_or_default());
				let mut said = self.person("broadcaster", id);
				for (name, value) in [
					("broadcaster_language", json!(channel.language)),
					("game_id", json!(game_id)),
					("game_name", json!(game_name)),
					("title", json!(channel.title)),
					("delay", json!(0)),
					("tags", json!(channel.tags)),
					("content_classification_labels", json!([])),
					("is_branded_content", json!(false)),
				] {
					said[name] = value;
				}
				Ok((200, listed(vec![said])))
			}
			(HttpMethod::Patch, "channels") => {
				own(param("broadcaster_id"))?;
				self.update_channel(body)
			}
			(HttpMethod::Get, "channels/followed") => {
				own(param("user_id"))?;
				let follows = self.follows("broadcaster", &self.following);
				let total = follows.len();
				let page = TwitchMock::page(parts, 100, follows)?;
				Ok((200, TwitchMock::counted(page, total)))
			}
			(HttpMethod::Get, "channels/followers") => {
				let follows = self.follows("user", &self.followers);
				let total = follows.len();
				let page = match Self::moderates(need("broadcaster_id")?) {
					true => TwitchMock::page(parts, 100, follows)?,
					// "only the total follower count will be included"
					false => json!({ "data": [], "pagination": {} }),
				};
				Ok((200, TwitchMock::counted(page, total)))
			}
			(HttpMethod::Get, "streams") => {
				if param("type")
					.is_some_and(|kind| !["all", "live"].contains(&kind))
				{
					return Err(TwitchRefusal::INVALID);
				}
				let ids = parts.get_params("user_id");
				let logins = parts.get_params("user_login");
				let is_any = ids.is_empty() && logins.is_empty();
				let of = self
					.channels
					.iter()
					.filter(|(id, channel)| {
						(is_any
							|| ids.contains(&id.as_str())
							|| logins.contains(&channel.login.as_str()))
							&& param("game_id").is_none_or(|game| {
								channel.category == Some(game)
							}) && param("language")
							.is_none_or(|language| channel.language == language)
					})
					.map(|(id, _)| id);
				let streams = self.streams(of);
				Ok((200, TwitchMock::page(parts, 100, streams)?))
			}
			(HttpMethod::Get, "streams/followed") => {
				own(param("user_id"))?;
				let streams =
					self.streams(self.following.iter().map(|(id, _)| id));
				Ok((200, TwitchMock::page(parts, 100, streams)?))
			}
			(HttpMethod::Get, "streams/markers") => {
				match (param("user_id"), param("video_id")) {
					(Some(_), None) => own(param("user_id"))?,
					(None, Some("video0")) => {}
					(None, Some(_)) => return Err(TwitchRefusal::NOT_FOUND),
					_ => return Err(TwitchRefusal::INVALID),
				}
				if self.markers.is_empty() {
					return Err(TwitchRefusal::NOT_FOUND);
				}
				let mut page =
					TwitchMock::page(parts, 100, self.markers.clone())?;
				let mut marked = self.person("user", TwitchMock::ME);
				marked["videos"] = json!([
					{ "video_id": "video0", "markers": page["data"].take() },
				]);
				page["data"] = json!([marked]);
				Ok((200, page))
			}
			(HttpMethod::Post, "streams/markers") => {
				own(body["user_id"].as_str())?;
				let about = body["description"].as_str().unwrap_or_default();
				if about.chars().count() > 140 {
					return Err(TwitchRefusal::INVALID);
				}
				if self.channels[TwitchMock::ME].live.is_none() {
					return Err(TwitchRefusal::NOT_FOUND);
				}
				self.made += 1;
				let marker = json!({
					"id": format!("marked{}", self.made),
					"created_at": Timestamp::now().format_iso8601_secs(),
					"description": about,
					"position_seconds": 244,
				});
				self.markers.push(marker.clone());
				Ok((200, listed(vec![marker])))
			}
			(HttpMethod::Get, "search/channels") => {
				let query = need("query")?.to_lowercase();
				let is_live = param("live_only") == Some("true");
				let found = self
					.channels
					.iter()
					.filter(|(_, channel)| {
						channel.login.starts_with(&query)
							&& (!is_live || channel.live.is_some())
					})
					.map(|(id, channel)| self.found(id, channel))
					.collect();
				Ok((200, TwitchMock::page(parts, 100, found)?))
			}
			(HttpMethod::Get, "search/categories") => {
				let query = need("query")?.to_lowercase();
				let found = TwitchMock::CATEGORIES
					.iter()
					.filter(|(_, name)| name.to_lowercase().contains(&query))
					.map(|(id, name)| Self::game(id, name))
					.collect();
				Ok((200, TwitchMock::page(parts, 100, found)?))
			}
			(HttpMethod::Get, "games") => {
				let named = need("name")?;
				let found = TwitchMock::CATEGORIES
					.iter()
					.filter(|(_, name)| *name == named)
					.map(|(id, name)| Self::game(id, name))
					.collect();
				Ok((200, listed(found)))
			}
			(HttpMethod::Get, "schedule") => self.read_schedule(parts),
			(HttpMethod::Post, "schedule/segment") => {
				own(param("broadcaster_id"))?;
				self.add_segment(body)
			}
			(HttpMethod::Patch, "schedule/segment") => {
				own(param("broadcaster_id"))?;
				self.update_segment(need("id")?, body)
			}
			(HttpMethod::Delete, "schedule/segment") => {
				own(param("broadcaster_id"))?;
				let index = self.index(need("id")?)?;
				// "Removing a recurring segment removes all of its segments"
				let series = self.segments[index].series.clone();
				self.segments.retain(|segment| segment.series != series);
				Ok((204, Json::Null))
			}
			(HttpMethod::Get, "clips") => {
				if let Some(id) = param("id") {
					let found = self.clips.iter();
					let found = found.filter(|clip| clip["id"] == id);
					return Ok((200, listed(found.cloned().collect())));
				}
				let of = need("broadcaster_id")?;
				let time = |name: &str| match param(name) {
					Some(time) => Timestamp::parse_rfc3339(time)
						.map(Some)
						.ok_or(TwitchRefusal::INVALID),
					None => Ok(None),
				};
				let (since, until) = (time("started_at")?, time("ended_at")?);
				let found = self
					.clips
					.iter()
					.filter(|clip| {
						let made = clip["created_at"].as_str().unwrap();
						let made = Timestamp::parse_rfc3339(made).unwrap();
						clip["broadcaster_id"] == of
							&& since.is_none_or(|since| {
								// "the time window is the start date plus one
								// week"
								let week = Duration::from_secs(7 * 86_400);
								made >= since
									&& made <= until.unwrap_or(since + week)
							})
					})
					.cloned()
					.collect();
				Ok((200, TwitchMock::page(parts, 100, found)?))
			}
			(HttpMethod::Post, "clips") => {
				let of = need("broadcaster_id")?;
				let secs = need("duration")?
					.parse::<f64>()
					.ok()
					.filter(|secs| (5.0..=60.0).contains(secs))
					.ok_or(TwitchRefusal::INVALID)?;
				if self
					.channels
					.get(of)
					.is_none_or(|channel| channel.live.is_none())
				{
					return Err(TwitchRefusal::NOT_FOUND);
				}
				self.made += 1;
				let id = format!("Cut{}", self.made);
				let title = param("title").unwrap_or("Beetmania says hello");
				self.clips.push(TwitchMock::clip(&id, of, title, secs, 0));
				let made = json!({
					"id": id,
					"edit_url": format!("https://www.twitch.tv/beetmania/clip/{id}"),
				});
				Ok((202, listed(vec![made])))
			}
			(HttpMethod::Get, "videos") => self.videos(parts),
			(HttpMethod::Post, "chat/messages") => self.say(body),
			(HttpMethod::Post, "chat/announcements") => {
				own(param("moderator_id"))?;
				if !Self::moderates(need("broadcaster_id")?) {
					return Err(TwitchRefusal::FORBIDDEN);
				}
				let said = body["message"].as_str().unwrap_or_default();
				let color = body["color"].as_str().unwrap_or("primary");
				if said.is_empty()
					|| !["blue", "green", "orange", "purple", "primary"]
						.contains(&color)
				{
					return Err(TwitchRefusal::INVALID);
				}
				self.announced.push(body.clone());
				Ok((204, Json::Null))
			}
			(HttpMethod::Get, "chat/chatters") => {
				own(param("moderator_id"))?;
				let room = need("broadcaster_id")?;
				if !self.channels.contains_key(room) {
					return Err(TwitchRefusal::NOT_FOUND);
				}
				if !Self::moderates(room) {
					return Err(TwitchRefusal::FORBIDDEN);
				}
				let chatters = self
					.channels
					.keys()
					.map(|id| self.person("user", id))
					.collect::<Vec<_>>();
				// "past the end of the list, which can happen if users left"
				if self.has_emptied && param("after").is_some() {
					return Err(TwitchRefusal::CURSOR);
				}
				let total = chatters.len();
				let page = TwitchMock::page(parts, 1000, chatters)?;
				Ok((200, TwitchMock::counted(page, total)))
			}
			(HttpMethod::Delete, "moderation/chat") => {
				own(param("moderator_id"))?;
				if !Self::moderates(need("broadcaster_id")?) {
					return Err(TwitchRefusal::FORBIDDEN);
				}
				// "If you don't specify this parameter, the request removes all
				// messages"
				let message = param("message_id").unwrap_or("*").to_string();
				if !message.starts_with("said") {
					return Err(TwitchRefusal::NOT_FOUND);
				}
				self.deleted.push(message);
				Ok((204, Json::Null))
			}
			(HttpMethod::Post, "eventsub/subscriptions") => {
				self.subscribe(body)
			}
			_ => Err(TwitchRefusal::NOT_FOUND),
		}
	}

	fn game(id: &str, name: &str) -> Json {
		json!({
			"id": id,
			"name": name,
			"box_art_url": "https://static-cdn.jtvnw.net/ttv-boxart/a.jpg",
		})
	}

	/// <https://dev.twitch.tv/docs/api/reference/search#search-channels>
	fn found(&self, id: &str, channel: &StoredChannel) -> Json {
		let (game_id, game_name) =
			TwitchMock::category(channel.category.unwrap_or_default());
		let started = channel.live.map(|live| live.format_iso8601_secs());
		json!({
			"broadcaster_language": channel.language,
			"broadcaster_login": channel.login,
			"display_name": channel.name,
			"game_id": game_id,
			"game_name": game_name,
			"id": id,
			"is_live": channel.live.is_some(),
			"tag_ids": [],
			"tags": channel.tags,
			"thumbnail_url": "https://static-cdn.jtvnw.net/a.png",
			"title": channel.title,
			"started_at": started.unwrap_or_default(),
		})
	}

	fn follows(
		&self,
		prefix: &str,
		follows: &[(String, Timestamp)],
	) -> Vec<Json> {
		follows
			.iter()
			.map(|(id, followed)| {
				let mut follow = self.person(prefix, id);
				follow["followed_at"] = followed.format_iso8601_secs().into();
				follow
			})
			.collect()
	}

	/// <https://dev.twitch.tv/docs/api/reference/channels#modify-channel-information>
	fn update_channel(&mut self, body: &Json) -> Answer {
		let channel = self.channels.get_mut(TwitchMock::ME).unwrap();
		let fields = body.as_object().ok_or(TwitchRefusal::INVALID)?;
		// "All fields are optional, but you must specify at least one field"
		if fields.is_empty() {
			return Err(TwitchRefusal::INVALID);
		}
		if let Some(title) = fields.get("title") {
			let title = title
				.as_str()
				// "You may not set this field to an empty string"
				.filter(|title| (1..=140).contains(&title.chars().count()))
				.ok_or(TwitchRefusal::INVALID)?;
			channel.title = title.into();
		}
		if let Some(game) = fields.get("game_id") {
			let game = game.as_str().ok_or(TwitchRefusal::INVALID)?;
			channel.category = match game {
				"" | "0" => None,
				game => TwitchMock::CATEGORIES
					.iter()
					.map(|(id, _)| *id)
					.find(|id| *id == game)
					.ok_or(TwitchRefusal::INVALID)?
					.xsome(),
			};
		}
		if let Some(language) = fields.get("broadcaster_language") {
			channel.language =
				language.as_str().ok_or(TwitchRefusal::INVALID)?.into();
		}
		if let Some(tags) = fields.get("tags") {
			let tags = serde_json::from_value::<Vec<String>>(tags.clone())
				.map_err(|_| TwitchRefusal::INVALID)?;
			let is_tag = |tag: &String| {
				(1..=25).contains(&tag.chars().count())
					&& tag.chars().all(char::is_alphanumeric)
			};
			if tags.len() > 10 || !tags.iter().all(is_tag) {
				return Err(TwitchRefusal::INVALID);
			}
			channel.tags = tags;
		}
		Ok((204, Json::Null))
	}

	fn index(&self, id: &str) -> Result<usize, TwitchRefusal> {
		self.segments
			.iter()
			.position(|segment| segment.id == id)
			.ok_or(TwitchRefusal::NOT_FOUND)
	}

	fn read_schedule(&self, parts: &RequestParts) -> Answer {
		let of = parts
			.get_param("broadcaster_id")
			.ok_or(TwitchRefusal::INVALID)?;
		// "The broadcaster has not created a streaming schedule"
		if of != TwitchMock::ME || self.segments.is_empty() {
			return Err(TwitchRefusal::NOT_FOUND);
		}
		let since = match parts.get_param("start_time") {
			Some(since) => {
				Timestamp::parse_rfc3339(since).ok_or(TwitchRefusal::INVALID)?
			}
			None => Timestamp::now(),
		};
		let ids = parts.get_params("id");
		let segments = self
			.segments
			.iter()
			.filter(|segment| match ids.is_empty() {
				// "segments that end after this time, including a segment
				// that's in progress"
				true => segment.end() > since,
				false => ids.contains(&segment.id.as_str()),
			})
			.map(|segment| self.segment(segment))
			.collect();
		let mut page = TwitchMock::page(parts, 25, segments)?;
		// `null` rather than nothing, as is assumed of ids that name none
		let segments = match page["data"].take() {
			Json::Array(segments) if segments.is_empty() && !ids.is_empty() => {
				Json::Null
			}
			segments => segments,
		};
		page["data"] = self.schedule(segments);
		Ok((200, page))
	}

	/// What a body has of a segment, held to what each field takes.
	fn segment_fields(
		&self,
		body: &Json,
		segment: &mut StoredSegment,
	) -> Result<(), TwitchRefusal> {
		if let Some(start) = body.get("start_time") {
			segment.start = start
				.as_str()
				.and_then(Timestamp::parse_rfc3339)
				.filter(|start| *start > Timestamp::now())
				.ok_or(TwitchRefusal::INVALID)?;
		}
		if let Some(zone) = body.get("timezone")
			&& !zone.as_str().is_some_and(|zone| zone.contains('/'))
		{
			return Err(TwitchRefusal::INVALID);
		}
		if let Some(minutes) = body.get("duration") {
			segment.minutes = minutes
				.as_u64()
				.filter(|minutes| (30..=1380).contains(minutes))
				.ok_or(TwitchRefusal::INVALID)?;
		}
		if let Some(title) = body.get("title") {
			segment.title = title
				.as_str()
				.filter(|title| title.chars().count() <= 140)
				.ok_or(TwitchRefusal::INVALID)?
				.into();
		}
		if let Some(category) = body.get("category_id") {
			segment.category = match category.as_str() {
				Some("") => None,
				Some(id) if !TwitchMock::category(id).0.is_empty() => {
					Some(id.into())
				}
				_ => return Err(TwitchRefusal::INVALID),
			};
		}
		Ok(())
	}

	/// <https://dev.twitch.tv/docs/api/reference/schedule#create-channel-stream-schedule-segment>
	fn add_segment(&mut self, body: &Json) -> Answer {
		if ["start_time", "timezone", "duration"]
			.iter()
			.any(|name| body.get(name).is_none())
		{
			return Err(TwitchRefusal::INVALID);
		}
		self.made += 1;
		let series = format!("made{}", self.made);
		let is_weekly = body["is_recurring"].as_bool().unwrap_or(false);
		let mut segment = StoredSegment {
			id: series.clone(),
			series: series.clone(),
			start: Timestamp::now(),
			minutes: 0,
			title: String::new(),
			category: None,
			is_weekly,
			is_canceled: false,
		};
		self.segment_fields(body, &mut segment)?;
		// "Segments start on the first weekday on or after today's date"
		// (https://dev.twitch.tv/docs/api/schedule)
		if is_weekly {
			let start = segment.start.secs();
			let week = 7 * 24 * 60 * 60;
			let weeks = (start - Timestamp::now().secs()) / week;
			segment.start = Timestamp::from_secs(start - weeks * week);
		}
		match is_weekly {
			true => self.repeat(
				&series,
				segment.start,
				segment.minutes,
				&segment.title,
				segment.category,
			),
			false if self.is_unaffiliated => {
				return Err(TwitchRefusal::FORBIDDEN);
			}
			false => self.segments.push(segment),
		}
		let made = self
			.segments
			.iter()
			.find(|segment| segment.series == series)
			.map(|segment| self.segment(segment));
		Ok((200, json!({ "data": self.schedule(json!([made])) })))
	}

	/// <https://dev.twitch.tv/docs/api/reference/schedule#update-channel-stream-schedule-segment>
	fn update_segment(&mut self, id: &str, body: &Json) -> Answer {
		if body.as_object().is_none_or(|body| body.is_empty()) {
			return Err(TwitchRefusal::INVALID);
		}
		let index = self.index(id)?;
		let mut changed = self.segments[index].clone();
		if changed.is_weekly && body.get("start_time").is_some() {
			return Err(TwitchRefusal::INVALID);
		}
		self.segment_fields(body, &mut changed)?;
		// "changes all segments in the recurring schedule"
		for segment in &mut self.segments {
			if segment.id == id {
				*segment = changed.clone();
			} else if segment.series == changed.series {
				segment.title = changed.title.clone();
				segment.category = changed.category.clone();
				segment.minutes = changed.minutes;
			}
		}
		let mut answered = index;
		if let Some(is_canceled) = body["is_canceled"].as_bool() {
			// "cancels the first segment after the current UTC date and time
			// and not the specified segment"
			let now = Timestamp::now();
			answered = self
				.segments
				.iter()
				.position(|segment| {
					segment.series == changed.series && segment.start > now
				})
				.ok_or(TwitchRefusal::INVALID)?;
			self.segments[answered].is_canceled = is_canceled;
		}
		let segment = self.segment(&self.segments[answered]);
		Ok((200, json!({ "data": self.schedule(json!([segment])) })))
	}

	/// <https://dev.twitch.tv/docs/api/reference/videos#get-videos>
	fn videos(&self, parts: &RequestParts) -> Answer {
		let of = parts.get_param("user_id").ok_or(TwitchRefusal::INVALID)?;
		let kind = parts.get_param("type").unwrap_or("all");
		if !["all", "archive", "highlight", "upload"].contains(&kind)
			|| parts.get_param("sort").is_some_and(|sort| {
				!["time", "trending", "views"].contains(&sort)
			}) {
			return Err(TwitchRefusal::INVALID);
		}
		let kinds = ["archive", "upload", "highlight", "archive", "hologram"];
		let videos = kinds
			.iter()
			.enumerate()
			.filter(|(_, held)| {
				of == TwitchMock::ME && ["all", *held].contains(&kind)
			})
			.map(|(index, kind)| {
				let mut video = self.person("user", TwitchMock::ME);
				for (name, value) in [
					("id", json!(format!("video{index}"))),
					("stream_id", Json::Null),
					("title", json!("Allotment, live")),
					("description", json!("")),
					("created_at", json!("2026-12-20T09:00:00Z")),
					("published_at", Json::Null),
					("url", json!("https://www.twitch.tv/videos/335921245")),
					("thumbnail_url", json!("")),
					("viewable", json!("public")),
					("view_count", json!(4)),
					("language", json!("en")),
					("type", json!(kind)),
					("duration", json!("3m21s")),
					("muted_segments", Json::Null),
				] {
					video[name] = value;
				}
				video
			})
			.collect::<Vec<_>>();
		let count = videos.len();
		let mut page = TwitchMock::page(parts, 100, videos)?;
		// "The last page of results may still include a cursor; the page after
		// it is empty"
		let is_last = page["pagination"].get("cursor").is_none();
		if is_last && page["data"].as_array().is_some_and(|it| !it.is_empty()) {
			page["pagination"] = json!({ "cursor": count.to_string() });
		}
		Ok((200, page))
	}

	/// <https://dev.twitch.tv/docs/api/reference/chat#send-chat-message>
	fn say(&mut self, body: &Json) -> Answer {
		if body["sender_id"] != TwitchMock::ME {
			return Err(TwitchRefusal::USER);
		}
		let message = body["message"].as_str().unwrap_or_default();
		if message.is_empty() {
			return Err(TwitchRefusal::INVALID);
		}
		if message.chars().count() > 500 {
			return Err(TwitchRefusal(422, "The message is too large."));
		}
		if body.get("reply_parent_message_id").is_some_and(|id| {
			!id.as_str().is_some_and(|id| id.starts_with("said"))
		}) {
			return Err(TwitchRefusal::INVALID);
		}
		let room = body["broadcaster_id"]
			.as_str()
			.ok_or(TwitchRefusal::INVALID)?;
		let code = match self.channels.contains_key(room) {
			true => self.drop.take(),
			false => Some("channel_suspended"),
		};
		if let Some(code) = code {
			return Ok((200, TwitchMock::dropped(code)));
		}
		self.said.push((room.to_string(), body.clone()));
		Ok((
			200,
			json!({ "data": [{
				"message_id": format!("said{}", self.said.len()),
				"is_sent": true,
				"drop_reason": null,
			}]}),
		))
	}

	/// <https://dev.twitch.tv/docs/api/reference/eventsub#create-eventsub-subscription>
	fn subscribe(&mut self, body: &Json) -> Answer {
		let text = |value: &Json| value.as_str().map(str::to_string);
		let condition = &body["condition"];
		let (Some(kind), Some(room), Some(session)) = (
			text(&body["type"]),
			text(&condition["broadcaster_user_id"]),
			text(&body["transport"]["session_id"]),
		) else {
			return Err(TwitchRefusal::INVALID);
		};
		if body["version"] != "1" || body["transport"]["method"] != "websocket"
		{
			return Err(TwitchRefusal::INVALID);
		}
		if condition["user_id"] != TwitchMock::ME || self.banned.contains(&room)
		{
			return Err(TwitchRefusal::FORBIDDEN);
		}
		let made = (session, kind, room);
		if self.subscriptions.contains(&made) {
			return Err(TwitchRefusal(409, "subscription already exists"));
		}
		let id = format!("sub{}", self.subscriptions.len());
		self.subscriptions.push(made);
		Ok((
			202,
			json!({
				"data": [{
					"id": id,
					"status": "enabled",
					"type": body["type"],
					"version": "1",
					"condition": condition,
					"created_at": "2026-12-25T00:00:00Z",
					"transport": body["transport"],
					"cost": 0,
				}],
				"total": self.subscriptions.len(),
				"total_cost": 0,
				"max_total_cost": 10,
			}),
		))
	}
}

impl TwitchMock {
	fn dropped(code: &str) -> Json {
		json!({ "data": [{
			"message_id": "",
			"is_sent": false,
			"drop_reason": {
				"code": code, "message": "Your message was not sent.",
			},
		}]})
	}

	/// Whether `parts` has nothing but what its request lists.
	fn is_known(parts: &RequestParts, path: &str, body: &Json) -> bool {
		let Some(params) = Self::params(*parts.method(), path) else {
			return false;
		};
		let fields = Self::fields(path);
		parts
			.url()
			.params()
			.iter()
			.all(|entry| params.contains(&entry.key.as_str()))
			&& body.as_object().is_none_or(|body| {
				body.keys().all(|name| fields.contains(&name.as_str()))
			})
	}
}

impl VendorMock for TwitchMock {
	fn install(&self, app: &mut App) { app.add_plugins(TwitchPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let is_known = parts
				.headers
				.first_raw("authorization")
				.and_then(|sent| sent.strip_prefix("Bearer "))
				.is_some_and(|sent| sent.contains(MockTransport::CREDENTIAL))
				&& !this.state().is_revoked;
			let path = parts.path_string();
			let path = path.trim_start_matches('/');
			// https://dev.twitch.tv/docs/authentication/validate-tokens
			if path == "oauth2/validate" {
				this.state().validated += 1;
				if !is_known {
					return Response::with_json(&json!({
						"status": 401, "message": "invalid access token",
					}))?
					.with_status(StatusCode::UNAUTHORIZED)
					.xok();
				}
				return Response::with_json(&json!({
					"client_id": Self::CLIENT_ID,
					"login": Self::LOGIN,
					"scopes": ["user:read:chat"],
					"user_id": Self::ME,
					"expires_in": 5_520_838,
				}));
			}
			let client_id = parts.headers.first_raw("client-id");
			if !is_known || client_id != Some(Self::CLIENT_ID) {
				return TwitchRefusal::TOKEN.respond().xok();
			}
			let Some(path) = path.strip_prefix("helix/") else {
				return TwitchRefusal::NOT_FOUND.respond().xok();
			};
			let body = body.into_bytes().await?;
			let body = match body.is_empty() {
				true => Json::Null,
				false => serde_json::from_slice::<Json>(&body)?,
			};
			if !Self::is_known(&parts, path, &body) {
				return TwitchRefusal::INVALID.respond().xok();
			}
			match this.state().reply(*parts.method(), path, &parts, &body) {
				Ok((status, Json::Null)) => {
					Response::from_status(StatusCode::new(status)).xok()
				}
				Ok((status, body)) => Response::with_json(&body)?
					.with_status(StatusCode::new(status))
					.xok(),
				Err(refusal) => refusal.respond().xok(),
			}
		})
	}

	/// By the [guide](https://dev.twitch.tv/docs/api/guide) and the codes each
	/// request lists.
	fn refuse(
		&self,
		request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		match refusal {
			// told as any token refused, which the reader says
			MockRefusal::RefusedScope => return None,
			MockRefusal::LapsedToken => TwitchRefusal::TOKEN.respond(),
			MockRefusal::Forbidden => TwitchRefusal::FORBIDDEN.respond(),
			MockRefusal::Throttled { wait } => {
				let reset = Timestamp::now() + wait;
				TwitchRefusal(429, "Too many requests")
					.respond()
					.with_header("ratelimit-limit", "800")
					.with_header("ratelimit-remaining", "0")
					.with_header("ratelimit-reset", &reset.secs().to_string())
			}
			// it counts by the minute alone
			MockRefusal::QuotaSpent => return None,
			// a room that is not there is told of in a `200`
			MockRefusal::NotFound
				if request.path_string().ends_with("chat/messages") =>
			{
				Response::with_json(&Self::dropped("channel_suspended"))
					.unwrap()
			}
			MockRefusal::NotFound => TwitchRefusal::NOT_FOUND.respond(),
			// a request with no cursor has none to refuse
			MockRefusal::CursorExpired => {
				request.get_param("after")?;
				TwitchRefusal::CURSOR.respond()
			}
			MockRefusal::Unavailable => {
				TwitchRefusal(503, "Service Unavailable").respond()
			}
		}
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		let MockEvent::Arrives { resource } = event else {
			return;
		};
		let mut state = self.state();
		state.made += 1;
		let id = format!("9{:03}", state.made);
		let login = format!("arrived{}", state.made);
		let now = Timestamp::now();
		state.channels.insert(id.clone(), StoredChannel {
			name: login.clone(),
			login,
			title: "Just now".into(),
			category: None,
			tags: Vec::new(),
			language: "en".into(),
			live: Some(now),
			viewers: 1,
		});
		match resource.as_str() {
			TwitchClient::LIVE => state.following.insert(0, (id, now)),
			_ => state.followers.insert(0, (id, now)),
		}
	}
}

/// Every verb of its own, and a room beside the user's own.
const VERBS: &str = r#"chats=["@Robin_Reed"] verbs=["twitch", "vendor-threads",
	"vendor-threads/send", "twitch/update-channel", "twitch/create-clip",
	"twitch/mark-stream", "twitch/schedule-stream", "twitch/reschedule-stream",
	"twitch/cancel-stream", "twitch/unschedule-stream", "twitch/announce",
	"twitch/delete-message"]"#;

/// Run `test` with the user signed in and their tag declaring `tag` too.
pub(crate) async fn with_scene<Fut>(
	mock: &TwitchMock,
	tag: &str,
	test: impl 'static + FnOnce(MockScene) -> Fut,
) where
	Fut: 'static + Future<Output = Result>,
{
	let scene = format!(
		r#"
<TwitchAccount bx:ref="stage" name="stage"
	client_id="AppClientId" secret="STAGE_TWITCH"/>
<Router>
	<Twitch account=$entity:stage {tag}/>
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

fn login(text: &str) -> TwitchLogin { TwitchLogin::parse(text).unwrap() }

#[beet::test(timeout_ms = 60_000)]
async fn its_threads_conform() {
	with_scene(&TwitchMock::new(), VERBS, |scene| async move {
		let thread = |id: &str| VendorThreadId::parse(id).unwrap();
		let actor = |id: &str| VendorActor::id("twitch", id).unwrap();
		let ids = VendorThreadMockIds {
			thread: thread(TwitchMock::ME),
			posts: vec![VendorPostId::parse("said0").unwrap()],
			file: None,
			threads: vec![thread(TwitchMock::ME), thread(TwitchMock::ROBIN)],
			actors: ["1337", "7734", "7735", "7736", "8000", "8001", "8002"]
				.map(actor)
				.to_vec(),
			person: actor(TwitchMock::BILLY),
		};
		VendorThreads::run(
			scene.handle::<VendorThreads>().await?,
			scene.mock.clone(),
			ids,
		)
		.await
	})
	.await;
}

/// Each kind of answer in every way it may be refused, and what is not there.
#[beet::test(timeout_ms = 60_000)]
async fn reads_conform() {
	with_scene(&TwitchMock::new(), "", |scene| async move {
		let checks = ContractChecks::new(&scene.mock);
		let twitch = scene.own::<TwitchClient>().await?;
		let client = &twitch;
		checks
			.read("live", || {
				let client = client.clone();
				Box::pin(async move { client.live(None).await })
			})
			.await?;
		checks
			.read("schedule", || {
				let client = client.clone();
				Box::pin(async move { client.schedule(None, None, None).await })
			})
			.await?;
		checks
			.missing_parent("markers", || {
				let client = client.clone();
				Box::pin(
					async move { client.markers(Some("video0"), None).await },
				)
			})
			.await?;
		checks
			.missing_parent("a stream to come", || {
				let client = client.clone();
				Box::pin(async move { client.segment("alone").await })
			})
			.await?;
		// 2. nobody, and nothing
		client.channel(Some(&login("nobody"))).await?.xpect_none();
		client.clip("NoClip").await?.xpect_none();
		for err in [
			client
				.schedule(Some(&login("nobody")), None, None)
				.await
				.unwrap_err(),
			client.segment("nothing").await.unwrap_err(),
			client.category("Nothing").await.unwrap_err(),
		] {
			TwitchClient::kind(&err).xpect_eq(Some(ApiFailureKind::NotFound));
		}
		// 3. a channel that has none of them, and says so with a `404`
		client
			.schedule(Some(&login("quiet")), None, None)
			.await?
			.items
			.len()
			.xpect_eq(0);
		// 4. who follows a channel that is not the user's to look after
		client
			.followers(Some(&login("quiet")), None)
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("moderators alone");
		OK
	})
	.await;
}

/// Every page of each listing, one of nothing among them.
#[beet::test(timeout_ms = 60_000)]
async fn lists_to_the_end() {
	with_scene(&TwitchMock::new(), "", |scene| async move {
		let checks = ContractChecks::new(&scene.mock);
		let twitch = scene.own::<TwitchClient>().await?;
		let client = &twitch;
		macro_rules! listed {
			($page:ident => $ask:expr) => {
				checks
					.pages(stringify!($ask), |$page| {
						let client = client.clone();
						Box::pin(async move { $ask(&client, $page).await })
					})
					.await?
			};
		}
		let live = listed!(page => async |it: &TwitchClient, page| {
			it.live(page).await
		});
		live[0].channel.login.as_str().xpect_eq("robin_reed");
		live[0]
			.category
			.as_ref()
			.unwrap()
			.name
			.as_str()
			.xpect_eq("Pond Life");
		live.len().xpect_eq(5);
		// of no category and no tags
		let billy = &live[1];
		billy.category.clone().xpect_none();
		billy.tags.len().xpect_eq(0);
		listed!(page => async |it: &TwitchClient, page| {
			it.following(page).await
		})
		.len()
		.xpect_eq(5);
		listed!(page => async |it: &TwitchClient, page| {
			it.followers(None, page).await
		})[0]
			.user
			.login
			.as_str()
			.xpect_eq("robin_reed");
		let filter = TwitchStreamFilter {
			category: Some("Pond Life".into()),
			language: Some("en".into()),
			..default()
		};
		let streams = checks
			.listing("streams", |page| {
				let (client, filter) = (client.clone(), filter.clone());
				Box::pin(async move { client.streams(&filter, page).await })
			})
			.await?;
		streams.len().xpect_eq(4);
		// what recurs is there every week
		let segments = listed!(page => async |it: &TwitchClient, page| {
			it.schedule(None, None, page).await
		});
		segments
			.iter()
			.map(|segment| (segment.id.as_str(), segment.is_weekly))
			.collect::<Vec<_>>()
			.xpect_eq(vec![
				("alone", false),
				("weekly-0", true),
				("weekly-1", true),
				("weekly-2", true),
			]);
		// the last page of these names another, of nothing
		let videos = listed!(page => async |it: &TwitchClient, page| {
			it.videos(None, None, page).await
		});
		videos.len().xpect_eq(5);
		videos[4].kind.as_str().xpect_eq("hologram");
		let clips = listed!(page => async |it: &TwitchClient, page| {
			it.clips(None, None, page).await
		});
		clips.len().xpect_eq(5);
		listed!(page => async |it: &TwitchClient, page| {
			it.markers(None, page).await
		})
		.len()
		.xpect_eq(5);
		checks
			.listing("categories", |page| {
				let client = client.clone();
				Box::pin(async move { client.categories("pond", page).await })
			})
			.await?
			.len()
			.xpect_eq(4);
		checks
			.listing("search", |page| {
				let client = client.clone();
				Box::pin(
					async move { client.search("viewer", true, page).await },
				)
			})
			.await?
			.len()
			.xpect_eq(3);
		OK
	})
	.await;
}

/// What starts while the channel is away stays on its schedule, and says so.
#[beet::test]
async fn says_who_is_on_vacation() {
	let mock = TwitchMock::new();
	let twitch = mock.clone();
	with_scene(&mock, "", |scene| async move {
		let client = scene.own::<TwitchClient>().await?;
		let found = client.schedule(None, None, None).await?.items;
		found
			.iter()
			.all(|segment| !segment.in_vacation)
			.xpect_true();
		let first = client.segment("weekly-0").await?.start;
		let day = Duration::from_secs(24 * 60 * 60);
		twitch.state().vacation = Some((first, first + day));
		client.segment("weekly-0").await?.in_vacation.xpect_true();
		client.segment("weekly-1").await?.in_vacation.xpect_false();
		OK
	})
	.await;
}

/// A page past the end of a chat that emptied is the last, not an error.
#[beet::test]
async fn ends_where_a_chat_emptied() {
	let mock = TwitchMock::new();
	let twitch = mock.clone();
	with_scene(&mock, "", |scene| async move {
		let threads = scene.handle::<VendorThreads>().await?;
		let room = VendorThreadId::parse(TwitchMock::ME)?;
		let first = threads.actors(room.clone(), None).await?;
		twitch.state().has_emptied = true;
		let rest = threads.actors(room, first.next).await?;
		rest.items.len().xpect_eq(0);
		rest.next.xpect_none();
		OK
	})
	.await;
}

/// An act of a token happens once, and one whose answer is lost says so.
#[beet::test(timeout_ms = 60_000)]
async fn acts_conform() {
	let mock = TwitchMock::new();
	let twitch = mock.clone();
	with_scene(&mock, "", |scene| async move {
		let checks = ContractChecks::new(&scene.mock);
		let client = scene.own::<TwitchClient>().await?;
		let receipts =
			CallReceipts::new(scene.tables().await?, Twitch::ID, "stage");
		let (client, receipts, twitch) = (&client, &receipts, &twitch);
		let told = |count: usize| -> Reply<usize> {
			Box::pin(async move { count.xok() })
		};
		// 1. by token
		let title = |act: usize| format!("made {act}");
		checks
			.act(
				"clip",
				false,
				|act, token| {
					let cut = TwitchClipCut {
						channel: None,
						title: Some(title(act)),
						length: TwitchClipCut::LENGTH,
					};
					client.create_clip(receipts, cut, token)
				},
				|act| {
					let state = twitch.state();
					let clips = state.clips.iter();
					told(
						clips
							.filter(|clip| clip["title"] == title(act))
							.count(),
					)
				},
			)
			.await?;
		checks
			.act(
				"mark",
				false,
				|act, token| client.mark_stream(receipts, title(act), token),
				|act| {
					let state = twitch.state();
					let markers = state.markers.iter();
					told(
						markers
							.filter(|held| held["description"] == title(act))
							.count(),
					)
				},
			)
			.await?;
		checks
			.act(
				"announce",
				false,
				|act, token| {
					let announcement = TwitchAnnouncement {
						channel: None,
						message: title(act),
						color: default(),
					};
					client.announce(receipts, announcement, token)
				},
				|act| {
					let state = twitch.state();
					let announced = state.announced.iter();
					told(
						announced
							.filter(|held| held["message"] == title(act))
							.count(),
					)
				},
			)
			.await?;
		let segment = |act: usize| TwitchNewSegment {
			title: title(act),
			start: Timestamp::now() + Duration::from_secs(60 * 60),
			zone: TimeZoneId::parse("Australia/Sydney").unwrap(),
			length: Duration::from_secs(60 * 60),
			is_weekly: false,
			category: None,
		};
		let scheduled = |act: usize| {
			let state = twitch.state();
			let segments = state.segments.iter();
			segments.filter(|held| held.title == title(act)).count()
		};
		checks
			.act(
				"schedule",
				false,
				|act, token| {
					// the receipt is of the same start, asked again
					let mut segment = segment(act);
					segment.start = Timestamp::from_secs(
						Timestamp::now().secs() / 86_400 * 86_400 + 9 * 86_400,
					);
					client.schedule_stream(receipts, segment, token)
				},
				|act| told(scheduled(act)),
			)
			.await?;
		// 2. what is never sent twice
		checks
			.spoiled(
				"delete a message",
				false,
				|act, _| {
					let client = client.clone();
					Box::pin(async move {
						client.delete_message(None, &format!("said{act}")).await
					})
				},
				|act| {
					let state = twitch.state();
					let deleted = state.deleted.iter();
					told(
						deleted
							.filter(|id| **id == format!("said{act}"))
							.count(),
					)
				},
			)
			.await?;
		// 3. what ends the same however often it is asked
		checks
			.settles(
				"update a channel",
				|_| Box::pin(async { OK }),
				|act| {
					let client = client.clone();
					let update = TwitchChannelUpdate {
						title: Some(title(act)),
						..default()
					};
					Box::pin(async move { client.update_channel(update).await })
				},
				|act| {
					let state = twitch.state();
					let is_so =
						state.channels[TwitchMock::ME].title == title(act);
					Box::pin(async move { is_so.xok() })
				},
			)
			.await?;
		let ready = |act: usize| -> Reply {
			let twitch = twitch.clone();
			Box::pin(async move {
				let mut state = twitch.state();
				let mut segment = state.segments[0].clone();
				segment.id = title(act);
				segment.series = title(act);
				state.segments.push(segment);
				OK
			})
		};
		let held = |act: usize| {
			let state = twitch.state();
			let held = state.segments.iter();
			held.clone().find(|held| held.id == title(act)).cloned()
		};
		checks
			.settles(
				"cancel a stream",
				ready,
				|act| {
					let client = client.clone();
					Box::pin(
						async move { client.cancel_stream(&title(act)).await },
					)
				},
				|act| {
					let held = held(act);
					Box::pin(async move { held.unwrap().is_canceled.xok() })
				},
			)
			.await?;
		checks
			.settles(
				"unschedule a stream",
				ready,
				|act| {
					let client = client.clone();
					Box::pin(async move {
						client.unschedule_stream(&title(act)).await
					})
				},
				|act| {
					let is_gone = held(act).is_none();
					Box::pin(async move { is_gone.xok() })
				},
			)
			.await?;
		OK
	})
	.await;
}

#[beet::test(timeout_ms = 60_000)]
async fn its_feeds_conform() {
	let watch = r#"watch=["live", "followers"]"#;
	with_scene(&TwitchMock::new(), watch, |scene| async move {
		for resource in ["live", "followers"] {
			let feed = scene.feed(resource).await?;
			ChangeChecks::new(&scene.mock).feed(&feed).await?;
		}
		OK
	})
	.await;
}

/// Whoever followed is asked after no further back than the last look.
#[beet::test]
async fn stops_at_the_last_look() {
	let watch = r#"watch=["followers"]"#;
	with_scene(&TwitchMock::new(), watch, |scene| async move {
		let feed = scene.feed("followers").await?;
		feed.pass().await?;
		scene.mock.happen(MockEvent::Arrives {
			resource: "followers".into(),
		});
		let asked = |scene: &MockScene| {
			let calls = scene.mock.calls();
			calls
				.iter()
				.filter(|call| call.path.contains("followers"))
				.count()
		};
		let before = asked(&scene);
		feed.pass().await?.landed.xpect_eq(1);
		(asked(&scene) - before).xpect_eq(1);
		OK
	})
	.await;
}

/// A token is validated on the first call, an hour after, and stops nothing
/// while Twitch is down.
#[beet::test]
async fn validates_by_the_hour() {
	let mock = TwitchMock::new();
	let twitch = mock.clone();
	with_scene(&mock, "", |scene| async move {
		let client = scene.own::<TwitchClient>().await?;
		client.me().await?.id.as_str().xpect_eq(TwitchMock::ME);
		client
			.me()
			.await?
			.login
			.as_str()
			.xpect_eq(TwitchMock::LOGIN);
		client.category("Pond Life").await?;
		twitch.state().validated.xpect_eq(1);
		client.expire();
		client.category("Pond Life").await?;
		twitch.state().validated.xpect_eq(2);
		// one that is revoked ends it, though asked for what needs no scope
		client.expire();
		twitch.state().is_revoked = true;
		let err = client.category("Pond Life").await.unwrap_err();
		TwitchClient::kind(&err).xpect_eq(Some(ApiFailureKind::Unauthorized));
		OK
	})
	.await;
}

/// Why a message was dropped is its error, by its code.
#[beet::test]
async fn says_why_it_was_dropped() {
	let mock = TwitchMock::new();
	let twitch = mock.clone();
	with_scene(&mock, VERBS, |scene| async move {
		let threads = scene.handle::<VendorThreads>().await?;
		let send = || {
			threads.send(
				VendorThreadId::parse(TwitchMock::ROBIN).unwrap(),
				vec!["Hello".into()],
				None,
				CallToken::mint(),
			)
		};
		for (code, kind) in [
			("followers_only_mode", ApiFailureKind::Forbidden),
			("automod_held", ApiFailureKind::OutcomeUnknown),
			("slow_mode", ApiFailureKind::Throttled),
		] {
			twitch.state().drop = Some(code);
			let err = send().await.unwrap_err();
			let failure = &err.downcast_ref::<ApiError>().unwrap().failure;
			failure.kind.xpect_eq(kind);
			failure.code.as_str().xpect_eq(code);
		}
		send().await?.len().xpect_eq(1);
		twitch.state().said.len().xpect_eq(1);
		OK
	})
	.await;
}

/// Each verb, as a command asks it.
#[beet::test(timeout_ms = 60_000)]
async fn answers_each_verb() {
	let mock = TwitchMock::new();
	let twitch = mock.clone();
	with_scene(&mock, VERBS, |scene| async move {
		// 1. what there is
		let channel = ask(&scene, "twitch/channel").await?;
		channel["channel"]["login"].xpect_eq(json!("beetmania"));
		channel["stream"]["viewers"].xpect_eq(json!(12));
		channel["category"]["name"].xpect_eq(json!("Science & Technology"));
		let quiet = ask(&scene, "twitch/channel?channel=quiet").await?;
		quiet["stream"].xpect_eq(Json::Null);
		quiet["category"].xpect_eq(Json::Null);
		ask(&scene, "twitch/channel?channel=nobody")
			.await?
			.xpect_eq(Json::Null);
		let streams = "twitch/streams?channel=billy&channel=quiet";
		let streams = ask(&scene, streams).await?;
		streams["items"].as_array().unwrap().len().xpect_eq(1);
		let found = ask(&scene, "twitch/search?query=qui").await?;
		found["items"][0]["is_live"].xpect_eq(json!(false));
		found["items"][0]
			.get("started")
			.is_none_or(Json::is_null)
			.xpect_true();
		let videos = ask(&scene, "twitch/videos?kind=archive").await?;
		videos["items"].as_array().unwrap().len().xpect_eq(2);
		// a week after the first where the last is not said, and so it is said
		let clips = ask(&scene, "twitch/clips?since=2026-01-01").await?;
		clips["items"].as_array().unwrap().len().xpect_eq(2);
		for read in [
			"live",
			"following",
			"followers",
			"categories?query=pond",
			"schedule?channel=quiet",
			"markers?video=video0",
			"clip?clip=Clip1",
		] {
			ask(&scene, &format!("twitch/{read}")).await?;
		}

		// 2. the user's own channel
		let changed = ask(
			&scene,
			"twitch/update-channel?title=Digging&category=The%20Pond\
			 &language=de&tag=Allotment&tag=Digging",
		)
		.await?;
		changed["title"].xpect_eq(json!("Digging"));
		changed["category"]["id"].xpect_eq(json!("33216"));
		changed["tags"].xpect_eq(json!(["Allotment", "Digging"]));
		let changed =
			ask(&scene, "twitch/update-channel?untag&category=").await?;
		changed["title"].xpect_eq(json!("Digging"));
		changed["tags"].xpect_eq(json!([]));
		changed["category"].xpect_eq(Json::Null);

		// 3. a clip, and once more by its token
		let clip = "twitch/create-clip?title=Splash&length=12s&token=a";
		let clip = ask(&scene, clip).await?;
		let again = "twitch/create-clip?title=Splash&length=12s&token=a";
		ask(&scene, again).await?.xpect_eq(clip.clone());
		let id = clip["id"].as_str().unwrap();
		let made = ask(&scene, &format!("twitch/clip?clip={id}")).await?;
		made["seconds"].xpect_eq(json!(12.0));
		made["creator"].xpect_eq(json!("Robin_Reed"));
		let marker = "twitch/mark-stream?about=Splash&token=b";
		let marked = ask(&scene, marker).await?;
		marked["seconds"].xpect_eq(json!(244));
		ask(&scene, marker).await?.xpect_eq(marked);

		// 4. a chat
		ask(
			&scene,
			"twitch/announce?message=Hello&channel=robin_reed&color=green",
		)
		.await?;
		twitch.state().announced[0]["color"].xpect_eq(json!("green"));
		ask(&scene, "twitch/delete-message?message=said4").await?;
		twitch
			.state()
			.deleted
			.clone()
			.xpect_eq(vec!["said4".to_string()]);
		OK
	})
	.await;
}

/// A stream to come, by itself and every week.
#[beet::test]
async fn schedules() {
	let mock = TwitchMock::new();
	let twitch = mock.clone();
	with_scene(&mock, VERBS, |scene| async move {
		// 1. every week unless it is said
		let made = ask(
			&scene,
			"twitch/schedule-stream?title=Harvest&length=2h\
			 &start=2099-01-09T19:00:00%2B11:00&zone=Australia/Sydney\
			 &category=The%20Pond&token=a",
		)
		.await?;
		made["is_weekly"].xpect_eq(json!(true));
		// the next such weekday and time, whatever date was named
		let start = made["start"].as_str().unwrap();
		let start = Timestamp::parse_rfc3339(start).unwrap();
		let week = Duration::from_secs(7 * 24 * 60 * 60);
		(start <= Timestamp::now() + week).xpect_true();
		made["category"]["name"].xpect_eq(json!("The Pond"));
		// 2. a change to one week is to all
		let changed = "twitch/reschedule-stream?stream=weekly-1&title=Hoeing\
			&length=90m&category=Pond%20Life";
		ask(&scene, changed).await?["title"].xpect_eq(json!("Hoeing"));
		let titles = |title: &str| {
			let state = twitch.state();
			let segments = state.segments.iter();
			segments.filter(|segment| segment.title == title).count()
		};
		titles("Hoeing").xpect_eq(3);
		// 3. the time of one by itself alone
		let moved = "twitch/reschedule-stream?start=2099-02-01T09:00:00Z";
		ask(&scene, &format!("{moved}&stream=alone")).await?["start"]
			.xpect_eq(json!("2099-02-01T09:00:00.000Z"));
		ask(&scene, &format!("{moved}&stream=weekly-1"))
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("moves no stream that recurs");
		// 4. a week that is not the next is not canceled, since the next would
		let cancel = "twitch/cancel-stream?stream=weekly";
		ask(&scene, &format!("{cancel}-1"))
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("only the next week");
		let canceled = |twitch: &TwitchMock| {
			let state = twitch.state();
			let segments = state.segments.iter();
			segments.filter(|segment| segment.is_canceled).count()
		};
		canceled(&twitch).xpect_eq(0);
		ask(&scene, &format!("{cancel}-0")).await?["is_canceled"]
			.xpect_eq(json!(true));
		ask(&scene, &format!("{cancel}-0")).await?["is_canceled"]
			.xpect_eq(json!(true));
		canceled(&twitch).xpect_eq(1);
		// 5. every week at once
		ask(&scene, "twitch/unschedule-stream?stream=weekly-1").await?;
		titles("Hoeing").xpect_eq(0);
		ask(&scene, "twitch/unschedule-stream?stream=weekly-1")
			.await
			.xpect_err();
		// 6. one by itself is for partners and affiliates
		twitch.state().is_unaffiliated = true;
		let alone = "twitch/schedule-stream?title=Harvest&length=2h&once\
			&start=2099-01-09T19:00:00Z&zone=Australia/Sydney";
		ask(&scene, alone).await.xpect_err();
		OK
	})
	.await;
}

/// Nothing is sent of what Twitch would not take, or would take for something
/// else.
#[beet::test]
async fn refuses_before_it_asks() {
	let mock = TwitchMock::new();
	let twitch = mock.clone();
	with_scene(&mock, VERBS, |scene| async move {
		let before = scene.mock.calls().len();
		let long = format!("announce?message={}", "a".repeat(501));
		for (path, said) in [
			("update-channel", "say what to change"),
			("update-channel?title=", "1 to 140 characters"),
			("update-channel?tag=two%20words", "is no tag"),
			("update-channel?tag=one&untag", "not both"),
			(long.as_str(), "too long"),
			("announce?message=Hi&color=red", "none of `blue`"),
			("delete-message?message=%20", "name the message"),
			("create-clip?length=2m", "5 to 60 seconds"),
			("videos?kind=song", "none of `archive`"),
			("clips?until=2026-01-01", "give a `since`"),
			("search?query=%20", "say what to look for"),
			("channel?channel=two%20words", "no channel of Twitch's"),
			("reschedule-stream?stream=alone", "say what to change"),
			(
				"schedule-stream?title=Hi&length=5m&zone=Australia/Sydney\
				 &start=2099-01-09T19:00:00Z",
				"30 minutes to 23 hours",
			),
			(
				"schedule-stream?title=Hi&length=1h&zone=Australia/Sydney\
				 &start=2099-01-09",
				"no time with its offset",
			),
		] {
			ask(&scene, &format!("twitch/{path}"))
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains(said);
		}
		scene.mock.calls().len().xpect_eq(before);
		twitch.state().deleted.len().xpect_eq(0);
		OK
	})
	.await;
}

/// The line whoever is asked to consent is shown.
#[beet::test]
async fn shows_what_it_would_do() {
	with_scene(&TwitchMock::new(), VERBS, |scene| async move {
		let tag = scene
			.world()
			.with_state::<Query<Entity, With<Twitch>>, _>(|tags| {
				tags.single().unwrap()
			})
			.await;
		let tag = scene.world().entity(tag);
		macro_rules! shown {
			($describe:ident, $call:expr) => {
				tag.call_detached(
					TwitchClient::$describe.into_action(),
					Request::post($call),
				)
				.await?
				.as_str()
			};
		}
		shown!(
			describe_update_channel,
			"x?title=Digging&category=The%20Pond&tag=One"
		)
		.xpect_eq(
			"the channel `beetmania`, which would be titled `Digging`, of \
			 `The Pond`, with other tags",
		);
		shown!(describe_create_clip, "x?channel=@Billy&title=Splash")
			.xpect_eq("a clip of what `billy` is showing, called `Splash`");
		shown!(describe_create_clip, "x")
			.xpect_eq("a clip of what `beetmania` is showing");
		shown!(
			describe_schedule_stream,
			"x?title=Harvest&start=2099-01-09T19:00:00Z"
		)
		.xpect_eq(
			"a stream called `Harvest` every week on the weekday and time of \
			 2099-01-09T19:00Z, from the next there is, on the schedule of \
			 `beetmania`",
		);
		shown!(
			describe_schedule_stream,
			"x?title=Harvest&start=2099-01-09T19:00:00Z&once"
		)
		.xpect_contains("`Harvest` at 2099");
		shown!(describe_series, "x?stream=weekly-0")
			.xpect_contains("every week of the stream to come `Weeding`");
		shown!(describe_series, "x?stream=alone")
			.xpect_contains("the stream to come `Planting out` of ");
		shown!(describe_segment, "x?stream=weekly-0")
			.xpect_contains("recurs every week");
		shown!(describe_announce, "x?message=Hello&channel=robin_reed")
			.xpect_eq("`Hello`, announced in the chat of `robin_reed`");
		shown!(describe_delete_message, "x?message=said1")
			.xpect_eq("the message `said1` in the chat of `beetmania`");
		OK
	})
	.await;
}

/// `examples/chatbot.bsx` with a scripted model: a mention heard over the
/// socket is answered in the chat it was said in, once.
#[beet::test(timeout_ms = 10_000)]
async fn a_mention_is_answered() {
	const CHATBOT: &str = r#"
<TwitchAccount bx:ref="stage" name="stage"
	client_id="AppClientId" secret="STAGE_TWITCH"/>
<Router>
	<ChangeRoutes/>
	<Twitch account=$entity:stage watch=["posts"] {PostArrivals}/>
	<Route path="changes/posts/:product/:account/:thread" {(
		VendorThreadRoute,
		MountThreadStore{path:"threads/{product}/{account}/{thread}"},
		HoldThread{source:Document("templates/VendorThread.bsx")}
	)}/>
</Router>
"#;
	let mock = TwitchMock::new();
	let twitch = mock.clone();
	MockTransport::new(mock)
		.run(CHATBOT, |scene| async move {
			let router = scene
				.scripted_thread(include_str!(
					"../examples/templates/VendorThread.bsx"
				))
				.await?;
			let feed = scene.feed("posts").await?;
			let client = scene.own::<TwitchClient>().await?;
			let hello = mention("a", TwitchMock::BILLY, "hello");
			Setup::new(twitch.clone(), client, feed.clone())?
				.hold(async |peer| {
					peer.welcome("one", 30).await;
					// said to nobody, and answered by nobody
					let mut said = mention("0", TwitchMock::ROBIN, "hello");
					said["message"]["fragments"] = json!([]);
					peer.say(said).await;
					// told twice, and answered once
					peer.say(hello.clone()).await;
					peer.say(hello).await;
				})
				.await
				.xpect_err();
			feed.dispatch(&router).await?;
			for _ in 0..500 {
				if !twitch.state().said.is_empty() {
					break;
				}
				time_ext::sleep_millis(10).await;
			}
			let said = twitch.state().said.clone();
			said.len().xpect_eq(1);
			said[0].0.as_str().xpect_eq(TwitchMock::ME);
			said[0].1["message"]
				.as_str()
				.unwrap()
				.xpect_contains("you said:")
				.xpect_contains("hello");
			OK
		})
		.await
		.unwrap();
}
