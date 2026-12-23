//! [`MockTrello`], a member's boards at Trello, and the suites run over it.
//!
//! Written from Trello's
//! [OpenAPI schema](https://developer.atlassian.com/cloud/trello/swagger.v3.json),
//! named below as the schema, and the pages of its
//! [guides](https://developer.atlassian.com/cloud/trello/guides/rest-api/api-introduction/)
//! cited where each is followed.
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
use std::sync::PoisonError;

const BOARD: &str = "54a17d76d4a5072e3931736b";
/// A second, with nothing on it.
const EMPTY: &str = "54a17d76d4a5072e39317000";
const TODO: &str = "54a17e9db559f0356ce022e4";
const DOING: &str = "54a17e9db559f0356ce022e5";
/// Archived, with a card in it that is not.
const OLD: &str = "54a17e9db559f0356ce022e6";
const MEMBER: &str = "5191197f9433cf5507006338";
const OTHER: &str = "5191197f9433cf5507006339";
/// How many cards make three pages of a thousand, the middle one all done.
const MANY: usize = 2_005;
/// How many cards are made in each second, as copying a board makes them.
const PER_SECOND: usize = 7;

/// A clone is the same account.
#[derive(Clone, Default)]
struct MockTrello(Arc<Mutex<MockAccount>>);

struct MockAccount {
	/// As the schema has one, the first made first.
	cards: Vec<Json>,
	lists: Vec<Json>,
	/// The first made first.
	actions: Vec<Json>,
	webhooks: Vec<Json>,
	/// How many ids have been made.
	made: usize,
	/// When it was made, in seconds. Its clock stands there but for `ahead`, so
	/// what a test has happen in one second never falls across two.
	started: i64,
	/// How far ahead its clock is, for what happens over a while.
	ahead: i64,
}

/// A status and a body, text where it is no JSON.
type MockAnswer = (StatusCode, Json);

fn text<'a>(value: &'a Json, key: &str) -> &'a str {
	value[key].as_str().unwrap_or_default()
}

fn not_found() -> MockAnswer {
	(
		StatusCode::NOT_FOUND,
		json!("The requested resource was not found."),
	)
}

fn invalid(what: &str) -> MockAnswer {
	(
		StatusCode::BAD_REQUEST,
		json!(format!("invalid value for {what}")),
	)
}

/// By [object ids](https://developer.atlassian.com/cloud/trello/guides/rest-api/api-introduction/#paging),
/// "you can actually derive the Card creation date from the Card ID".
fn id_at(secs: i64, count: usize) -> String {
	format!("{secs:08x}{count:016x}")
}

fn made(id: &str) -> i64 { i64::from_str_radix(&id[..8], 16).unwrap() }

/// Long before the mock is made.
fn start() -> i64 {
	Timestamp::parse_rfc3339("2026-01-01T00:00:00Z")
		.unwrap()
		.secs()
}

fn card(id: &str, name: &str, list: &str) -> Json {
	json!({
		"id": id,
		"name": name,
		"desc": "",
		"closed": false,
		"idBoard": BOARD,
		"idList": list,
		"idMembers": [],
		"due": null,
		"dueComplete": false,
		"dateLastActivity": "2026-02-03T04:05:06.789Z",
		"url": format!("https://trello.com/c/{id}/card"),
		"cardRole": null,
	})
}

impl Default for MockAccount {
	fn default() -> Self {
		let list = |id: &str, name: &str, pos: i64, closed: bool| {
			json!({
				"id": id, "name": name, "pos": pos, "closed": closed,
				"idBoard": BOARD,
			})
		};
		let mut cards = (1..=MANY)
			.map(|index| {
				let id = id_at(start() + (index / PER_SECOND) as i64, index);
				let mut card = card(&id, &format!("Card {index}"), TODO);
				// the thousand before the last page read, and a few besides
				card["dueComplete"] =
					json!(index <= MANY - 1_000 || index % 5 == 0);
				if index == MANY {
					card["idMembers"] = json!([OTHER]);
					card["due"] = json!("2026-07-01T09:00:00.000Z");
				}
				card
			})
			.collect::<Vec<_>>();
		// none of these is a task a board shows
		let mut other = |name: &str, list: &str, key: &str, value: Json| {
			let mut card =
				card(&id_at(start() + 9_000, cards.len()), name, list);
			card[key] = value;
			cards.push(card);
		};
		other("Archived", TODO, "closed", json!(true));
		other("A line", TODO, "cardRole", json!("separator"));
		other("On an archived list", OLD, "closed", json!(false));
		Self {
			cards,
			lists: vec![
				list(OLD, "Old", 1, true),
				list(DOING, "Doing", 65_535, false),
				list(TODO, "To do", 16_384, false),
			],
			actions: vec![json!({
				"id": id_at(start(), 0),
				"type": "createBoard",
				"data": { "board": { "id": BOARD, "name": "Garden" } },
			})],
			webhooks: default(),
			made: 0,
			started: Timestamp::now().secs(),
			ahead: 0,
		}
	}
}

