//! [`MatrixMock`], one homeserver in memory, and the suites run over it.
//!
//! Each answer is put together from the tables of
//! <https://spec.matrix.org/latest/client-server-api/>. How a server refuses a
//! place in its stream it does not know is on no page, so it is assumed.
use crate::prelude::*;
use crate::types::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;

#[derive(Clone)]
struct MatrixMock(Arc<Mutex<Homeserver>>);

#[derive(Default)]
struct Homeserver {
	/// Every event there is, by its room, its place in the stream its index.
	stream: Vec<(SmolStr, Json)>,
	/// The redaction that emptied each event, by the event's id.
	redacted: HashMap<String, Json>,
	/// The event each transaction made, by the address it was asked at.
	made: HashMap<String, String>,
	/// The rooms the account is asked into, each with when and with what it
	/// shows.
	invited: BTreeMap<SmolStr, (usize, Vec<Json>)>,
	/// Whether the server is unwilling to say who anybody is.
	profiles_closed: bool,
	/// `m.direct`, and when it was last written.
	direct: Option<(usize, Json)>,
	files: HashMap<String, (String, Bytes)>,
	/// The path and the body of each write.
	acts: Vec<(String, Json)>,
}

/// A status, a code and the words beside it.
type Refusal = (u16, &'static str, &'static str);

const ME: &str = "@garden:example.org";
const ANN: &str = "@ann:example.org";
const BOB: &str = "@bob:example.org";
const CAM: &str = "@cam:example.org";
const BEDS: &str = "!beds:example.org";
const NEWS: &str = "!news:example.org";
const WITH_ANN: &str = "!ann:example.org";
/// The most events a page holds here.
const PAGE: usize = 2;
const FORBIDDEN: Refusal = (403, "M_FORBIDDEN", "You aren't in the room.");
const NOT_FOUND: Refusal = (404, "M_NOT_FOUND", "Not found.");
const INVALID: Refusal = (400, "M_INVALID_PARAM", "Bad parameter.");

fn text(words: &str) -> Json { json!({ "msgtype": "m.text", "body": words }) }

fn thread(room: &str) -> VendorThreadId {
	MatrixIds::thread(room, None).unwrap()
}

fn actor(user: &str) -> ActorId { MatrixIds::actor(user).unwrap() }

impl Homeserver {
	/// `sender` makes an event, its id holding what a path may not.
	fn emit(
		&mut self,
		room: &str,
		sender: &str,
		kind: &str,
		state_key: Option<&str>,
		content: Json,
	) -> String {
		let place = self.stream.len();
		let id = format!("$e{place}/+");
		let mut event = json!({
			"event_id": id, "sender": sender, "type": kind,
			"origin_server_ts": 1_432_735_824_000_i64 + place as i64 * 1000,
			"content": content, "unsigned": {},
		});
		if let Some(key) = state_key {
			event["state_key"] = key.into();
			if let Some(held) = self
				.state(room, place)
				.into_iter()
				.find(|held| held["type"] == kind && held["state_key"] == key)
			{
				event["unsigned"]["prev_content"] = held["content"].clone();
			}
		}
		self.stream.push((room.into(), event));
		id
	}

	fn say(&mut self, room: &str, sender: &str, content: Json) -> String {
		self.emit(room, sender, "m.room.message", None, content)
	}

	fn set(&mut self, room: &str, kind: &str, content: Json) -> String {
		self.emit(room, ANN, kind, Some(""), content)
	}

	fn enter(&mut self, room: &str, user: &str) {
		let name = match user {
			ANN => "Ann",
			ME => "Garden",
			BOB => "Bob",
			_ => "",
		};
		let mut content = json!({ "membership": "join" });
		if !name.is_empty() {
			content["displayname"] = name.into();
		}
		self.emit(room, user, "m.room.member", Some(user), content);
	}

	fn redact(&mut self, room: &str, sender: &str, id: &str) -> String {
		let content = json!({ "redacts": id });
		let by = self.emit(room, sender, "m.room.redaction", None, content);
		let event = self.stream.last().unwrap().1.clone();
		self.redacted.insert(id.into(), event);
		by
	}

	/// A room of `kind` with `members` in it.
	fn found(
		&mut self,
		room: &str,
		purpose: Json,
		rule: &str,
		members: &[&str],
	) {
		self.set(room, "m.room.create", purpose);
		self.set(room, "m.room.join_rules", json!({ "join_rule": rule }));
		for member in members {
			self.enter(room, member);
		}
	}

	/// The state of `room` as it was at `place`, one event of each.
	fn state(&self, room: &str, place: usize) -> Vec<Json> {
		let mut state = Vec::<Json>::new();
		for (held, event) in self.stream.iter().take(place) {
			if held == room && event["state_key"].is_string() {
				state.retain(|other| {
					other["type"] != event["type"]
						|| other["state_key"] != event["state_key"]
				});
				state.push(event.clone());
			}
		}
		state
	}

	fn state_of(&self, room: &str, kind: &str, key: &str) -> Option<Json> {
		self.state(room, self.stream.len())
			.into_iter()
			.find(|event| event["type"] == kind && event["state_key"] == key)
			.map(|event| event["content"].clone())
	}

	fn members(&self, room: &str) -> Vec<Json> {
		self.state(room, self.stream.len())
			.into_iter()
			.filter(|event| {
				event["type"] == "m.room.member"
					&& event["content"]["membership"] == "join"
			})
			.collect()
	}

	fn is_in(&self, room: &str) -> bool {
		self.members(room)
			.iter()
			.any(|member| member["state_key"] == ME)
	}

	fn joined(&self) -> BTreeSet<SmolStr> {
		self.stream
			.iter()
			.map(|(room, _)| room.clone())
			.filter(|room| self.is_in(room))
			.collect()
	}

	/// `event` as it is served, with what became of it.
	fn served(&self, event: &Json) -> Json {
		let id = event["event_id"].as_str().unwrap();
		let mut event = event.clone();
		if let Some(by) = self.redacted.get(id) {
			event["content"] = json!({});
			event["unsigned"]["redacted_because"] = by.clone();
			return event;
		}
		if let Some(edit) = self.related(id, "m.replace").last() {
			event["unsigned"]["m.relations"]["m.replace"] = (*edit).clone();
		}
		let replies = self.related(id, "m.thread");
		if let Some(latest) = replies.last() {
			event["unsigned"]["m.relations"]["m.thread"] = json!({
				"latest_event": latest, "count": replies.len(),
				"current_user_participated": false,
			});
		}
		event
	}

	/// The events related to `id`, the oldest first.
	fn related(&self, id: &str, relation: &str) -> Vec<&Json> {
		self.stream
			.iter()
			.map(|(_, event)| event)
			.filter(|event| {
				let relates = &event["content"]["m.relates_to"];
				relates["event_id"] == id && relates["rel_type"] == relation
			})
			.filter(|event| {
				!self
					.redacted
					.contains_key(event["event_id"].as_str().unwrap())
			})
			.collect()
	}

	/// The places of `room`'s events within `range` that `filter` lets through.
	fn places(
		&self,
		room: &str,
		range: core::ops::Range<usize>,
		filter: &Json,
	) -> Vec<usize> {
		range
			.filter(|place| self.stream[*place].0 == room)
			.filter(|place| passes(&self.stream[*place].1, filter))
			.collect()
	}

