//! [`MockMonday`], a user's boards at monday, and the suites run over it.
//!
//! Written from the pages of monday's
//! [API reference](https://developer.monday.com/api-reference/reference/about-the-api-reference)
//! cited where each is followed. It answers a document by the field it asks
//! for, with the arguments that field is given, and nothing the document does
//! not name.
use crate::client::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

const BOARD: &str = "1234567890";
/// A second, whose columns are few and named otherwise.
const PLAIN: &str = "1234567891";
/// One whose items take their values from those within them.
const MULTI_LEVEL: &str = "1234567892";
/// One that is a document.
const DOCUMENT: &str = "1234567893";
const USER: &str = "48202303";
const OTHER: &str = "48202304";
/// Of a user and of a team.
const SHARED: &str = "331";
const GONE: &str = "48202305";
const DONE: &str = "1";
const STUCK: &str = "2";
/// How many items make three pages.
const MANY: usize = MondayClient::ITEMS as usize * 2 + 5;
/// How many groups each board has.
const GROUPS: usize = 2;
/// The other board's own item.
const AWAY: &str = "9001";
/// The token, as [`MockTransport`] is given it.
const TOKEN: &str = "eyJhbGciOiJIUzI1NiJ9.exampletoken";

/// A clone is the same account.
#[derive(Clone, Default)]
struct MockMonday(Arc<Mutex<MockAccount>>);

struct MockAccount {
	items: Vec<MockItem>,
	/// What each key was answered, by
	/// [idempotency](https://developer.monday.com/api-reference/docs/idempotency).
	kept: HashMap<String, Json>,
	/// The items each cursor has left.
	cursors: Vec<Vec<SmolStr>>,
	/// How many ids and times have been made.
	made: i64,
	/// The operations asked for, in order.
	asked: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
struct MockItem {
	id: SmolStr,
	board: &'static str,
	/// Its group's place on the board.
	group: usize,
	name: String,
	is_active: bool,
	/// The id of a label.
	status: Option<i64>,
	/// The value a date column was given.
	due: Json,
	people: Vec<Json>,
	updated: Timestamp,
	/// What its description was given, a block for each line.
	description: Option<Vec<String>>,
}

impl MockItem {
	fn new(id: impl Into<SmolStr>, board: &'static str, name: &str) -> Self {
		Self {
			id: id.into(),
			board,
			group: 0,
			name: name.into(),
			is_active: true,
			status: None,
			due: Json::Null,
			people: default(),
			updated: Timestamp::parse_rfc3339("2026-03-20T12:00:00Z").unwrap(),
			description: None,
		}
	}
}

/// What a request comes to, or the error of it.
type MockAnswer = Result<Json, Json>;

fn text<'a>(value: &'a Json, key: &str) -> &'a str {
	value[key].as_str().unwrap_or_default()
}

/// By
/// [error handling](https://developer.monday.com/api-reference/docs/error-handling).
fn error(code: &str, message: &str) -> Json {
	json!({
		"message": message,
		"extensions": { "code": code, "error_data": {} },
	})
}

fn invalid(message: &str) -> Json { error("InvalidArgumentException", message) }

/// A label of the `settings` of a
/// [status column](https://developer.monday.com/api-reference/reference/status).
fn label(id: i64, index: i64, label: &str, is_done: bool) -> Json {
	json!({
		"id": id,
		"label": label,
		"color": 1,
		"index": index,
		"is_deactivated": label == "Dropped",
		"is_done": is_done,
	})
}

fn labels(board: &str) -> Vec<Json> {
	match board {
		BOARD => vec![
			label(1, 2, "Done", true),
			label(0, 0, "Working on it", false),
			label(2, 1, "Stuck", false),
			label(5, 5, "", false),
			label(7, 6, "Dropped", false),
		],
		PLAIN => vec![label(3, 0, "Open", false)],
		_ => Vec::new(),
	}
}

fn column(id: &str, title: &str, kind: &str, settings: Json) -> Json {
	json!({
		"id": id,
		"title": title,
		"type": kind,
		"archived": title == "Old status",
		"settings": settings,
	})
}