impl MockAccount {
	/// An id made now.
	fn id(&mut self) -> String {
		self.made += 1;
		id_at(self.started + self.ahead, self.made)
	}

	fn members() -> Json {
		json!([
			{ "id": MEMBER, "fullName": "Wren Example", "username": "wren" },
			{ "id": OTHER, "fullName": "", "username": "robin" },
		])
	}

	fn act(&mut self, kind: &str, data: Json) {
		let mut data = data;
		data["board"] = json!({ "id": BOARD, "name": "Garden" });
		let id = self.id();
		self.actions
			.push(json!({ "id": id, "type": kind, "data": data }));
	}

	fn is_open(&self, list: &str) -> bool {
		self.lists
			.iter()
			.any(|held| text(held, "id") == list && held["closed"] == false)
	}

	/// The page of what is held a request asks for, the last made first.
	///
	/// "These parameters operate on the creation date", which an id gives to
	/// the second.
	fn page<'a>(
		items: impl DoubleEndedIterator<Item = &'a Json>,
		params: &RequestParams,
		default: usize,
	) -> Vec<Json> {
		let secs = |name: &str| {
			params.get(name).map(|text| match text.len() == 24 {
				true => made(text),
				false => Timestamp::parse_rfc3339(text).unwrap().secs(),
			})
		};
		let limit = params
			.get("limit")
			.map_or(default, |text| text.parse().unwrap())
			.min(1_000);
		let (since, before) = (secs("since"), secs("before"));
		items
			.rev()
			.filter(|item| {
				let made = made(text(item, "id"));
				since.is_none_or(|since| made > since)
					&& before.is_none_or(|before| made < before)
			})
			.take(limit)
			.cloned()
			.collect()
	}

	/// `card` with what the
	/// [nested resources](https://developer.atlassian.com/cloud/trello/guides/rest-api/nested-resources/)
	/// a request asks for add.
	fn nested(&self, mut card: Json, params: &RequestParams) -> Json {
		if params.get("members") == Some("true") {
			let ids = card["idMembers"].as_array().cloned().unwrap_or_default();
			card["members"] = Self::members()
				.as_array()
				.unwrap()
				.iter()
				.filter(|member| ids.contains(&member["id"]))
				.cloned()
				.collect();
		}
		if params.get("list") == Some("true") {
			card["list"] = self
				.lists
				.iter()
				.find(|list| list["id"] == card["idList"])
				.cloned()
				.unwrap_or_default();
		}
		card
	}

	/// The fields of one card a request names, else those
	/// [get a card](https://developer.atlassian.com/cloud/trello/rest/api-group-cards/#api-cards-id-get)
	/// lists as its defaults, `dueComplete` and `cardRole` not among them. Its
	/// id and what is nested in it come either way.
	fn fields(card: Json, params: &RequestParams) -> Json {
		const DEFAULTS: &str = "badges,checkItemStates,closed,\
			dateLastActivity,desc,descData,due,start,idBoard,idChecklists,\
			idLabels,idList,idMembers,idShort,idAttachmentCover,\
			manualCoverAttachment,labels,name,pos,shortUrl,url";
		let named = params.get("fields").unwrap_or(DEFAULTS);
		if named == "all" {
			return card;
		}
		card.as_object()
			.cloned()
			.unwrap_or_default()
			.into_iter()
			.filter(|(key, _)| {
				["id", "members", "list"].contains(&key.as_str())
					|| named.split(',').any(|name| name == key.as_str())
			})
			.collect::<serde_json::Map<_, _>>()
			.into()
	}

	/// By
	/// [actions of a board](https://developer.atlassian.com/cloud/trello/rest/api-group-boards/#api-boards-boardid-actions-get).
	///
	/// With no `filter` only comments and moves between lists are listed, by
	/// [nested actions](https://developer.atlassian.com/cloud/trello/guides/rest-api/nested-resources/#actions-nested-resource).
	fn list_actions(&self, params: &RequestParams) -> MockAnswer {
		let filter = params
			.get("filter")
			.unwrap_or("commentCard,updateCard:idList");
		let actions = self.actions.iter().filter(|action| {
			let kind = text(action, "type");
			filter
				.split(',')
				.any(|wanted| match wanted.split_once(':') {
					None => wanted == "all" || wanted == kind,
					// ie `updateList:closed`
					Some((wanted, field)) => {
						wanted == kind
							&& !action["data"]["old"][field].is_null()
					}
				})
		});
		(StatusCode::OK, Self::page(actions, params, 50).into())
	}

	/// By [boards](https://developer.atlassian.com/cloud/trello/rest/api-group-boards/).
	fn board(
		&self,
		board: &str,
		path: &[&str],
		params: &RequestParams,
	) -> MockAnswer {
		if board != BOARD {
			return match (board, path) {
				(EMPTY, _) => (StatusCode::OK, json!([])),
				_ => not_found(),
			};
		}
		match path {
			["actions"] => self.list_actions(params),
			["members"] => (StatusCode::OK, Self::members()),
			["lists"] => {
				let is_all = params.get("filter") == Some("all");
				let lists = self
					.lists
					.iter()
					.filter(|list| is_all || list["closed"] == false)
					.cloned()
					.collect();
				(StatusCode::OK, lists)
			}
			// "cards in lists that are not closed"
			["cards", "visible"] => {
				let visible = self.cards.iter().filter(|card| {
					card["closed"] == false
						&& self.is_open(text(card, "idList"))
				});
				let cards = Self::page(visible, params, 1_000)
					.into_iter()
					.map(|card| self.nested(card, params))
					.collect();
				(StatusCode::OK, cards)
			}
			_ => not_found(),
		}
	}

	/// Write what a body says over the card at `index`, and tell of it.
	fn write_card(&mut self, index: usize, body: &Json) -> MockAnswer {
		if let Some(list) = body["idList"].as_str()
			&& !self.is_open(list)
		{
			return invalid("idList");
		}
		let mut old = json!({});
		for (key, value) in body.as_object().cloned().unwrap_or_default() {
			let card = &mut self.cards[index];
			let value = match (key.as_str(), value.as_str()) {
				// kept to the millisecond
				("due", Some(due)) => {
					let Some(due) = Timestamp::parse_rfc3339(due) else {
						return invalid("due");
					};
					json!(due.format_iso8601())
				}
				_ => value,
			};
			old[&key] = core::mem::replace(&mut card[&key], value);
		}
		let card = self.cards[index].clone();
		self.act("updateCard", json!({ "card": card, "old": old }));
		(StatusCode::OK, card)
	}

	/// By [cards](https://developer.atlassian.com/cloud/trello/rest/api-group-cards/).
	fn cards(
		&mut self,
		method: HttpMethod,
		path: &[&str],
		params: &RequestParams,
		body: Json,
	) -> MockAnswer {
		let index = path.first().and_then(|id| {
			self.cards.iter().position(|card| text(card, "id") == *id)
		});
		match (method, path, index) {
			(HttpMethod::Post, [], _) => {
				let list = text(&body, "idList").to_string();
				if !self.is_open(&list) {
					return invalid("idList");
				}
				let id = self.id();
				self.cards.push(card(&id, "", &list));
				let answer = self.write_card(self.cards.len() - 1, &body);
				if let Some(action) = self.actions.last_mut() {
					action["type"] = json!("createCard");
				}
				answer
			}
			(HttpMethod::Get, [_], Some(index)) => {
				let card = self.nested(self.cards[index].clone(), params);
				(StatusCode::OK, Self::fields(card, params))
			}
			(HttpMethod::Put, [_], Some(index)) => {
				self.write_card(index, &body)
			}
			_ => not_found(),
		}
	}

	/// By
	/// [webhooks](https://developer.atlassian.com/cloud/trello/guides/rest-api/webhooks/).
	fn webhooks(
		&mut self,
		method: HttpMethod,
		path: &[&str],
		body: Json,
	) -> MockAnswer {
		let index = path.first().and_then(|id| {
			self.webhooks
				.iter()
				.position(|webhook| text(webhook, "id") == *id)
		});
		match (method, index) {
			(HttpMethod::Post, None) => {
				let is_held = self.webhooks.iter().any(|held| {
					held["callbackURL"] == body["callbackURL"]
						&& held["idModel"] == body["idModel"]
				});
				if is_held {
					return invalid("callbackURL");
				}
				let mut webhook = body;
				webhook["id"] = json!(self.id());
				webhook["active"] = json!(true);
				self.webhooks.push(webhook.clone());
				(StatusCode::OK, webhook)
			}
			(HttpMethod::Put, Some(index)) => {
				self.webhooks[index]["active"] = body["active"].clone();
				(StatusCode::OK, self.webhooks[index].clone())
			}
			(HttpMethod::Delete, Some(index)) => {
				self.webhooks.remove(index);
				(StatusCode::OK, json!({ "_value": null }))
			}
			_ => not_found(),
		}
	}

	fn answer(
		&mut self,
		method: HttpMethod,
		path: &[&str],
		params: &RequestParams,
		body: Json,
	) -> MockAnswer {
		match path {
			["members", "me"] => (StatusCode::OK, Self::members()[0].clone()),
			["members", "me", "boards"] => (
				StatusCode::OK,
				json!([
					{ "id": BOARD, "name": "Garden" },
					{ "id": EMPTY, "name": "Kitchen" },
				]),
			),
			["boards", board, path @ ..] => self.board(board, path, params),
			["cards", path @ ..] => self.cards(method, path, params, body),
			["webhooks", path @ ..] => self.webhooks(method, path, body),
			["tokens", token, "webhooks"] if *token == TOKEN => {
				(StatusCode::OK, self.webhooks.clone().into())
			}
			_ => not_found(),
		}
	}
}