	/// The member events of those who sent `events`, as lazy loading has them.
	fn senders(&self, room: &str, events: &[Json]) -> Vec<Json> {
		self.members(room)
			.into_iter()
			.filter(|member| {
				events
					.iter()
					.any(|event| event["sender"] == member["state_key"])
			})
			.collect()
	}

	/// <https://spec.matrix.org/latest/client-server-api/#get_matrixclientv3sync>
	fn sync(&self, params: &Params) -> Result<Json, Refusal> {
		let filter = params.json("filter");
		let since = params.place("since")?;
		assert_eq!(params.text("set_presence"), "offline");
		let end = self.stream.len();
		let rooms = &filter["room"]["rooms"];
		let is_asked = |room: &str| {
			rooms
				.as_array()
				.is_none_or(|rooms| rooms.iter().any(|held| held == room))
		};
		// 1. the rooms the account is in, those with nothing new left out
		let mut join = json!({});
		for room in self.joined().into_iter().filter(|room| is_asked(room)) {
			let came = self.stream.iter().rposition(|(held, event)| {
				*held == room
					&& event["type"] == "m.room.member"
					&& event["state_key"] == ME
			});
			// one just joined is told with what came before
			let is_new = since.is_none_or(|since| came >= Some(since));
			let from = since.filter(|_| !is_new).unwrap_or_default();
			let kinds = &filter["room"]["timeline"];
			let places = self.places(&room, from..end, kinds);
			let limit = kinds["limit"].as_u64().unwrap_or(10) as usize;
			let shown = places.len().min(limit).min(PAGE);
			let (left_out, places) = places.split_at(places.len() - shown);
			let events = places
				.iter()
				.map(|place| self.served(&self.stream[*place].1))
				.collect::<Vec<_>>();
			let begins = places.first().copied().unwrap_or(end);
			let heroes = self
				.members(&room)
				.iter()
				.map(|member| member["state_key"].clone())
				.filter(|user| user != ME)
				.collect::<Vec<_>>();
			let senders = self.senders(&room, &events);
			let state = self
				.state(&room, begins)
				.into_iter()
				.filter(|event| passes(event, &filter["room"]["state"]))
				.filter(|event| {
					event["type"] != "m.room.member"
						|| senders.contains(event)
						|| heroes.contains(&event["state_key"])
				})
				.collect::<Vec<_>>();
			if events.is_empty() && !is_new {
				continue;
			}
			join[room.as_str()] = json!({
				"state": { "events": state },
				"timeline": {
					"events": events, "limited": !left_out.is_empty(),
					"prev_batch": format!("s{begins}"),
				},
				"summary": {
					"m.heroes": heroes,
					"m.joined_member_count": heroes.len() + 1,
				},
			});
		}
		// 2. those it is asked into, and what it keeps of itself
		let is_news = |place: usize| since.is_none_or(|since| place >= since);
		let invite = self
			.invited
			.iter()
			.filter(|(room, (place, _))| is_news(*place) && is_asked(room))
			.map(|(room, (_, state))| {
				let state = json!({ "invite_state": { "events": state } });
				(room.to_string(), state)
			})
			.collect::<serde_json::Map<_, _>>();
		let direct = self
			.direct
			.iter()
			.filter(|(place, _)| is_news(*place))
			.map(|(_, held)| json!({ "type": "m.direct", "content": held }))
			.filter(|event| passes(event, &filter["account_data"]))
			.collect::<Vec<_>>();
		json!({
			"next_batch": format!("s{end}"),
			"rooms": { "join": join, "invite": invite },
			"account_data": { "events": direct },
		})
		.xok()
	}

	/// <https://spec.matrix.org/latest/client-server-api/#get_matrixclientv3roomsroomidmessages>
	fn messages(&self, room: &str, params: &Params) -> Result<Json, Refusal> {
		let filter = params.json("filter");
		let (from, to) = (params.place("from")?, params.place("to")?);
		let end = self.stream.len();
		let is_back = params.text("dir") == "b";
		let mut places = match is_back {
			true => self.places(room, 0..from.unwrap_or(end), &filter),
			false => self.places(
				room,
				from.unwrap_or_default()..to.unwrap_or(end),
				&filter,
			),
		};
		if is_back {
			places.reverse();
		}
		let chunk = places
			.iter()
			.take(PAGE)
			.map(|place| self.served(&self.stream[*place].1))
			.collect::<Vec<_>>();
		let mut page = json!({
			"start": params.text("from"),
			"state": self.senders(room, &chunk),
			"chunk": chunk,
		});
		if places.len() > PAGE {
			let next = places[PAGE - 1] + usize::from(!is_back);
			page["end"] = format!("s{next}").into();
		}
		page.xok()
	}

	/// <https://spec.matrix.org/latest/client-server-api/#get_matrixclientv1roomsroomidrelationseventidreltype>
	fn relations(
		&self,
		id: &str,
		relation: &str,
		params: &Params,
	) -> Result<Json, Refusal> {
		let from = params.place("from")?.unwrap_or_default();
		let limit = params.text("limit").parse::<usize>().unwrap().min(PAGE);
		let related = self.related(id, relation);
		let chunk = related
			.iter()
			.rev()
			.skip(from)
			.take(limit)
			.map(|event| self.served(event))
			.collect::<Vec<_>>();
		let mut page = json!({ "chunk": chunk });
		if related.len() > from + limit {
			page["next_batch"] = format!("s{}", from + limit).into();
		}
		page.xok()
	}

	fn event(&self, room: &str, id: &str) -> Result<Json, Refusal> {
		self.stream
			.iter()
			.find(|(held, event)| held == room && event["event_id"] == id)
			.map(|(_, event)| self.served(event))
			.ok_or(NOT_FOUND)
	}

	/// <https://spec.matrix.org/latest/client-server-api/#put_matrixclientv3roomsroomidsendeventtypetxnid>
	fn send(&mut self, room: &str, content: Json) -> Result<String, Refusal> {
		if content.to_string().len() > 65_536 {
			return Err((413, "M_TOO_LARGE", "event too large"));
		}
		if !content["msgtype"].is_string() || !content["body"].is_string() {
			return Err((400, "M_BAD_JSON", "no msgtype or no body"));
		}
		let relation = &content["m.relates_to"];
		if let Some(event) = relation["event_id"].as_str() {
			let event = self.event(room, event)?;
			let is_related =
				event["content"]["m.relates_to"]["rel_type"].is_string();
			if is_related && relation["rel_type"] == "m.thread" {
				return Err((400, "M_UNKNOWN", "Cannot start threads here."));
			}
		}
		self.say(room, ME, content).xok()
	}