/// By [boards](https://developer.monday.com/api-reference/reference/boards).
fn board(id: &str) -> Option<Json> {
	let settings = json!({ "labels": labels(id) });
	let (name, columns) = match id {
		BOARD => ("Garden", vec![
			column("name", "Name", "name", json!({})),
			column("status_old", "Old status", "status", json!({})),
			column("person", "Owner", "people", json!({})),
			column("status", "Status", "status", settings),
			column(
				"priority",
				"Priority",
				"status",
				json!({ "labels": [
					label(4, 0, "High", false),
				]}),
			),
			column("date4", "Due date", "date", json!({})),
		]),
		PLAIN => ("Kitchen", vec![
			column("name", "Name", "name", json!({})),
			column("color_mk1", "Stage", "status", settings),
		]),
		MULTI_LEVEL => ("Roadmap", Vec::new()),
		DOCUMENT => ("Notes", Vec::new()),
		_ => return None,
	};
	json!({
		"id": id,
		"name": name,
		"type": match id { DOCUMENT => "document", _ => "board" },
		"hierarchy_type": match id {
			MULTI_LEVEL => "multi_level",
			_ => "classic",
		},
		"columns": columns,
	})
	.xsome()
}

/// By [users](https://developer.monday.com/api-reference/reference/users) and
/// [teams](https://developer.monday.com/api-reference/reference/teams).
fn people(kind: &str) -> Vec<Json> {
	match kind {
		"team" => vec![json!({ "id": SHARED, "name": "Growers" })],
		_ => vec![
			json!({ "id": USER, "name": "Wren Example", "kind": "admin" }),
			json!({ "id": OTHER, "name": "Robin Example", "kind": "member" }),
			json!({ "id": SHARED, "name": "Example, Lark", "kind": "guest" }),
			json!({ "id": "7001", "name": "Helper", "kind": "agent_member" }),
		],
	}
}

impl Default for MockAccount {
	fn default() -> Self {
		let mut items = (1..=MANY)
			.map(|index| {
				let mut item = MockItem::new(
					format!("{}", 2_000 + index),
					BOARD,
					&format!("Task {index}"),
				);
				item.status = match index % 5 {
					0 => Some(1),
					1 => Some(0),
					2 => Some(5),
					_ => None,
				};
				item
			})
			.collect::<Vec<_>>();
		items[0].due = json!({ "date": "2026-07-01", "time": "09:00:00" });
		items[0].people = vec![
			json!({ "id": USER, "kind": "person" }),
			json!({ "id": SHARED, "kind": "team" }),
			json!({ "id": SHARED, "kind": "person" }),
			json!({ "id": "7001", "kind": "agent" }),
			json!({ "id": GONE, "kind": "person" }),
		];
		// none of these is a task of the board
		items.push(MockItem::new(AWAY, PLAIN, "Elsewhere"));
		Self {
			items,
			kept: default(),
			cursors: default(),
			made: 0,
			asked: default(),
		}
	}
}

/// One field a document asks for, and what its arguments come to.
struct MockField(HashMap<String, Json>);

impl MockField {
	/// The field `name` of `document`, `None` where it is not asked for.
	///
	/// An argument is a variable, a list of one, or a word of the document's
	/// own.
	fn of(document: &str, name: &str, variables: &Json) -> Option<Self> {
		let start = document
			.match_indices(&format!("{name}("))
			.map(|(index, _)| index)
			.find(|index| {
				document[..*index]
					.chars()
					.next_back()
					.is_some_and(char::is_whitespace)
			})?;
		let within = &document[start + name.len() + 1..];
		let within = &within[..within.find(')')?];
		let words = within
			.split([' ', ',', '[', ']', '{', '}'])
			.filter(|word| !word.is_empty())
			.collect::<Vec<_>>();
		let mut arguments = HashMap::default();
		let mut name = None::<&str>;
		for word in words {
			if let Some(word) = word.strip_suffix(':') {
				name = Some(word);
				arguments.insert(word.to_string(), json!(null));
				continue;
			}
			let value = match word.strip_prefix('$') {
				Some(variable) => variables[variable].clone(),
				None => json!(word),
			};
			arguments.insert(name?.to_string(), value);
		}
		Self(arguments).xsome()
	}

	/// The argument `name`, null where it is left out.
	fn get(&self, name: &str) -> Json {
		self.0.get(name).cloned().unwrap_or_default()
	}

	fn text(&self, name: &str) -> String {
		self.get(name).as_str().unwrap_or_default().to_string()
	}

	/// Refuse an argument its page does not document.
	fn allow(&self, names: &[&str]) -> Result<(), Json> {
		match self.0.keys().find(|name| !names.contains(&name.as_str())) {
			Some(name) => Err(error(
				"argumentNotAccepted",
				&format!("Field doesn't accept argument '{name}'"),
			)),
			None => Ok(()),
		}
	}

	/// The items of the page asked for by number, from 1.
	fn page(&self, items: Vec<Json>, most: i64) -> MockAnswer {
		let (Some(limit), Some(page)) =
			(self.get("limit").as_i64(), self.get("page").as_i64())
		else {
			return Err(invalid("limit and page are numbers"));
		};
		if !(1..=most).contains(&limit) || page < 1 {
			return Err(invalid("limit is too large"));
		}
		items
			.into_iter()
			.skip(((page - 1) * limit) as usize)
			.take(limit as usize)
			.collect::<Vec<_>>()
			.xmap(Json::from)
			.xok()
	}
}