impl MockTrello {
	fn account(&self) -> MutexGuard<'_, MockAccount> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	fn response((status, body): MockAnswer) -> Response {
		match body {
			Json::String(text) => {
				Response::from_status_body(status, text, MediaType::Text)
			}
			body => Response::from_status_body(
				status,
				body.to_string(),
				MediaType::Json,
			),
		}
	}
}

impl VendorMock for MockTrello {
	fn install(&self, app: &mut App) { app.add_plugins(TrelloPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let is_signed = parts.headers.first_raw("authorization")
				== Some(format!(
					r#"OAuth oauth_consumer_key="YOURAPIKEY", oauth_token="{TOKEN}""#
				))
				.as_deref();
			if !is_signed {
				let refused = (StatusCode::UNAUTHORIZED, json!("invalid key"));
				return Self::response(refused).xok();
			}
			let body = match body.into_bytes().await? {
				body if body.is_empty() => Json::Null,
				body => serde_json::from_slice(&body)?,
			};
			let path = parts
				.path()
				.iter()
				// the version
				.skip(1)
				.map(SmolStr::as_str)
				.filter(|segment| !segment.is_empty())
				.collect::<Vec<_>>();
			let params = parts.url().params();
			this.account()
				.answer(*parts.method(), &path, params, body)
				.xmap(Self::response)
				.xok()
		})
	}

	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		let answer = match refusal {
			// "a 401 HTTP status and the message: invalid token"
			MockRefusal::LapsedToken => {
				(StatusCode::UNAUTHORIZED, json!("invalid token"))
			}
			// "API will not allow that in this case"
			MockRefusal::Forbidden => (
				StatusCode::FORBIDDEN,
				json!({ "code": "FORBIDDEN", "message": "Not allowed" }),
			),
			// by its rate limits, with no time to wait
			MockRefusal::Throttled { .. } => (
				StatusCode::TOO_MANY_REQUESTS,
				json!({
					"error": "API_TOKEN_LIMIT_EXCEEDED",
					"message": "Rate limit exceeded",
				}),
			),
			MockRefusal::NotFound => not_found(),
			MockRefusal::Unavailable => {
				(StatusCode::SERVICE_UNAVAILABLE, json!(""))
			}
			// a scope is refused as a token is, by a `401`, no quota is
			// documented, and a cursor is a time, which never lapses
			MockRefusal::RefusedScope
			| MockRefusal::QuotaSpent
			| MockRefusal::CursorExpired => return None,
		};
		Self::response(answer).xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut account = self.account();
		match event {
			MockEvent::Arrives { .. } => {
				let (body, params) = (
					json!({ "idList": TODO, "name": "Newcomer" }),
					RequestParams::default(),
				);
				account.cards(HttpMethod::Post, &[], &params, body);
			}
			MockEvent::Changes { .. } => {
				account.write_card(0, &json!({ "name": "Changed" }));
			}
			MockEvent::Vanishes { .. } => {
				account.write_card(1, &json!({ "closed": true }));
			}
		}
	}
}