	fn reply(
		&mut self,
		method: HttpMethod,
		path: &[&str],
		params: &Params,
		body: &Bytes,
	) -> Result<Json, Refusal> {
		let json = || {
			serde_json::from_slice::<Json>(body)
				.map_err(|_| (400, "M_NOT_JSON", "Not json."))
		};
		// a room the account is not in is as one that is not there
		if let ["client", _, "rooms", room, ..] = path
			&& !self.is_in(room)
		{
			let is_leave = path.last() == Some(&"leave");
			if !(is_leave && self.invited.contains_key(*room)) {
				return Err(FORBIDDEN);
			}
		}
		if method != HttpMethod::Get && path[0] != "media" {
			self.acts.push((path[2..].join(" "), json()?));
		}
		match (method, path) {
			(HttpMethod::Get, ["client", "v3", "account", "whoami"]) => {
				json!({ "user_id": ME, "device_id": "ABC1234" }).xok()
			}
			(HttpMethod::Get, ["client", "v3", "profile", user]) => match *user
			{
				_ if self.profiles_closed => Err((
					403,
					"M_FORBIDDEN",
					"Profile lookup is disabled on this homeserver",
				)),
				ME => json!({ "displayname": "Garden" }).xok(),
				_ => Err(NOT_FOUND),
			},
			(HttpMethod::Get, ["client", "v3", "sync"]) => self.sync(params),
			(HttpMethod::Get, ["client", "v3", "joined_rooms"]) => {
				json!({ "joined_rooms": self.joined() }).xok()
			}
			(
				HttpMethod::Get,
				["client", "v3", "user", ME, "account_data", "m.direct"],
			) => self
				.direct
				.as_ref()
				.map(|(_, held)| held.clone())
				.ok_or(NOT_FOUND),
			(
				HttpMethod::Put,
				["client", "v3", "user", ME, "account_data", "m.direct"],
			) => {
				self.direct = Some((self.stream.len(), json()?));
				json!({}).xok()
			}
			// https://spec.matrix.org/latest/client-server-api/#post_matrixclientv3createroom
			(HttpMethod::Post, ["client", "v3", "createRoom"]) => {
				let asked = json()?;
				let room = format!("!made{}:example.org", self.stream.len());
				self.found(&room, json!({}), "invite", &[ME]);
				for user in asked["invite"].as_array().unwrap() {
					let user = user.as_str().unwrap();
					let content = json!({
						"membership": "invite",
						"is_direct": asked["is_direct"],
					});
					self.emit(&room, ME, "m.room.member", Some(user), content);
				}
				json!({ "room_id": room }).xok()
			}
			(HttpMethod::Post, ["client", "v3", "join", room]) => {
				let room = match *room {
					"#news:example.org" => NEWS,
					room => room,
				};
				let is_open = self
					.state_of(room, "m.room.join_rules", "")
					.is_some_and(|held| held["join_rule"] == "public");
				let is_asked = self.invited.remove(room).is_some();
				if !self.is_in(room) {
					if !is_open && !is_asked {
						return Err(FORBIDDEN);
					}
					self.enter(room, ME);
				}
				json!({ "room_id": room }).xok()
			}
			(HttpMethod::Post, ["client", "v3", "rooms", room, "leave"]) => {
				if self.invited.remove(*room).is_none() {
					let content = json!({ "membership": "leave" });
					self.emit(room, ME, "m.room.member", Some(ME), content);
				}
				json!({}).xok()
			}
			(HttpMethod::Get, ["client", "v3", "rooms", room, "messages"]) => {
				self.messages(room, params)
			}
			(
				HttpMethod::Get,
				["client", "v3", "rooms", room, "event", event],
			) => self.event(room, event),
			(
				HttpMethod::Get,
				["client", "v3", "rooms", room, "state", kind, key @ ..],
			) => self
				.state_of(room, kind, key.first().unwrap_or(&""))
				.ok_or(NOT_FOUND),
			(HttpMethod::Get, ["client", "v3", "rooms", room, "members"]) => {
				let not = params.text("not_membership");
				let chunk = self
					.state(room, self.stream.len())
					.into_iter()
					.filter(|event| {
						event["type"] == "m.room.member"
							&& event["content"]["membership"] != not.as_str()
					})
					.collect::<Vec<_>>();
				json!({ "chunk": chunk }).xok()
			}
			(
				HttpMethod::Get,
				["client", "v1", "rooms", room, "relations", event, relation],
			) => {
				self.event(room, event)?;
				self.relations(event, relation, params)
			}
			(
				HttpMethod::Put,
				["client", "v3", "rooms", room, "send", "m.room.message", _],
			) => {
				// the same transaction is the same event
				let key = path.join(" ");
				let id = match self.made.get(&key) {
					Some(id) => id.clone(),
					None => self.send(room, json()?)?,
				};
				self.made.insert(key, id.clone());
				json!({ "event_id": id }).xok()
			}
			(
				HttpMethod::Put,
				["client", "v3", "rooms", room, "redact", event, _],
			) => {
				let id = self.redact(room, ME, event);
				json!({ "event_id": id }).xok()
			}
			(HttpMethod::Put, ["client", "v3", "rooms", _, "typing", ME]) => {
				json!({}).xok()
			}
			(
				HttpMethod::Post,
				["client", "v3", "rooms", room, "receipt", "m.read", event],
			) => {
				// "The event_id is not related to the thread_id", a root being
				// of the main timeline
				let event = self.event(room, event)?;
				let relation = &event["content"]["m.relates_to"];
				let of = match relation["rel_type"] == "m.thread" {
					true => relation["event_id"].clone(),
					false => "main".into(),
				};
				match json()?["thread_id"] == of {
					true => json!({}).xok(),
					false => Err(INVALID),
				}
			}
			(HttpMethod::Get, ["client", "v1", "media", "config"]) => {
				json!({ "m.upload.size": 1_000 }).xok()
			}
			_ => Err((404, "M_UNRECOGNIZED", "Unrecognized request")),
		}
	}
}

/// Whether `filter` lets `event` through, by its kind.
fn passes(event: &Json, filter: &Json) -> bool {
	let names = |list: &Json| {
		list.as_array().map(|list| {
			list.iter()
				.any(|kind| kind == "*" || *kind == event["type"])
		})
	};
	names(&filter["types"]).unwrap_or(true)
		&& !names(&filter["not_types"]).unwrap_or(false)
}

/// The query of a request.
struct Params(Url);

impl Params {
	fn text(&self, key: &str) -> String {
		self.0
			.get_param(key)
			.map(|text| text.to_string())
			.unwrap_or_default()
	}
	fn json(&self, key: &str) -> Json {
		serde_json::from_str(&self.text(key)).unwrap()
	}
	/// A place in the stream, none where none is given.
	fn place(&self, key: &str) -> Result<Option<usize>, Refusal> {
		match self.text(key).as_str() {
			"" => None.xok(),
			place => place
				.strip_prefix('s')
				.and_then(|place| place.parse().ok())
				.map(Some)
				.ok_or(INVALID),
		}
	}
}

impl MatrixMock {
	/// A group, a channel and a conversation with Ann, beside a space, and a
	/// room that goes on as another.
	fn new() -> Self {
		let mut server = Homeserver::default();
		let everyone = [ANN, BOB, ME];
		server.found(BEDS, json!({}), "invite", &everyone);
		server.set(BEDS, "m.room.name", json!({ "name": "Allotment" }));
		server.found(NEWS, json!({}), "public", &everyone);
		let alias = json!({ "alias": "#news:example.org" });
		server.set(NEWS, "m.room.canonical_alias", alias);
		server.found(WITH_ANN, json!({}), "invite", &[ANN, ME]);
		server.direct = Some((0, json!({ ANN: [WITH_ANN] })));
		let space = json!({ "type": "m.space" });
		server.found("!space:example.org", space, "public", &everyone);
		server.found("!old:example.org", json!({}), "invite", &everyone);
		let moved = json!({ "body": "moved", "replacement_room": BEDS });
		server.set("!old:example.org", "m.room.tombstone", moved);
		Self(Arc::new(Mutex::new(server)))
	}

	fn server(&self) -> MutexGuard<'_, Homeserver> { self.0.lock().unwrap() }