impl MockAccount {
	/// A time after every other it has given, to the second as monday tells it.
	fn time(&mut self) -> Timestamp {
		self.made += 1;
		Timestamp::from_secs(Timestamp::now().secs() + self.made)
	}

	fn index(&self, id: &str) -> Option<usize> {
		self.items
			.iter()
			.position(|item| item.id == id && item.is_active)
	}

	/// By [items](https://developer.monday.com/api-reference/reference/items),
	/// and the pages of what each column holds.
	fn item(&self, item: &MockItem) -> Json {
		let status = labels(item.board)
			.into_iter()
			.find(|label| label["id"].as_i64() == item.status);
		let held = status
			.as_ref()
			.map(|label| text(label, "label"))
			.filter(|label| !label.is_empty());
		let status = json!({
			"id": match item.board { PLAIN => "color_mk1", _ => "status" },
			"index": item.status,
			"label": held,
			"is_done": status.as_ref().map(|label| label["is_done"].clone()),
			"value": item.status
				.map(|index| json!({ "index": index }).to_string()),
		});
		let priority = json!({
			"id": "priority", "index": 4, "label": "High", "is_done": false,
			"value": r#"{"index":4}"#,
		});
		let person = json!({
			"id": "person",
			"persons_and_teams": item.people,
			"value": json!({ "personsAndTeams": item.people }).to_string(),
		});
		let date = json!({
			"id": "date4",
			"value": match &item.due {
				Json::Null => Json::Null,
				due => json!(due.to_string()),
			},
		});
		let columns = match item.board {
			PLAIN => vec![status],
			_ => vec![person, priority, status, date],
		};
		let description = item.description.as_ref().map(|lines| {
			let blocks = lines
				.iter()
				.map(|line| {
					// "the API will return payloads in a slightly different
					// format using escaped JSON", by
					// https://developer.monday.com/api-reference/reference/blocks
					let content = json!({
						"alignment": "left",
						"direction": "ltr",
						"deltaFormat": [
							{ "insert": line, "attributes": { "bold": true } },
							{ "insert": "\n" },
						],
					});
					json!({
						"id": "7f8c145-989f-48bb-b7f8-dc8f91690g42",
						"type": "normal text",
						"content": content.to_string(),
					})
				})
				.collect::<Vec<_>>();
			json!({ "id": "5501", "blocks": blocks })
		});
		json!({
			"id": item.id,
			"name": item.name,
			"state": match item.is_active {
				true => "active",
				false => "archived",
			},
			"updated_at": item.updated.format_iso8601_secs(),
			"url": format!(
				"https://example.monday.com/boards/{}/pulses/{}",
				item.board, item.id
			),
			"board": { "id": item.board },
			"column_values": columns,
			"description": description,
		})
	}

	/// The next `limit` of `ids`, by
	/// [items page](https://developer.monday.com/api-reference/reference/items-page).
	fn page(&mut self, mut ids: Vec<SmolStr>, limit: Json) -> MockAnswer {
		let limit = limit
			.as_u64()
			.filter(|limit| (1..=500).contains(limit))
			.ok_or_else(|| invalid("limit must be at most 500"))?;
		let left = ids.split_off(ids.len().min(limit as usize));
		let cursor = (!left.is_empty()).then(|| {
			self.cursors.push(left);
			format!("MSw{}", self.cursors.len() - 1)
		});
		let items = ids
			.iter()
			.filter_map(|id| self.index(id))
			.map(|index| self.item(&self.items[index]))
			.collect::<Vec<_>>();
		json!({ "cursor": cursor, "items": items }).xok()
	}

	/// The items of `board` as `query` has them, by
	/// [its types](https://developer.monday.com/api-reference/reference/items-page-other-types).
	fn query(&self, board: &str, query: &Json) -> Result<Vec<SmolStr>, Json> {
		let mut items = self
			.items
			.iter()
			.filter(|item| item.board == board && item.is_active)
			.collect::<Vec<_>>();
		for rule in query["rules"].as_array().into_iter().flatten() {
			let is_known = matches!(
				(text(rule, "column_id"), text(rule, "operator")),
				("status" | "color_mk1", "not_any_of")
			);
			let labels = rule["compare_value"].as_array();
			let (true, Some(labels)) = (is_known, labels) else {
				return Err(invalid("the rule is of no column"));
			};
			items.retain(|item| {
				!labels.iter().any(|label| {
					label.is_i64() && label.as_i64() == item.status
				})
			});
		}
		for order in query["order_by"].as_array().into_iter().flatten() {
			if *order
				!= json!({ "column_id": "__last_updated__", "direction": "desc" })
			{
				return Err(invalid("the order is of no column"));
			}
			// "within each group", by
			// https://developer.monday.com/api-reference/reference/items-page
			items.sort_by_key(|item| {
				(item.group, core::cmp::Reverse(item.updated))
			});
		}
		items
			.into_iter()
			.map(|item| item.id.clone())
			.collect::<Vec<_>>()
			.xok()
	}