/// The token, as [`MockTransport`] is given it.
const TOKEN: &str = "ATTAexampletoken";
const APP_SECRET: &str = "exampleappsecret";
const HOOK_URL: &str = "https://example.com/changes/hook/trello";

mod test {
	use super::*;

	fn transport(mock: &MockTrello) -> MockTransport {
		MockTransport::new(mock.clone())
			.with_secret("trello", TOKEN)
			.with_secret("trello_app", APP_SECRET)
	}

	/// The account, and what `product` says of it.
	fn scene(product: &str) -> String {
		format!(
			r#"<TrelloAccount bx:ref="trello" name="workshop" api_key="YOURAPIKEY" secret="trello" hook_secret="trello_app"/>
			<Trello account=$entity:trello {product}/>"#
		)
	}

	fn board(id: &str) -> TaskBoardId { TaskBoardId::parse(id).unwrap() }

	fn task(card: &Json) -> TaskRef {
		TaskRef::new(
			board(text(card, "idBoard")),
			TaskId::parse(text(card, "id")).unwrap(),
		)
		.unwrap()
	}

	#[beet::test(timeout_ms = 120_000)]
	async fn keeps_tasks() {
		let mock = MockTrello::default();
		let ids = TaskMockIds {
			board: board(BOARD),
			tasks: mock.account().cards[..MANY].iter().map(task).collect(),
			status: TaskStatusId::parse(DOING).unwrap(),
			assignee: AssigneeId::parse(MEMBER).unwrap(),
		};
		transport(&mock)
			.run(&scene(r#"verbs=["tasks"]"#), async move |scene| {
				let tasks = scene.handle::<TaskTracker>().await?;
				TaskTracker::run(tasks, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	/// What a board does not show is no task of it, however it is asked for.
	#[beet::test]
	async fn shows_what_its_board_does() {
		let mock = MockTrello::default();
		let account = mock.clone();
		transport(&mock)
			.run(&scene(r#"verbs=["tasks"]"#), async move |scene| {
				let tasks = scene.handle::<TaskTracker>().await?;
				let cards = account.account().cards.clone();
				for card in &cards[MANY..] {
					tasks.task(task(card)).await?.xpect_none();
				}
				let moved =
					TaskRef::new(board(EMPTY), task(&cards[0]).id().clone())?;
				tasks.task(moved).await?.xpect_none();
				// its lists as the board has them, an archived one left out
				tasks
					.statuses(board(BOARD))
					.await?
					.into_iter()
					.map(|status| status.name)
					.collect::<Vec<_>>()
					.xpect_eq(vec![SmolStr::from("To do"), "Doing".into()]);
				// one who gave no name goes by their username
				let last = tasks.task(task(&cards[MANY - 1])).await?.unwrap();
				last.assignees[0].name.as_str().xpect_eq("robin");
				last.done.xpect_true();
				last.due.xpect_eq(
					PrecisionDate::parse("2026-07-01T09:00:00Z").ok(),
				);
				last.modified
					.format_iso8601()
					.xpect_eq("2026-02-03T04:05:06.789Z");
				OK
			})
			.await
			.unwrap();
	}

	/// What Trello would do elsewhere, or answer otherwise, is refused before
	/// it is asked.
	#[beet::test]
	async fn refuses_what_is_not_its_boards() {
		let mock = MockTrello::default();
		let account = mock.clone();
		transport(&mock)
			.run(&scene(r#"verbs=["tasks"]"#), async move |scene| {
				let tasks = scene.handle::<TaskTracker>().await?;
				let card = account.account().cards[0].clone();
				let archived = TaskStatusId::parse(OLD)?;
				tasks
					.apply(task(&card), TaskOp::SetStatus(archived))
					.await
					.unwrap_err()
					.downcast_ref::<TaskError>()
					.cloned()
					.unwrap()
					.to_string()
					.xpect_contains("To do, Doing");
				tasks
					.statuses(board("nC8QJJoZ"))
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains("24 hex digits");
				account.account().cards[0].clone().xpect_eq(card);
				OK
			})
			.await
			.unwrap();
	}

	/// The marks of a description are Trello's, and its words are the task's.
	#[beet::test]
	async fn describes_in_plain_text() {
		let mock = MockTrello::default();
		mock.account().cards[0]["desc"] =
			json!("Water the **beds**, by [the plan](https://example.com).");
		let first = task(&mock.account().cards[0]);
		transport(&mock)
			.run(&scene(r#"verbs=["tasks"]"#), async move |scene| {
				scene
					.handle::<TaskTracker>()
					.await?
					.description(first)
					.await?
					.xpect_eq("Water the beds, by the plan.");
				OK
			})
			.await
			.unwrap();
	}

	fn watched() -> String {
		scene(&format!(r#"boards=["{BOARD}"] watch=["tasks"]"#))
	}

	#[beet::test(timeout_ms = 120_000)]
	async fn feeds_its_changes() {
		transport(&MockTrello::default())
			.run(&watched(), async move |scene| {
				let feed = scene.feed("tasks").await?;
				ChangeChecks::new(&scene.mock).feed(&feed).await
			})
			.await
			.unwrap();
	}

	/// More than a page of actions, many in one second, land once each and
	/// none is passed over. A list archived has the board listed again, as
	/// does more in one second than can be read.
	#[beet::test(timeout_ms = 120_000)]
	async fn follows_a_busy_board() {
		let mock = MockTrello::default();
		let account = mock.clone();
		transport(&mock)
			.run(&watched(), async move |scene| {
				let feed = scene.feed("tasks").await?;
				feed.pass().await?.landed.xpect_eq(0);
				let happen = |event: fn(SmolStr) -> MockEvent| {
					account.happen(event("tasks".into()));
				};
				for index in 0..1_200 {
					account.account().ahead = index / 100;
					happen(|resource| MockEvent::Changes { resource });
				}
				happen(|resource| MockEvent::Vanishes { resource });
				feed.pass().await?.landed.xpect_eq(1_201);
				feed.pass().await?.landed.xpect_eq(1_201);
				// each card still shown, one being archived, and the end of it
				account.account().act(
					"updateList",
					json!({
						"list": { "id": DOING, "closed": true },
						"old": { "closed": false },
					}),
				);
				let listed = MANY as u64;
				for _ in 0..2 {
					feed.pass().await?.landed.xpect_eq(1_201 + listed);
				}
				account.account().ahead = 100;
				for _ in 0..1_100 {
					happen(|resource| MockEvent::Changes { resource });
				}
				// the page of that second read again, for one kept late
				let again = 999;
				for _ in 0..2 {
					feed.pass()
						.await?
						.landed
						.xpect_eq(1_201 + listed * 2 + again);
				}
				OK
			})
			.await
			.unwrap();
	}

	/// What happened before a board was watched is no change to it, whatever
	/// its type.
	#[beet::test]
	async fn begins_after_the_last_action() {
		let mock = MockTrello::default();
		let id = mock.account().cards[0]["id"].clone();
		mock.account()
			.act("createCard", json!({ "card": { "id": id } }));
		transport(&mock)
			.run(&watched(), async move |scene| {
				let feed = scene.feed("tasks").await?;
				feed.pass().await?.landed.xpect_eq(0);
				feed.pass().await?.landed.xpect_eq(0);
				OK
			})
			.await
			.unwrap();
	}

	/// A board nothing has happened on is begun with all the same.
	#[beet::test]
	async fn begins_on_an_empty_board() {
		let scene = scene(&format!(r#"boards=["{EMPTY}"] watch=["tasks"]"#));
		transport(&MockTrello::default())
			.run(&scene, async move |scene| {
				let feed = scene.feed("tasks").await?;
				feed.pass().await?.landed.xpect_eq(0);
				feed.pass().await?.landed.xpect_eq(0);
				OK
			})
			.await
			.unwrap();
	}

	/// A delivery shaped as the
	/// [example](https://developer.atlassian.com/cloud/trello/guides/rest-api/webhooks/#triggering-webhooks),
	/// signed as
	/// [its signatures](https://developer.atlassian.com/cloud/trello/guides/rest-api/webhooks/#webhook-signatures)
	/// are: the body, then the address given.
	fn delivery(action: &Json) -> Request {
		let body = json!({
			"model": { "id": BOARD, "name": "Garden" },
			"action": action,
			"webhook": { "idModel": BOARD, "callbackURL": HOOK_URL },
		})
		.to_string();
		let signed = format!("{body}{HOOK_URL}");
		let mac = HmacSha1::sign(APP_SECRET.as_bytes(), signed.as_bytes());
		Request::post(HOOK_URL)
			.with_header_raw("x-trello-webhook", &BASE64_STANDARD.encode(mac))
			.with_body(body)
	}

	/// What is posted lands under the id a poll would give it, so once.
	#[beet::test]
	async fn takes_its_deliveries() {
		let mock = MockTrello::default();
		let account = mock.clone();
		transport(&mock)
			.run(&watched(), async move |scene| {
				let (hook, feed) =
					(scene.hook().await?, scene.feed("tasks").await?);
				hook.register(Url::parse("https://example.com")?).await?;
				feed.pass().await?.landed.xpect_eq(0);
				account.happen(MockEvent::Arrives {
					resource: "tasks".into(),
				});
				let action = account.account().actions.last().cloned().unwrap();
				ChangeChecks::new(&scene.mock)
					.hook(&hook, MockDeliveries {
						good: delivery(&action),
						old: None,
					})
					.await?;
				feed.state().await?.landed.xpect_eq(1);
				feed.pass().await?.landed.xpect_eq(1);

				// a board not watched, and an action of no task
				let read = async |action: Json| {
					let (parts, body) = delivery(&action).into_parts();
					let body = body.into_bytes().await?;
					hook.hook.read(parts, body).await
				};
				let is_nothing = |delivery: HookDelivery| {
					matches!(
						delivery,
						HookDelivery::Changes(changes) if changes.is_empty()
					)
				};
				let mut elsewhere = action.clone();
				elsewhere["data"]["board"]["id"] = json!(EMPTY);
				is_nothing(read(elsewhere).await?).xpect_true();
				let mut comment = action.clone();
				comment["type"] = json!("commentCard");
				is_nothing(read(comment).await?).xpect_true();
				let mut list = action.clone();
				list["type"] = json!("moveListFromBoard");
				matches!(read(list).await?, HookDelivery::Wake).xpect_true();
				OK
			})
			.await
			.unwrap();
	}

	/// One on each board however often it is asked for, a stopped one started
	/// again, and none but those at the address ended.
	#[beet::test]
	async fn keeps_one_webhook_a_board() {
		let mock = MockTrello::default();
		mock.account().webhooks.push(json!({
			"id": "5f5ea62fd76aa1136003300c", "idModel": BOARD, "active": true,
			"callbackURL": "https://another.example.com/changes/hook/trello",
		}));
		let account = mock.clone();
		let scene =
			scene(&format!(r#"boards=["{BOARD}", "{EMPTY}"] watch=["tasks"]"#));
		transport(&mock)
			.run(&scene, async move |scene| {
				let hook = scene.hook().await?;
				let url = Url::parse(HOOK_URL)?;
				let register = async || {
					hook.hook.register(url.clone(), hook.minted.clone()).await
				};
				register().await?;
				account.account().webhooks[1]["active"] = json!(false);
				register().await?;
				let held = account.account().webhooks.clone();
				held.len().xpect_eq(3);
				held.iter()
					.all(|webhook| webhook["active"] == true)
					.xpect_true();
				hook.hook.unregister(url.clone()).await?;
				let left = account.account().webhooks.clone();
				left.len().xpect_eq(1);
				text(&left[0], "id").xpect_eq("5f5ea62fd76aa1136003300c");
				OK
			})
			.await
			.unwrap();
	}
}