	/// Three pages of the group, the one between of nothing said there.
	fn with_posts(&self) -> VendorThreadMockIds {
		let mut server = self.server();
		server.files.insert(
			"beds".into(),
			("image/jpeg".into(), Bytes::from_static(b"two beds")),
		);
		let file = server.say(
			BEDS,
			ANN,
			json!({
				"msgtype": "m.image", "body": "beds.jpg",
				"url": "mxc://example.org/beds",
				"info": { "mimetype": "image/jpeg", "size": 8 },
			}),
		);
		let second = server.say(BEDS, BOB, text("nice"));
		server.say(BEDS, BOB, edit(&second, "very nice"));
		server.say(BEDS, ANN, threaded(&second, "are they?"));
		let third = server.say(BEDS, ANN, text("thanks"));
		let fourth = server.say(BEDS, BOB, text("sow in May"));
		let post = |id: &str| MatrixIds::post(id).unwrap();
		VendorThreadMockIds {
			thread: thread(BEDS),
			posts: [&file, &second, &third, &fourth]
				.map(|id| post(id))
				.to_vec(),
			file: Some((post(&file), b"two beds".to_vec())),
			threads: [BEDS, NEWS, WITH_ANN].map(thread).to_vec(),
			actors: [ANN, BOB, ME].map(actor).to_vec(),
			person: actor(CAM),
		}
	}

	/// The writes asked for, with their bodies.
	fn acts(&self) -> Vec<(String, Json)> { self.server().acts.clone() }

	fn refusal((status, code, error): Refusal) -> Response {
		Response::from_status(StatusCode::new(status))
			.with_header("content-type", "application/json")
			.with_body(json!({ "errcode": code, "error": error }).to_string())
	}
}

/// What an edit of `id` holds.
fn edit(id: &str, words: &str) -> Json {
	json!({
		"msgtype": "m.text", "body": format!("* {words}"),
		"m.new_content": text(words),
		"m.relates_to": { "rel_type": "m.replace", "event_id": id },
	})
}

/// What is said in the thread of `root` holds.
fn threaded(root: &str, words: &str) -> Json {
	let mut content = text(words);
	content["m.relates_to"] = json!({
		"rel_type": "m.thread", "event_id": root, "is_falling_back": true,
		"m.in_reply_to": { "event_id": root },
	});
	content
}

impl VendorMock for MatrixMock {
	fn install(&self, app: &mut App) { app.add_plugins(MatrixPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			let is_known = parts
				.headers
				.first_raw("authorization")
				.and_then(|held| held.strip_prefix("Bearer "))
				.is_some_and(|token| {
					token.starts_with(MockTransport::CREDENTIAL)
				});
			if !is_known {
				let unknown =
					(401, "M_UNKNOWN_TOKEN", "Unrecognised access token");
				return Self::refusal(unknown).xok();
			}
			let params = Params(parts.url().clone());
			let path = parts
				.url()
				.path()
				.iter()
				.skip(1)
				.map(SmolStr::as_str)
				.collect::<Vec<_>>();
			match path.as_slice() {
				// https://spec.matrix.org/latest/client-server-api/#post_matrixmediav3upload
				["media", "v3", "upload"] => {
					let media_type = parts
						.headers
						.first_raw("content-type")
						.unwrap_or_default()
						.to_string();
					let mut server = this.server();
					let id = format!("up_{}", server.files.len());
					server.files.insert(id.clone(), (media_type, body));
					return Response::with_json(&json!({
						"content_uri": format!("mxc://example.org/{id}"),
					}));
				}
				["client", "v1", "media", "download", "example.org", id] => {
					return match this.server().files.get(*id) {
						Some((media_type, bytes)) => Response::ok()
							.with_header("content-type", media_type)
							.with_body(bytes.clone()),
						None => Self::refusal(NOT_FOUND),
					}
					.xok();
				}
				_ => {}
			}
			// held a moment where nothing is new, as a long poll is
			let end = this.server().stream.len();
			if !matches!(params.text("timeout").as_str(), "" | "0")
				&& params.place("since") == Ok(Some(end))
			{
				time_ext::sleep_millis(20).await;
			}
			let answer =
				this.server().reply(*parts.method(), &path, &params, &body);
			match answer {
				Ok(answer) => Response::with_json(&answer),
				Err(refusal) => Self::refusal(refusal).xok(),
			}
		})
	}

	/// A token has no scopes.
	fn refuse(
		&self,
		request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		let url = request.url().to_string();
		let is_sync = url.contains("/sync");
		match refusal {
			MockRefusal::LapsedToken => {
				(401, "M_UNKNOWN_TOKEN", "Unrecognised access token")
			}
			MockRefusal::Forbidden => FORBIDDEN,
			MockRefusal::NotFound if is_sync => return None,
			MockRefusal::NotFound => FORBIDDEN,
			MockRefusal::QuotaSpent => {
				(403, "M_RESOURCE_LIMIT_EXCEEDED", "Over the limit")
			}
			MockRefusal::Unavailable => (502, "M_UNKNOWN", "Bad gateway"),
			MockRefusal::CursorExpired if url.contains("since=") => INVALID,
			MockRefusal::Throttled { wait } => {
				let limited = (429, "M_LIMIT_EXCEEDED", "Too many requests");
				let secs = wait.as_secs_f64().ceil().to_string();
				return Self::refusal(limited)
					.with_header("retry-after", &secs)
					.xsome();
			}
			MockRefusal::RefusedScope | MockRefusal::CursorExpired => {
				return None;
			}
		}
		.xmap(Self::refusal)
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		if let MockEvent::Arrives { .. } = event {
			self.server().say(WITH_ANN, ANN, text("when do I sow?"));
		}
	}
}

const SCENE: &str = r#"
<MatrixAccount bx:ref="garden" name="garden" homeserver="https://matrix.example.org/" secret="GARDEN_MATRIX"/>
<Router>
	<Matrix account=$entity:garden watch=["posts"] {PostArrivals{hourly: 1000}}/>
</Router>
"#;

async fn run(
	mock: &MatrixMock,
	test: impl 'static + AsyncFnOnce(MockScene) -> Result,
) {
	MockTransport::new(mock.clone())
		.run(SCENE, |scene| async move { test(scene).await })
		.await
		.unwrap();
}

/// A place in the stream, and what is told after it.
struct Listener {
	posts: crate::posts::MatrixPosts,
	cursor: ChangeCursor,
}

impl Listener {
	async fn new(scene: &MockScene) -> Result<Self> {
		let link = scene.own::<crate::link::MatrixLink>().await?;
		let posts = crate::posts::MatrixPosts(link);
		let cursor = posts.start().await?;
		Self { posts, cursor }.xok()
	}

	async fn changes(&mut self) -> Result<Vec<Change>> {
		match self.posts.poll(self.cursor.clone()).await? {
			ChangePoll::Changes {
				changes, cursor, ..
			} => {
				self.cursor = cursor;
				changes.xok()
			}
			ChangePoll::Expired => bevybail!("it was only just there"),
		}
	}

	async fn arrivals(&mut self) -> Result<Vec<PostArrival>> {
		self.changes()
			.await?
			.iter()
			.map(PostArrival::from_change)
			.collect()
	}

	/// The one thing told.
	async fn arrival(&mut self) -> Result<PostArrival> {
		let mut arrivals = self.arrivals().await?;
		match arrivals.len() {
			1 => arrivals.remove(0).xok(),
			count => bevybail!("one event was one arrival, not {count}"),
		}
	}
}

fn post(arrival: PostArrival) -> VendorPost {
	match arrival.event {
		PostEvent::Posted(post) | PostEvent::Edited(post) => post,
		PostEvent::Deleted { .. } => panic!("it was said"),
	}
}