	/// Write the JSON of several columns over an item, by
	/// [column types](https://developer.monday.com/api-reference/reference/column-types-reference).
	fn write(&mut self, index: usize, values: &Json) -> Result<(), Json> {
		let wrong = |message: &str| Err(error("ColumnValueException", message));
		let Some(Ok(Json::Object(values))) =
			values.as_str().map(serde_json::from_str::<Json>)
		else {
			return wrong("column_values is a string of JSON");
		};
		let time = self.time();
		let mut item = self.items[index].clone();
		for (column, value) in values {
			match (item.board, column.as_str()) {
				(_, "name") => match value.as_str() {
					Some(name) if name.len() > 255 => {
						return Err(error("ItemNameTooLongException", "255"));
					}
					Some(name) if !name.is_empty() => item.name = name.into(),
					// "silently ignores the update", by
					// https://developer.monday.com/api-reference/reference/name
					_ => {}
				},
				(BOARD, "status") | (PLAIN, "color_mk1") => {
					let id = value["index"].as_i64();
					let is_label = labels(item.board)
						.iter()
						.any(|label| label["id"].as_i64() == id);
					if !value.is_null() && !is_label {
						return wrong("This status label doesn't exist");
					}
					item.status = id;
				}
				(BOARD, "date4") => {
					let day = value["date"].as_str();
					let is_day =
						day.is_some_and(|day| Date::parse(day).is_ok());
					let time = value["time"].as_str();
					if (!value.is_null() && !is_day)
						|| time.is_some_and(|time| time.len() != 8)
					{
						return wrong(
							"invalid value, please check our API documentation",
						);
					}
					item.due = match day {
						Some(day) => json!({
							"date": day,
							"time": time,
							"changed_at": "2026-03-20T12:00:00.000Z",
						}),
						None => Json::Null,
					};
				}
				(BOARD, "person") => {
					let people = value["personsAndTeams"]
						.as_array()
						.cloned()
						.unwrap_or_default();
					let is_known = people.iter().all(|person| {
						let kind = text(person, "kind");
						people_of(kind).any(|id| {
							person["id"].as_u64() == id.parse::<u64>().ok()
						})
					});
					if !is_known {
						return Err(error("InvalidUserIdException", "no user"));
					}
					item.people = people
						.iter()
						.map(|person| {
							json!({
								"id": person["id"].to_string(),
								"kind": person["kind"],
							})
						})
						.collect();
				}
				_ => {
					return Err(error(
						"InvalidColumnIdException",
						"This column ID doesn't exist for the board",
					));
				}
			}
		}
		item.updated = time;
		self.items[index] = item;
		Ok(())
	}

	fn create(
		&mut self,
		board: &str,
		name: &str,
		values: &Json,
	) -> Result<usize, Json> {
		let Some(board) =
			[BOARD, PLAIN].into_iter().find(|held| *held == board)
		else {
			return Err(error("InvalidBoardIdException", "no board"));
		};
		self.made += 1;
		let id = format!("{}", 100_000 + self.made);
		self.items.push(MockItem::new(id, board, name));
		let index = self.items.len() - 1;
		if let Err(err) = self.write(index, values) {
			self.items.pop();
			return Err(err);
		}
		index.xok()
	}