#[beet::test(timeout_ms = 30_000)]
async fn its_threads_conform() {
	let mock = MatrixMock::new();
	let ids = mock.with_posts();
	run(&mock, async move |scene| {
		let threads = scene.handle::<VendorThreads>().await?;
		VendorThreads::run(threads, scene.mock.clone(), ids).await
	})
	.await;
}

#[beet::test(timeout_ms = 30_000)]
async fn its_feed_conforms() {
	run(&MatrixMock::new(), async |scene| {
		let feed = scene.feed("posts").await?;
		ChangeChecks::new(&scene.mock).feed(&feed).await?;
		// and it is held where nothing is new
		feed.wait().await
	})
	.await;
}

/// Each room is what it is, and what is no talk is none.
#[beet::test]
async fn names_each_room() {
	run(&MatrixMock::new(), async |scene| {
		let threads = scene.handle::<VendorThreads>().await?.list(None).await?;
		threads
			.items
			.into_iter()
			.map(|thread| (thread.name.unwrap(), thread.kind))
			.collect::<Vec<_>>()
			.xpect_eq(vec![
				("Ann".into(), VendorThreadKind::Direct),
				("Allotment".into(), VendorThreadKind::Group),
				("#news:example.org".into(), VendorThreadKind::Channel),
			]);
		OK
	})
	.await;
}

/// Two of one name are told apart by their ids, and one with no name is known
/// by theirs.
#[beet::test]
async fn tells_people_apart() {
	const OTHER_ANN: &str = "@ann:other.example.org";
	let mock = MatrixMock::new();
	let server = mock.clone();
	run(&mock, async move |scene| {
		let mut listener = Listener::new(&scene).await?;
		server.server().say(BEDS, ANN, text("one"));
		post(listener.arrival().await?)
			.author
			.name()
			.xpect_eq("Ann");
		// 1. another comes who is called the same, and then each is told apart
		let mut held = server.server();
		let named = json!({ "membership": "invite", "displayname": "Ann" });
		held.emit(BEDS, ME, "m.room.member", Some(OTHER_ANN), named);
		held.say(BEDS, ANN, text("two"));
		held.enter(BEDS, CAM);
		held.say(BEDS, CAM, text("three"));
		drop(held);
		listener
			.arrivals()
			.await?
			.into_iter()
			.map(|arrival| post(arrival).author.name().to_string())
			.collect::<Vec<_>>()
			.xpect_eq(vec![
				"Ann (@ann:example.org)".to_string(),
				CAM.to_string(),
			]);
		// 2. as the people of the room are
		let threads = scene.handle::<VendorThreads>().await?;
		let mut names = threads
			.actors(thread(BEDS), None)
			.await?
			.items
			.iter()
			.map(|actor| actor.name().to_string())
			.collect::<Vec<_>>();
		names.sort();
		names.xpect_eq(vec![
			CAM.to_string(),
			"Ann (@ann:example.org)".into(),
			"Bob".into(),
			"Garden".into(),
		]);
		OK
	})
	.await;
}

/// A server that will not say who the account is has still said its id.
#[beet::test]
async fn needs_no_profile() {
	let mock = MatrixMock::new();
	mock.server().profiles_closed = true;
	run(&mock, async |scene| {
		let threads = scene.handle::<VendorThreads>().await?;
		threads.me().await?.name().xpect_eq(ME);
		OK
	})
	.await;
}

/// Every kind of message, as it is told of.
#[beet::test]
async fn reads_each_kind() {
	let mock = MatrixMock::new();
	let server = mock.clone();
	run(&mock, async move |scene| {
		let mut listener = Listener::new(&scene).await?;
		// 1. in a conversation with the account
		let id = server.server().say(WITH_ANN, ANN, text("a < b"));
		let arrival = listener.arrival().await?;
		arrival.product.as_str().xpect_eq("matrix");
		arrival.account.as_str().xpect_eq("garden");
		arrival.addressed.xpect_true();
		arrival.thread.clone().xpect_eq(VendorThread {
			id: thread(WITH_ANN),
			name: Some("Ann".into()),
			kind: VendorThreadKind::Direct,
		});
		let said = post(arrival);
		said.id.xpect_eq(MatrixIds::post(&id)?);
		said.author.name().xpect_eq("Ann");
		said.author.kind().xpect_eq(ThreadActorKind::User);
		said.text.as_str().xpect_eq("a < b");
		// 2. each other kind
		let file = |kind: &str| {
			json!({
				"msgtype": kind, "body": "two beds", "filename": "beds.pdf",
				"url": "mxc://example.org/beds",
				"info": { "mimetype": "application/pdf", "size": 8 },
			})
		};
		let mut sealed = file("m.file");
		sealed.as_object_mut().unwrap().remove("url");
		for (content, words, files) in [
			(file("m.file"), "two beds", 1),
			(file("m.video"), "two beds", 1),
			(
				sealed,
				"two beds\n\n[file: beds.pdf, which is encrypted]",
				0,
			),
			(
				json!({ "msgtype": "m.emote", "body": "digs" }),
				"Ann digs",
				0,
			),
			(
				json!({
					"msgtype": "m.location", "body": "the beds",
					"geo_uri": "geo:51.5,0.1",
				}),
				"Location: the beds (geo:51.5,0.1)",
				0,
			),
			(
				json!({ "msgtype": "org.example.new", "body": "new" }),
				"new",
				0,
			),
		] {
			server.server().say(WITH_ANN, ANN, content);
			let post = post(listener.arrival().await?);
			PostMarkup::parse(&post.text)
				.to_plain()
				.as_str()
				.xpect_eq(words);
			post.files.len().xpect_eq(files);
			if let Some(file) = post.files.first() {
				file.name.as_deref().xpect_eq(Some("beds.pdf"));
				file.media_type.clone().xpect_eq(Some(MediaType::Pdf));
				file.size.xpect_eq(Some(8));
			}
		}
		// 3. a file with no words of its own
		let mut plain = file("m.file");
		plain["body"] = "beds.pdf".into();
		server.server().say(WITH_ANN, ANN, plain);
		post(listener.arrival().await?).text.as_str().xpect_eq("");
		// 4. nobody said these, or not to be answered
		for (sender, content) in [
			(ANN, json!({ "msgtype": "m.notice", "body": "beep" })),
			(ME, text("hello")),
			(
				ANN,
				json!({
					"msgtype": "m.key.verification.request", "body": "verify",
				}),
			),
			(ANN, json!({ "body": "of no kind" })),
			(ANN, json!({ "msgtype": "m.text", "body": 4 })),
		] {
			server.server().say(WITH_ANN, sender, content);
			listener.arrivals().await?.len().xpect_eq(0);
		}
		OK
	})
	.await;
}

/// In a group the account hears what is said to it by name, and a thread is a
/// thread of its own.
#[beet::test]
async fn tells_whom_it_is_said_to() {
	let mock = MatrixMock::new();
	let server = mock.clone();
	run(&mock, async move |scene| {
		let mut listener = Listener::new(&scene).await?;
		let root = server.server().say(BEDS, ANN, text("hello"));
		let arrival = listener.arrival().await?;
		arrival.addressed.xpect_false();
		arrival
			.thread
			.kind
			.clone()
			.xpect_eq(VendorThreadKind::Group);
		// 1. by name, in a thread, as an answer
		let mut named = threaded(&root, "sow?");
		named["m.mentions"] = json!({ "user_ids": [ME] });
		named["m.relates_to"]["is_falling_back"] = false.into();
		server.server().say(BEDS, BOB, named);
		let arrival = listener.arrival().await?;
		arrival.addressed.xpect_true();
		arrival.thread.clone().xpect_eq(VendorThread {
			id: MatrixIds::thread(BEDS, Some(&root))?,
			name: Some("Allotment".into()),
			kind: VendorThreadKind::Subthread {
				parent: thread(BEDS),
				beneath: Some(MatrixIds::post(&root)?),
			},
		});
		post(arrival)
			.reply_to
			.xpect_eq(Some(MatrixIds::post(&root)?));
		// 2. what a client without threads is shown is no answer
		server.server().say(BEDS, BOB, threaded(&root, "now?"));
		post(listener.arrival().await?).reply_to.xpect_none();
		// 3. the room that is renamed is known by it
		let name = json!({ "name": "Orchard" });
		server.server().set(BEDS, "m.room.name", name);
		server.server().say(BEDS, ANN, text("trees"));
		listener
			.arrival()
			.await?
			.thread
			.name
			.unwrap()
			.as_str()
			.xpect_eq("Orchard");
		OK
	})
	.await;
}

/// Other words and words taken back are told of as such, where whoever said
/// them does it.
#[beet::test]
async fn tells_what_becomes_of_words() {
	let mock = MatrixMock::new();
	let server = mock.clone();
	run(&mock, async move |scene| {
		let root = server.server().say(BEDS, ANN, text("root"));
		let said = server.server().say(BEDS, ANN, threaded(&root, "sow"));
		let mut listener = Listener::new(&scene).await?;
		// 1. an edit, of the thread the words are in
		server.server().say(BEDS, ANN, edit(&said, "sow now"));
		let arrival = listener.arrival().await?;
		matches!(arrival.event, PostEvent::Edited(_)).xpect_true();
		arrival
			.thread
			.id
			.clone()
			.xpect_eq(MatrixIds::thread(BEDS, Some(&root))?);
		let edited = post(arrival);
		edited.id.xpect_eq(MatrixIds::post(&said)?);
		edited.text.as_str().xpect_eq("sow now");
		// 2. another's words are not for changing, nor is an edit, nor do
		// words become of another type
		let by_bob = server.server().say(BEDS, BOB, edit(&said, "never"));
		listener.arrivals().await?.len().xpect_eq(0);
		server.server().say(BEDS, ANN, edit(&by_bob, "nor"));
		listener.arrivals().await?.len().xpect_eq(0);
		let again = server.server().say(BEDS, ANN, edit(&said, "sow now"));
		listener.arrivals().await?.len().xpect_eq(1);
		server.server().say(BEDS, ANN, edit(&again, "nor this"));
		listener.arrivals().await?.len().xpect_eq(0);
		let note = server.server().emit(
			BEDS,
			ANN,
			"org.example.note",
			None,
			json!({ "body": "a note" }),
		);
		listener.arrivals().await?;
		server.server().say(BEDS, ANN, edit(&note, "now said"));
		listener.arrivals().await?.len().xpect_eq(0);
		// 3. taken back
		server.server().redact(BEDS, ANN, &said);
		listener
			.arrival()
			.await?
			.event
			.xpect_eq(PostEvent::Deleted {
				author: Some(actor(ANN)),
				post: MatrixIds::post(&said)?,
			});
		// 4. as a reaction is, which nobody said
		let mut held = server.server();
		let content = json!({ "m.relates_to": {
			"rel_type": "m.annotation", "event_id": root, "key": "👍",
		}});
		let reaction = held.emit(BEDS, ANN, "m.reaction", None, content);
		held.redact(BEDS, ANN, &reaction);
		drop(held);
		listener.arrivals().await?.len().xpect_eq(0);
		OK
	})
	.await;
}

/// What a sync leaves out is read back, in order and once, and a room just
/// joined begins there.
#[beet::test]
async fn misses_nothing() {
	let mock = MatrixMock::new();
	let server = mock.clone();
	run(&mock, async move |scene| {
		let mut listener = Listener::new(&scene).await?;
		for index in 0..7 {
			server
				.server()
				.say(BEDS, ANN, text(&format!("bed {index}")));
		}
		listener
			.arrivals()
			.await?
			.into_iter()
			.map(|arrival| post(arrival).text)
			.collect::<Vec<_>>()
			.xpect_eq(
				(0..7)
					.map(|index| format!("bed {index}"))
					.collect::<Vec<_>>(),
			);
		listener.arrivals().await?.len().xpect_eq(0);
		// said before the account came, and after
		const PLOT: &str = "!plot:example.org";
		let mut held = server.server();
		held.found(PLOT, json!({}), "public", &[ANN]);
		held.say(PLOT, ANN, text("before"));
		held.enter(PLOT, ME);
		held.say(PLOT, ANN, text("after"));
		drop(held);
		post(listener.arrival().await?)
			.text
			.as_str()
			.xpect_eq("after");
		OK
	})
	.await;
}

/// A room that is encrypted is told of once, shown as such, and never written
/// to in the clear.
#[beet::test]
async fn an_encrypted_room_is_left_alone() {
	let mock = MatrixMock::new();
	let server = mock.clone();
	run(&mock, async move |scene| {
		let mut listener = Listener::new(&scene).await?;
		let mut held = server.server();
		held.set(
			BEDS,
			"m.room.encryption",
			json!({
				"algorithm": "m.megolm.v1.aes-sha2",
			}),
		);
		for _ in 0..2 {
			held.emit(
				BEDS,
				ANN,
				"m.room.encrypted",
				None,
				json!({
					"algorithm": "m.megolm.v1.aes-sha2",
					"ciphertext": "AwgAEnACgAkLmt6qF84IK++J7UDH2Za1YVchHyprqTqsg",
				}),
			);
		}
		drop(held);
		let changes = listener.changes().await?;
		changes.len().xpect_eq(2);
		changes[0].id.clone().xpect_eq(changes[1].id.clone());
		matches!(changes[0].event, ChangeEvent::Unread { .. }).xpect_true();
		let threads = scene.handle::<VendorThreads>().await?;
		threads.history(thread(BEDS), None).await?.items[0]
			.text
			.as_str()
			.xpect_contains("encrypted");
		threads
			.send(thread(BEDS), vec!["secret".into()], None, CallToken::mint())
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("encrypted");
		server.acts().len().xpect_eq(0);
		OK
	})
	.await;
}