	/// The fields `document` asks for, by the name each is answered under.
	fn answer(&mut self, document: &str, variables: &Json) -> MockAnswer {
		let field = |name: &str| MockField::of(document, name, variables);
		let mut data = json!({});
		if document.contains("{ me {") {
			data["me"] = people("person")[0].clone();
		}
		// 1. boards, and the items of each
		if let Some(boards) = field("boards") {
			boards.allow(&["ids", "limit", "page"])?;
			data["boards"] = match boards.get("ids") {
				Json::Null => boards.page(
					[BOARD, PLAIN, MULTI_LEVEL, DOCUMENT]
						.into_iter()
						.filter_map(board)
						.collect(),
					500,
				)?,
				id => id
					.as_str()
					.and_then(board)
					.into_iter()
					.collect::<Vec<_>>()
					.into(),
			};
			if let Some(page) = field("items_page")
				&& !data["boards"][0].is_null()
			{
				page.allow(&["limit", "query_params"])?;
				let ids =
					self.query(&boards.text("ids"), &page.get("query_params"))?;
				// by https://developer.monday.com/api-reference/reference/groups
				if document.contains("groups {") {
					let mut groups = Vec::new();
					for group in 0..GROUPS {
						let within = ids
							.iter()
							.filter(|id| {
								self.index(id).is_some_and(|index| {
									self.items[index].group == group
								})
							})
							.cloned()
							.collect();
						let items_page =
							self.page(within, page.get("limit"))?;
						groups.push(json!({ "items_page": items_page }));
					}
					data["boards"][0]["groups"] = groups.into();
				} else {
					data["boards"][0]["items_page"] =
						self.page(ids, page.get("limit"))?;
				}
			}
		}
		if let Some(page) = field("next_items_page") {
			page.allow(&["limit", "cursor"])?;
			let ids = page
				.text("cursor")
				.strip_prefix("MSw")
				.and_then(|cursor| cursor.parse::<usize>().ok())
				.and_then(|cursor| self.cursors.get(cursor).cloned())
				.ok_or_else(|| invalid("the cursor is of no page"))?;
			data["next_items_page"] = self.page(ids, page.get("limit"))?;
		}
		if let Some(items) = field("items") {
			items.allow(&["ids", "exclude_nonactive"])?;
			data["items"] = self
				.index(&items.text("ids"))
				.map(|index| self.item(&self.items[index]))
				.into_iter()
				.collect::<Vec<_>>()
				.into();
		}
		// 2. people
		for (name, kind) in [("users", "person"), ("teams", "team")] {
			let is_included = variables[format!("has_{name}")] != false;
			if document.contains(&format!("{name} {{")) {
				data[name] = people(kind).into();
				continue;
			}
			let Some(field) = field(name).filter(|_| is_included) else {
				continue;
			};
			field.allow(&[
				"ids",
				"limit",
				"page",
				"status",
				"user_kind",
				"in",
			])?;
			data[name] = match field.get("ids") {
				Json::Null => field.page(people(kind), 1_000)?,
				ids => people(kind)
					.into_iter()
					.filter(|person| {
						ids.as_array()
							.is_some_and(|ids| ids.contains(&person["id"]))
					})
					.collect::<Vec<_>>()
					.into(),
			};
		}
		// 3. writes, each of an item that is there
		let found = |account: &Self, field: &MockField| {
			let index = account.index(&field.text("item_id"));
			index.ok_or_else(|| error("ResourceNotFoundException", "no item"))
		};
		if let Some(create) = field("create_item") {
			create.allow(&["board_id", "item_name", "column_values"])?;
			let index = self.create(
				&create.text("board_id"),
				&create.text("item_name"),
				&create.get("column_values"),
			)?;
			data["task"] = self.item(&self.items[index]);
		}
		if let Some(change) = field("change_multiple_column_values") {
			change.allow(&["board_id", "item_id", "column_values"])?;
			let index = found(self, &change)?;
			if self.items[index].board != change.text("board_id") {
				return Err(error("InvalidBoardIdException", "another board"));
			}
			self.write(index, &change.get("column_values"))?;
			data["task"] = self.item(&self.items[index]);
		}
		if let Some(describe) = field("set_item_description_content") {
			describe.allow(&["item_id", "markdown"])?;
			let index = found(self, &describe)?;
			let lines = describe
				.text("markdown")
				.lines()
				.map(str::to_string)
				.collect();
			self.items[index].description = Some(lines);
			data["set_item_description_content"] =
				json!({ "success": true, "error": null });
		}
		if let Some(archive) = field("archive_item") {
			archive.allow(&["item_id"])?;
			let index = found(self, &archive)?;
			self.items[index].is_active = false;
			data["archive_item"] = json!({ "id": self.items[index].id });
		}
		Self::select(&data, document).xok()
	}

	/// `value` with no field `document` does not name.
	fn select(value: &Json, document: &str) -> Json {
		let is_named = |key: &str| {
			document
				.split(|char: char| {
					!char.is_ascii_alphanumeric() && char != '_'
				})
				.any(|word| word == key)
		};
		match value {
			Json::Array(items) => items
				.iter()
				.map(|item| Self::select(item, document))
				.collect(),
			Json::Object(fields) => fields
				.iter()
				// a column's settings are one value
				.filter(|(key, _)| is_named(key))
				.map(|(key, value)| {
					let value = match key.as_str() {
						"settings" => value.clone(),
						_ => Self::select(value, document),
					};
					(key.clone(), value)
				})
				.collect::<serde_json::Map<_, _>>()
				.into(),
			value => value.clone(),
		}
	}
}