/// What is sent, changed and taken back, as a room has it.
#[beet::test]
async fn answers_and_revises() {
	let mock = MatrixMock::new();
	let server = mock.clone();
	run(&mock, async move |scene| {
		let threads = scene.handle::<VendorThreads>().await?;
		let root = server.server().say(BEDS, ANN, text("sow?"));
		let last = server.server().say(BEDS, BOB, threaded(&root, "now?"));
		let place = MatrixIds::thread(BEDS, Some(&root))?;
		// 1. in a thread, beneath the last of it, a file with its words
		let pdf = || IntoPost::Bytes {
			media_type: MediaType::Pdf,
			bytes: b"a plan".to_vec(),
			file_stem: Some("beds".into()),
		};
		let ann = format!("**Yes** [@Ann]({}{})", "actor:", actor(ANN));
		let sent = threads
			.send(
				place.clone(),
				vec![ann.into(), pdf(), pdf()],
				None,
				CallToken::mint(),
			)
			.await?;
		sent.len().xpect_eq(2);
		let acts = server.acts();
		acts[0].1.clone().xpect_eq(json!({
			"msgtype": "m.file", "filename": "beds.pdf", "body": "Yes @Ann",
			"format": "org.matrix.custom.html",
			"formatted_body": "<strong>Yes</strong> \
				<a href=\"https://matrix.to/#/@ann:example.org\">Ann</a>",
			"info": { "mimetype": "application/pdf", "size": 6 },
			"url": "mxc://example.org/up_0",
			"m.mentions": { "user_ids": [ANN] },
			"m.relates_to": {
				"rel_type": "m.thread", "event_id": root,
				"is_falling_back": true, "m.in_reply_to": { "event_id": last },
			},
		}));
		acts[1].1["body"].xpect_eq(json!("beds.pdf"));
		acts[1].1["m.mentions"].xpect_eq(json!({}));
		// 2. other words, the file the same and nobody rung again
		let words = format!("No [@Ann]({}{})", "actor:", actor(ANN));
		threads.edit(place.clone(), sent[0].clone(), words).await?;
		let edited = server.acts()[2].1.clone();
		edited["m.mentions"].xpect_eq(json!({}));
		edited["body"].xpect_eq(json!("* No @Ann"));
		let next = &edited["m.new_content"];
		next["body"].xpect_eq(json!("No @Ann"));
		next["url"].xpect_eq(json!("mxc://example.org/up_0"));
		next["m.mentions"].xpect_eq(json!({ "user_ids": [ANN] }));
		next["m.relates_to"].xpect_eq(Json::Null);
		// 3. the thread as it now reads, what it hangs from first
		let mut read = Vec::new();
		let mut page = None;
		loop {
			let found = threads.history(place.clone(), page).await?;
			read.splice(0..0, found.items);
			match found.next {
				Some(next) => page = Some(next),
				None => break,
			}
		}
		read.iter()
			.map(|post| PostMarkup::parse(&post.text).to_plain())
			.collect::<Vec<_>>()
			.xpect_eq(vec![
				"sow?".to_string(),
				"now?".into(),
				"No @Ann".into(),
				String::new(),
			]);
		// 4. read as far as each
		for id in [&root, &last] {
			threads
				.mark_read(place.clone(), MatrixIds::post(id)?)
				.await?;
		}
		// 5. taken back, its edit with it
		threads.delete(place.clone(), sent[0].clone()).await?;
		server.server().redacted.len().xpect_eq(2);
		// 6. a file another client sent without saying its name is still
		// that file once it has a caption
		let plain = server.server().say(
			BEDS,
			ME,
			json!({
				"msgtype": "m.file", "body": "plan.pdf",
				"url": "mxc://example.org/beds",
			}),
		);
		threads
			.edit(thread(BEDS), MatrixIds::post(&plain)?, "the plan".into())
			.await?;
		let next = server.acts().pop().unwrap().1["m.new_content"].clone();
		next["body"].xpect_eq(json!("the plan"));
		next["filename"].xpect_eq(json!("plan.pdf"));
		// 7. an edit is not itself edited
		let edited = server.server().say(BEDS, ME, edit(&plain, "again"));
		threads
			.edit(thread(BEDS), MatrixIds::post(&edited)?, "never".into())
			.await
			.xpect_err();
		// 8. another's words are left as they are
		threads
			.edit(place, MatrixIds::post(&last)?, "never".into())
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("another");
		OK
	})
	.await;
}

/// Refused before anything is made: a file too large, words too many once they
/// are written, and a room that goes on as another.
#[beet::test]
async fn refuses_what_would_not_go() {
	let mock = MatrixMock::new();
	let server = mock.clone();
	run(&mock, async move |scene| {
		let threads = scene.handle::<VendorThreads>().await?;
		let send = |room: &str, post: IntoPost| {
			threads.send(thread(room), vec![post], None, CallToken::mint())
		};
		let large = IntoPost::Bytes {
			media_type: MediaType::Pdf,
			bytes: vec![0; 1_001],
			file_stem: None,
		};
		let refused = send(BEDS, large).await.unwrap_err();
		refused.downcast_ref::<VendorThreadError>().xpect_eq(Some(
			&VendorThreadError::FileTooLarge {
				limit: 1_000,
				found: 1_001,
			},
		));
		let refused = send(BEDS, format!("**a**{}", "&".repeat(11_990)).into())
			.await
			.unwrap_err();
		matches!(
			refused.downcast_ref::<VendorThreadError>(),
			Some(VendorThreadError::TooLong { .. })
		)
		.xpect_true();
		server.acts().len().xpect_eq(0);
		let refused = send("!old:example.org", "hello".into()).await;
		refused
			.unwrap_err()
			.downcast_ref::<VendorThreadError>()
			.xpect_eq(Some(&VendorThreadError::Moved { to: thread(BEDS) }));
		// whoever sends a file says where it is, which is no other call
		for reference in ["mxc://example.org/../../v3/sync", "https://e.org/a"]
		{
			threads
				.read_file(VendorFile {
					reference: reference.into(),
					name: None,
					media_type: None,
					size: None,
				})
				.await
				.xpect_err();
		}
		OK
	})
	.await;
}

/// The conversation there is with somebody is the one opened, where they are
/// still in it, one that can be read before one that is encrypted.
#[beet::test]
async fn opens_the_room_there_is() {
	let mock = MatrixMock::new();
	let server = mock.clone();
	run(&mock, async move |scene| {
		let threads = scene.handle::<VendorThreads>().await?;
		threads
			.open(actor(ANN))
			.await?
			.id
			.xpect_eq(thread(WITH_ANN));
		server.acts().len().xpect_eq(0);
		let encrypted = json!({ "algorithm": "m.megolm.v1.aes-sha2" });
		server
			.server()
			.set(WITH_ANN, "m.room.encryption", encrypted);
		threads
			.open(actor(ANN))
			.await?
			.id
			.xpect_eq(thread(WITH_ANN));
		let mut held = server.server();
		held.found("!other:example.org", json!({}), "invite", &[ANN, ME]);
		held.direct = Some((
			0,
			json!({
				ANN: [WITH_ANN, "!gone:example.org", "!other:example.org"],
			}),
		));
		drop(held);
		threads
			.open(actor(ANN))
			.await?
			.id
			.xpect_eq(thread("!other:example.org"));
		// one that goes on as another is that other, listed or not
		let mut held = server.server();
		held.found("!next:example.org", json!({}), "invite", &[ANN, ME]);
		let moved = json!({
			"body": "moved", "replacement_room": "!next:example.org",
		});
		held.set("!other:example.org", "m.room.tombstone", moved);
		drop(held);
		threads
			.open(actor(ANN))
			.await?
			.id
			.xpect_eq(thread("!next:example.org"));
		// with somebody new, and kept beside the others
		let opened = threads.open(actor(BOB)).await?;
		let room = MatrixIds::place(&opened.id)?.room;
		let direct = server.server().direct.clone().unwrap().1;
		direct[BOB].xpect_eq(json!([room]));
		direct[ANN].as_array().unwrap().len().xpect_eq(3);
		threads.open(actor(ME)).await.xpect_err();
		OK
	})
	.await;
}

/// `room` asks the account into it, as a conversation with Bob.
fn invite(server: &MatrixMock, room: &str) {
	let mut held = server.server();
	if held.state(room, held.stream.len()).is_empty() {
		held.found(room, json!({}), "invite", &[BOB]);
	}
	let state = vec![
		json!({
			"type": "m.room.member", "sender": BOB, "state_key": BOB,
			"content": { "membership": "join", "displayname": "Bob" },
		}),
		json!({
			"type": "m.room.member", "sender": BOB, "state_key": ME,
			"content": { "membership": "invite", "is_direct": true },
		}),
	];
	let place = held.stream.len();
	held.invited.insert(room.into(), (place, state));
}