/// The ids of a kind of person, an agent being a user by another kind.
fn people_of(kind: &str) -> impl Iterator<Item = String> {
	let is_agent = kind == "agent";
	people(kind)
		.into_iter()
		.filter(move |person| {
			text(person, "kind").starts_with("agent") == is_agent
		})
		.map(|person| text(&person, "id").to_string())
}

impl MockMonday {
	fn account(&self) -> MutexGuard<'_, MockAccount> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	fn response(status: u16, body: Json) -> Response {
		Response::from_status_body(
			StatusCode::new(status),
			body.to_string(),
			MediaType::Json,
		)
	}

	fn refused(status: u16, code: &str, message: &str) -> Response {
		Self::response(status, json!({ "errors": [error(code, message)] }))
	}
}

impl VendorMock for MockMonday {
	fn install(&self, app: &mut App) { app.add_plugins(MondayPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			// 1. what every request must say
			let header = |name: &str| parts.headers.first_raw(name);
			if header("authorization") != Some(TOKEN) {
				return Self::refused(401, "Unauthorized", "Not Authenticated")
					.xok();
			}
			if header("api-version") != Some("2026-10") {
				return Self::refused(
					400,
					"API_VERSION_REQUIRED",
					"API-Version header is required",
				)
				.xok();
			}
			let body =
				serde_json::from_slice::<Json>(&body.into_bytes().await?)?;
			let mut account = this.account();
			account.asked.push(text(&body, "operationName").into());
			// 2. what a key was answered before
			let key = header("idempotency-key")
				.filter(|_| text(&body, "query").starts_with("mutation"));
			if let Some(kept) = key.and_then(|key| account.kept.get(key)) {
				return Self::response(200, kept.clone())
					.with_header("idempotency-replayed", "true")
					.xok();
			}
			// 3. the answer
			let answer =
				account.answer(text(&body, "query"), &body["variables"]);
			let answer = match answer {
				Ok(data) => json!({ "data": data }),
				Err(error) => json!({ "data": [], "errors": [error] }),
			};
			if let Some(key) = key {
				account.kept.insert(key.into(), answer.clone());
			}
			Self::response(200, answer).xok()
		})
	}

	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		match refusal {
			MockRefusal::LapsedToken => {
				Self::refused(401, "Unauthorized", "Not Authenticated")
			}
			MockRefusal::Forbidden => Self::refused(
				200,
				"UserUnauthorizedException",
				"User unauthorized to perform action",
			),
			// by its rate limits
			MockRefusal::Throttled { wait } => {
				let mut error =
					error("COMPLEXITY_BUDGET_EXHAUSTED", "Complexity budget");
				error["extensions"]["retry_in_seconds"] = json!(wait.as_secs());
				Self::response(429, json!({ "errors": [error] }))
					.with_header("retry-after", &wait.as_secs().to_string())
			}
			MockRefusal::QuotaSpent => Self::refused(
				429,
				"DAILY_LIMIT_EXCEEDED",
				"Daily limit exceeded",
			),
			// what is not there is left out
			MockRefusal::NotFound => Self::response(
				200,
				json!({ "data": { "boards": [], "items": [] } }),
			),
			MockRefusal::Unavailable => Self::refused(
				500,
				"INTERNAL_SERVER_ERROR",
				"Internal server error",
			),
			// a personal token has every scope, and what a cursor past its
			// hour is answered is told nowhere
			MockRefusal::RefusedScope | MockRefusal::CursorExpired => {
				return None;
			}
		}
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut account = self.account();
		match event {
			MockEvent::Arrives { .. } => {
				account.create(BOARD, "Newcomer", &json!("{}")).unwrap();
			}
			MockEvent::Changes { .. } => {
				account.write(1, &json!(r#"{"name":"Changed"}"#)).unwrap();
			}
			MockEvent::Vanishes { .. } => {
				account.items[2].is_active = false;
			}
		}
	}
}

mod test {
	use super::*;

	fn transport(mock: &MockMonday) -> MockTransport {
		MockTransport::new(mock.clone()).with_secret("monday", TOKEN)
	}

	/// The account, and what `product` says of it.
	fn scene(product: &str) -> String {
		format!(
			r#"<MondayAccount bx:ref="monday" name="workshop" secret="monday"/>
			<Monday account=$entity:monday {product}/>"#
		)
	}

	fn board_id(id: &str) -> TaskBoardId { TaskBoardId::parse(id).unwrap() }

	fn task_of(board: &str, id: &str) -> TaskRef {
		TaskRef::new(board_id(board), TaskId::parse(id).unwrap()).unwrap()
	}

	fn task(id: &str) -> TaskRef { task_of(BOARD, id) }

	/// Run `func` over the tasks of `mock`, its tag saying `product` as well.
	async fn with_tasks(
		mock: &MockMonday,
		product: &str,
		func: impl 'static + Send + AsyncFnOnce(TaskTracker) -> Result,
	) {
		transport(mock)
			.run(
				&scene(&format!(r#"verbs=["tasks"] {product}"#)),
				async move |scene| {
					func(scene.handle::<TaskTracker>().await?).await
				},
			)
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_tasks() {
		let mock = MockMonday::default();
		let ids = TaskMockIds {
			board: board_id(BOARD),
			tasks: mock.account().items[..MANY]
				.iter()
				.map(|item| task(&item.id))
				.collect(),
			status: TaskStatusId::parse(STUCK).unwrap(),
			assignee: AssigneeId::parse(OTHER).unwrap(),
		};
		transport(&mock)
			.run(&scene(r#"verbs=["tasks"]"#), async move |scene| {
				let tasks = scene.handle::<TaskTracker>().await?;
				TaskTracker::run(tasks, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	/// The statuses are the labels in the board's own order, those nobody may
	/// choose left out, and what is no board of tasks is not listed.
	#[beet::test]
	async fn reads_a_board() {
		with_tasks(&MockMonday::default(), "", async |tasks| {
			tasks
				.statuses(board_id(BOARD))
				.await?
				.into_iter()
				.map(|status| (status.name.to_string(), status.done))
				.collect::<Vec<_>>()
				.xpect_eq(vec![
					("Working on it".into(), Some(false)),
					("Stuck".into(), Some(false)),
					("Done".into(), Some(true)),
				]);
			let boards = tasks.boards(None).await?;
			boards.items.len().xpect_eq(2);
			boards.next.xpect_none();
			tasks
				.statuses(board_id(MULTI_LEVEL))
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("a multi-level board");
			tasks
				.statuses(board_id(DOCUMENT))
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("is a document");
			OK
		})
		.await;
	}

	/// Everybody is called by name, a team not taken for the user of its id and
	/// one the account no longer knows by an id.
	#[beet::test]
	async fn reads_a_task() {
		with_tasks(&MockMonday::default(), "", async |tasks| {
			let first = tasks.task(task("2001")).await?.unwrap();
			first
				.due
				.xpect_eq(PrecisionDate::parse("2026-07-01T09:00:00Z").ok());
			first
				.modified
				.format_iso8601_secs()
				.xpect_eq("2026-03-20T12:00:00Z");
			first
				.assignees
				.iter()
				.map(|assignee| {
					(assignee.id.to_string(), assignee.name.to_string())
				})
				.collect::<Vec<_>>()
				.xpect_eq(vec![
					(USER.into(), "Wren Example".into()),
					(format!("team-{SHARED}"), "Growers".into()),
					(SHARED.into(), "Example, Lark".into()),
					("agent-7001".into(), "Helper".into()),
					(GONE.into(), GONE.into()),
				]);
			// and each can be written back
			let ids = first
				.assignees
				.iter()
				.take(4)
				.map(|assignee| assignee.id.clone())
				.collect();
			tasks
				.apply(task("2001"), TaskOp::SetAssignees(ids))
				.await?
				.assignees
				.xpect_eq(first.assignees[..4].to_vec());
			// the label with no words is none
			tasks.task(task("2002")).await?.unwrap().status.xpect_none();
			OK
		})
		.await;
	}

	/// Done is a label, taken where there is one to take and asked for where
	/// there are several.
	#[beet::test]
	async fn marks_done_by_its_label() {
		with_tasks(&MockMonday::default(), "", async |tasks| {
			let done = tasks.apply(task("2001"), TaskOp::SetDone(true)).await?;
			done.done.xpect_true();
			done.status.unwrap().id.as_str().xpect_eq(DONE);
			tasks
				.apply(task("2001"), TaskOp::SetDone(false))
				.await
				.unwrap_err()
				.downcast_ref::<TaskError>()
				.unwrap()
				.to_string()
				.xpect_contains("Working on it, Stuck");
			// one that says so already keeps its label
			let open =
				tasks.apply(task("2006"), TaskOp::SetDone(false)).await?;
			open.status.unwrap().name.as_str().xpect_eq("Working on it");
			// no label of this board does
			tasks
				.apply(task_of(PLAIN, AWAY), TaskOp::SetDone(true))
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("no label");
			OK
		})
		.await;
	}

	/// A board with no column of a kind says so where one is needed, and reads
	/// without it.
	#[beet::test]
	async fn says_what_a_board_lacks() {
		with_tasks(&MockMonday::default(), "", async |tasks| {
			let away = task_of(PLAIN, AWAY);
			tasks.task(away.clone()).await?.unwrap().due.xpect_none();
			let day = PrecisionDate::parse("2026-07-01")?;
			tasks
				.apply(away, TaskOp::SetDue(Some(day)))
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("no date column");
			let query = TaskQuery {
				board: board_id(PLAIN),
				open_only: true,
			};
			tasks.tasks(query, None).await?.items.len().xpect_eq(1);
			OK
		})
		.await;
	}

	/// The column a tag names is read in place of the first.
	#[beet::test]
	async fn reads_the_column_named() {
		let mock = MockMonday::default();
		with_tasks(&mock, r#"status_column="Priority""#, async |tasks| {
			let first = tasks.task(task("2001")).await?.unwrap();
			first.status.unwrap().name.as_str().xpect_eq("High");
			tasks
				.statuses(board_id(PLAIN))
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("no status column titled `Priority`");
			OK
		})
		.await;
	}

	/// What is not on the board is no task of it, and is left as it was.
	#[beet::test]
	async fn refuses_what_is_not_its_boards() {
		let mock = MockMonday::default();
		let account = mock.clone();
		with_tasks(&mock, "", async move |tasks| {
			let before = account.account().items.clone();
			tasks.task(task(AWAY)).await?.xpect_none();
			tasks
				.apply(task(AWAY), TaskOp::SetTitle("Here".into()))
				.await
				.xpect_err();
			tasks.remove(task(AWAY)).await.xpect_err();
			tasks.description(task(AWAY)).await.xpect_err();
			let status = TaskStatusId::parse("7")?;
			tasks
				.apply(task("2001"), TaskOp::SetStatus(status))
				.await
				.unwrap_err()
				.downcast_ref::<TaskError>()
				.unwrap()
				.to_string()
				.xpect_contains("Working on it, Stuck, Done");
			tasks
				.task(task("2001\"}"))
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("which is digits");
			// which would be answered as if it were done
			tasks
				.apply(task("2001"), TaskOp::SetTitle(" ".into()))
				.await
				.xpect_err();
			account.account().items.clone().xpect_eq(before);
			OK
		})
		.await;
	}

	/// A description is told a line for each of its blocks, and is nothing
	/// where nobody wrote one.
	#[beet::test]
	async fn reads_a_description() {
		let mock = MockMonday::default();
		mock.account().items[0].description =
			Some(vec!["Before noon.".into(), "Bring gloves.".into()]);
		with_tasks(&mock, "", async |tasks| {
			tasks
				.description(task("2001"))
				.await?
				.xpect_eq("Before noon.\nBring gloves.");
			tasks.description(task("2002")).await?.xpect_eq("");
			OK
		})
		.await;
	}

	fn watched() -> String {
		scene(&format!(r#"boards=["{BOARD}"] watch=["tasks"]"#))
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn feeds_its_changes() {
		transport(&MockMonday::default())
			.run(&watched(), async move |scene| {
				let feed = scene.feed("tasks").await?;
				ChangeChecks::new(&scene.mock).feed(&feed).await
			})
			.await
			.unwrap();
	}

	/// monday sorts the items of each group apart, so one changed in a later
	/// group is found however many stand still above it.
	#[beet::test(timeout_ms = 30_000)]
	async fn finds_a_change_in_a_later_group() {
		let mock = MockMonday::default();
		mock.account().items[MANY - 1].group = 1;
		let account = mock.clone();
		transport(&mock)
			.run(&watched(), async move |scene| {
				let feed = scene.feed("tasks").await?;
				feed.pass().await?.landed.xpect_eq(0);
				account
					.account()
					.write(MANY - 1, &json!(r#"{"name":"Changed"}"#))
					.unwrap();
				feed.pass().await?.landed.xpect_eq(1);
				OK
			})
			.await
			.unwrap();
	}

	/// A poll is one call however large the board, and more only while what it
	/// reads is new.
	#[beet::test(timeout_ms = 30_000)]
	async fn asks_no_more_than_it_needs() {
		let mock = MockMonday::default();
		let account = mock.clone();
		transport(&mock)
			.run(&watched(), async move |scene| {
				let feed = scene.feed("tasks").await?;
				feed.pass().await?.landed.xpect_eq(0);
				let asked =
					|| core::mem::take(&mut account.account().asked).join(" ");
				asked();
				feed.pass().await?;
				asked().xpect_eq("ListChanged");
				let count = MondayClient::ITEMS as usize + 1;
				for _ in 0..count {
					account.happen(MockEvent::Arrives {
						resource: "tasks".into(),
					});
				}
				feed.pass().await?.landed.xpect_eq(count as u64);
				asked().xpect_eq("ListChanged ListMoreChanged");
				OK
			})
			.await
			.unwrap();
	}
}