/// An invitation is listed, and joined as the conversation it says it is, by
/// the routes a scene names.
#[beet::test]
async fn answers_an_invitation() {
	const NEW: &str = "!new:example.org";
	const SPAM: &str = "!spam:example.org";
	const ROUTES: &str = r#"
<MatrixAccount bx:ref="garden" name="garden" homeserver="https://matrix.example.org" secret="GARDEN_MATRIX"/>
<Router>
	<Matrix account=$entity:garden verbs=["matrix", "matrix/join", "matrix/leave"]/>
</Router>
"#;
	let mock = MatrixMock::new();
	let server = mock.clone();
	MockTransport::new(mock)
		.run(ROUTES, |scene| async move {
			let world = scene.world();
			let router = world
				.with_state::<Query<Entity, With<Router>>, _>(|query| {
					query.iter().next()
				})
				.await
				.unwrap();
			let router = world.entity(router);
			let ask = |request: Request| {
				let router = router.clone();
				async move {
					let answer = router.exchange(request).await;
					let answer = answer.into_result().await?;
					answer.body.into_bytes().await
				}
			};
			// 1. listed
			invite(&server, NEW);
			let invites = ask(Request::get("matrix/invites")).await?;
			serde_json::from_slice::<Vec<MatrixInvite>>(&invites)?.xpect_eq(
				vec![MatrixInvite {
					thread: thread(NEW),
					name: Some("Bob".into()),
					from: Some(actor(BOB)),
					direct: true,
				}],
			);
			// 2. joined
			let join = Request::post("matrix/join")
				.with_param("room", thread(NEW).as_str());
			serde_json::from_slice::<VendorThread>(&ask(join).await?)?
				.xpect_eq(VendorThread {
					id: thread(NEW),
					name: Some("Bob".into()),
					kind: VendorThreadKind::Direct,
				});
			let direct = server.server().direct.clone().unwrap().1;
			direct.xpect_eq(json!({ ANN: [WITH_ANN], BOB: [NEW] }));
			// 3. refused, and left
			invite(&server, SPAM);
			for room in [SPAM, NEW] {
				let path = format!("matrix/leave/{}", thread(room));
				ask(Request::post(path)).await?;
			}
			let held = server.server();
			held.invited.len().xpect_eq(0);
			held.is_in(NEW).xpect_false();
			OK
		})
		.await
		.unwrap();
}

/// Whoever is asked to consent is told which room, and by whom.
#[beet::test]
async fn shows_which_room() {
	let mock = MatrixMock::new();
	let server = mock.clone();
	run(&mock, async move |scene| {
		let tag = scene
			.world()
			.with_state::<Query<Entity, With<MatrixClient>>, _>(|query| {
				query.iter().next()
			})
			.await
			.unwrap();
		let tag = scene.world().entity(tag);
		invite(&server, "!new:example.org");
		let join = |room: &str| {
			let request = Request::post("join").with_param("room", room);
			tag.call_detached(MatrixJoin::describe.into_action(), request)
		};
		join("!new:example.org").await?.as_str().xpect_eq(
			"`garden`, joining the room `Bob` `@bob:example.org` asks \
			 `garden` into",
		);
		join("#news:example.org").await?.as_str().xpect_eq(
			"`garden`, joining the room `#news:example.org`, which did not \
			 ask it",
		);
		let leave = |room: &str| {
			let request = Request::post("leave")
				.with_param("thread", thread(room).as_str());
			tag.call_detached(MatrixLeave::describe.into_action(), request)
		};
		leave(BEDS)
			.await?
			.as_str()
			.xpect_eq("`garden`, leaving the room `Allotment`");
		leave("!new:example.org")
			.await?
			.as_str()
			.xpect_eq("`garden`, refusing to join `!new:example.org`");
		OK
	})
	.await;
}

/// Joining and leaving are done or not done, however a reply is lost.
#[beet::test(timeout_ms = 30_000)]
async fn joins_and_leaves_once() {
	const NEW: &str = "!new:example.org";
	let mock = MatrixMock::new();
	let server = mock.clone();
	run(&mock, async move |scene| {
		let link = scene.own::<crate::link::MatrixLink>().await?;
		let checks = ContractChecks::new(&scene.mock);
		let leaves = |is_in: bool| {
			let server = server.clone();
			move |_: usize| -> Reply {
				let mut held = server.server();
				if held.is_in(NEW) && !is_in {
					let content = json!({ "membership": "leave" });
					held.emit(NEW, ME, "m.room.member", Some(ME), content);
				}
				drop(held);
				match is_in {
					true => server.server().enter(NEW, ME),
					false => invite(&server, NEW),
				}
				Box::pin(async { OK })
			}
		};
		let holds = |is_in: bool| {
			let server = server.clone();
			move |_: usize| -> Reply<bool> {
				let holds = server.server().is_in(NEW) == is_in;
				Box::pin(async move { holds.xok() })
			}
		};
		checks
			.settles(
				"matrix/join",
				leaves(false),
				|_| {
					let link = link.clone();
					Box::pin(async move { link.join(NEW).await })
				},
				holds(true),
			)
			.await?;
		checks
			.settles(
				"matrix/leave",
				leaves(true),
				|_| {
					let link = link.clone();
					Box::pin(async move { link.leave(&thread(NEW)).await })
				},
				holds(false),
			)
			.await
	})
	.await;
}

/// `examples/chatbot.bsx` with a scripted model: whoever writes is answered,
/// once.
#[beet::test(timeout_ms = 10_000)]
async fn a_person_is_answered() {
	const CHATBOT: &str = r#"
<MatrixAccount bx:ref="garden" name="garden" homeserver="https://matrix.example.org" secret="GARDEN_MATRIX"/>
<Router>
	<ChangeRoutes/>
	<Matrix account=$entity:garden watch=["posts"] {PostArrivals}/>
	<Route path="changes/posts/:product/:account/:thread" {(
		VendorThreadRoute,
		MountThreadStore{path:"threads/{product}/{account}/{thread}"},
		HoldThread{source:Document("templates/VendorThread.bsx")}
	)}/>
</Router>
"#;
	let mock = MatrixMock::new();
	let server = mock.clone();
	MockTransport::new(mock)
		.run(CHATBOT, |scene| async move {
			let router = scene
				.scripted_thread(include_str!(
					"../examples/templates/VendorThread.bsx"
				))
				.await?;
			let poll = || Request::get("changes/poll");
			// the feed begins from now
			router.exchange(poll()).await.into_result().await?;
			scene.mock.happen(MockEvent::Arrives {
				resource: "posts".into(),
			});
			router.exchange(poll()).await.into_result().await?;
			let sent = || {
				server
					.acts()
					.into_iter()
					.filter(|(path, _)| path.contains(" send "))
					.collect::<Vec<_>>()
			};
			for _ in 0..500 {
				if !sent().is_empty() {
					break;
				}
				time_ext::sleep_millis(10).await;
			}
			// nothing else is said by asking again
			router.exchange(poll()).await.into_result().await?;
			let sent = sent();
			sent.len().xpect_eq(1);
			sent[0].0.as_str().xpect_contains(WITH_ANN);
			sent[0].1["body"]
				.as_str()
				.unwrap()
				.xpect_contains("when do I sow?");
			OK
		})
		.await
		.unwrap();
}
