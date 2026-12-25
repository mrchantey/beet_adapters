//! [`MockNotion`], a workspace of Notion, and the suites run over it.
//!
//! Written from Notion's
//! [API reference](https://developers.notion.com/reference/intro), at the
//! pages cited where each is followed. It refuses what they do not name.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

/// A clone is the same workspace.
#[derive(Clone)]
struct MockNotion(Arc<Mutex<MockWorkspace>>);

struct MockWorkspace {
	sources: Vec<MockSource>,
	pages: Vec<MockPage>,
	/// When the last thing happened.
	clock: Timestamp,
	/// The most a query answers across its pages, by
	/// [query large data sources](https://developers.notion.com/guides/data-apis/query-large-data-sources).
	reach: usize,
	/// Each request, its method and path.
	asked: Vec<String>,
	/// Whether the connection was
	/// [blocked](https://developers.notion.com/reference/request-limits).
	is_blocked: bool,
}

struct MockSource {
	id: String,
	title: &'static str,
	/// By name, each as it is answered.
	schema: BTreeMap<String, Json>,
}

#[derive(Debug, Clone, PartialEq)]
struct MockPage {
	id: String,
	source: String,
	/// The value of each property that has one, under no type.
	held: BTreeMap<String, Json>,
	/// What its unique id counts it as.
	number: usize,
	created: Timestamp,
	edited: Timestamp,
	is_trashed: bool,
	/// Its blocks, each with those within it as `children`.
	blocks: Vec<Json>,
}

/// A status, a code and a message, by
/// [status codes](https://developers.notion.com/reference/status-codes).
type Refused = (u16, &'static str, String);
type MockAnswer = Result<Json, Refused>;

const TOKEN: &str = "ntn_exampletoken";
/// How many rows make three pages.
const MANY: usize = 205;

/// An id as Notion writes one, `family` telling what of.
fn id(family: u32, number: usize) -> String {
	format!("{family:08x}-0000-4000-8000-{number:012x}")
}
fn beds() -> String { id(1, 1) }
fn chores() -> String { id(1, 2) }
/// A board whose dates and people are not to be told apart.
fn trips() -> String { id(1, 3) }
fn wren() -> String { id(3, 1) }
fn lark() -> String { id(3, 2) }

fn invalid(message: impl Into<String>) -> Refused {
	(400, "validation_error", message.into())
}
fn missing() -> Refused {
	let message = "Could not find what was asked for. Make sure the relevant \
		 pages and databases are shared with your connection.";
	(404, "object_not_found", message.into())
}

/// An id with or without its dashes.
fn read_id(text: &str) -> Result<String, Refused> {
	let digits = text.replace('-', "");
	match digits.len() == 32
		&& digits.bytes().all(|digit| digit.is_ascii_hexdigit())
	{
		true => format!(
			"{}-{}-{}-{}-{}",
			&digits[..8],
			&digits[8..12],
			&digits[12..16],
			&digits[16..20],
			&digits[20..]
		)
		.xok(),
		false => Err(invalid(format!("`{text}` should be a valid uuid"))),
	}
}

fn only(body: &Json, known: &[&str]) -> Result<(), Refused> {
	match body
		.as_object()
		.ok_or_else(|| invalid("body should be an object"))?
		.keys()
		.find(|key| !known.contains(&key.as_str()))
	{
		Some(key) => Err(invalid(format!("body.{key} should be not present"))),
		None => Ok(()),
	}
}

/// By [user](https://developers.notion.com/reference/user).
fn user(id: &str) -> Result<Json, Refused> {
	let users = users();
	users
		.into_iter()
		.find(|user| user["id"] == id)
		.ok_or_else(|| invalid(format!("no user `{id}`")))
}

fn users() -> Vec<Json> {
	let person = |id: String, name: Json, email: &str| {
		json!({
			"object": "user",
			"id": id,
			"type": "person",
			"name": name,
			"avatar_url": null,
			"person": { "email": email },
		})
	};
	vec![
		person(wren(), "Wren Example".into(), "wren@example.com"),
		// somebody with no name
		person(lark(), Json::Null, "lark@example.com"),
		json!({
			"object": "user",
			"id": id(3, 3),
			"type": "bot",
			"name": "Helper",
			"avatar_url": null,
			"bot": {},
		}),
	]
}

/// By [property object](https://developers.notion.com/reference/property-object).
fn property(
	id: &str,
	name: &str,
	kind: &str,
	settings: Json,
) -> (String, Json) {
	(
		name.into(),
		json!({
			"id": id,
			"name": name,
			"description": null,
			"type": kind,
			kind: settings,
		}),
	)
}

fn option(id: &str, name: &str) -> Json {
	json!({ "id": id, "name": name, "color": "gray", "description": null })
}

fn status(name: &str, last: &str) -> (String, Json) {
	let group = |id: &str, name: &str, options: &[&str]| json!({ "id": id, "name": name, "color": "gray", "option_ids": options });
	property(
		"s%3Ab",
		name,
		"status",
		json!({
			"default_option": "Not started",
			"options": [
				option("o1", "Not started"),
				option("o/2", "Doing"),
				option("o3", "Waiting"),
				option("o4", "Done"),
			],
			"groups": [
				group("g1", "To-do", &["o1"]),
				group("g2", "In progress", &["o/2", "o3"]),
				group("g3", last, &["o4"]),
			],
		}),
	)
}

fn rich_text(text: &str) -> Json {
	json!({
		"type": "text",
		"text": { "content": text, "link": null },
		"annotations": { "bold": false },
		"plain_text": text,
		"href": null,
	})
}

fn paragraph(text: &str) -> Json {
	let pieces = match text.is_empty() {
		true => json!([]),
		false => json!([rich_text(text)]),
	};
	json!({ "type": "paragraph", "paragraph": { "rich_text": pieces } })
}

impl MockSource {
	fn all() -> Vec<Self> {
		let title = |name: &str| property("title", name, "title", json!({}));
		let plain = |id: &str, name: &str, kind: &str| {
			property(id, name, kind, json!({}))
		};
		vec![
			Self {
				id: beds(),
				title: "Beds, north field",
				schema: [
					title("Crop"),
					plain("n%3D1", "Rows", "number"),
					plain("f%3Ax", "Plants", "formula"),
					property(
						"sel",
						"Season",
						"select",
						json!({ "options": [
						option("c1", "Spring"), option("c2", "Autumn, late"),
					] }),
					),
					property(
						"mul",
						"Needs",
						"multi_select",
						json!({ "options": [
						option("m1", "Shade"), option("m2", "Water"),
					] }),
					),
					plain("day", "Sown", "date"),
					plain("chk", "Netted", "checkbox"),
					plain("txt", "Notes", "rich_text"),
					plain("ppl", "Growers", "people"),
					plain("rel", "Chores", "relation"),
					plain("fil", "Plans", "files"),
					plain("uid", "Label", "unique_id"),
					plain("mde", "Made", "created_time"),
					plain("cnt", "Chore count", "rollup"),
					plain("nam", "Chore names", "rollup"),
				]
				.into(),
			},
			Self {
				id: chores(),
				title: "Chores",
				schema: [
					title("Name"),
					status("Status", "Complete"),
					plain("due", "Due date", "date"),
					plain("dat", "Began", "date"),
					plain("ppl", "Who", "people"),
				]
				.into(),
			},
			Self {
				id: trips(),
				title: "",
				schema: [
					title("Name"),
					status("Stage", "Terminé"),
					plain("out", "Leaves", "date"),
					plain("bak", "Returns", "date"),
				]
				.into(),
			},
		]
	}

	/// By
	/// [data source](https://developers.notion.com/reference/data-source).
	fn answer(&self) -> Json {
		let title = match self.title {
			"" => json!([]),
			title => json!([rich_text(title)]),
		};
		json!({
			"object": "data_source",
			"id": self.id,
			"title": title,
			"description": [],
			"parent": { "type": "database_id", "database_id": id(4, 1) },
			"in_trash": false,
			"properties": self.schema,
		})
	}

	/// The property of this name or id, its name first.
	fn property(&self, named: &str) -> Result<(&String, &Json), Refused> {
		self.schema
			.iter()
			.find(|(name, held)| *name == named || held["id"] == named)
			.ok_or_else(|| {
				invalid(format!(
					"Could not find property with name or id: {named}"
				))
			})
	}

	/// The value `given` as it is kept, by
	/// [page property values](https://developers.notion.com/reference/page-property-values).
	/// A choice there is none of is added, as Notion does.
	fn write(
		&mut self,
		name: &str,
		given: &Json,
	) -> Result<(String, Json), Refused> {
		let (name, property) = self.property(name)?;
		let name = name.clone();
		let kind = property["type"].as_str().unwrap().to_string();
		only(given, &[&kind, "type"])?;
		let Some(value) = given.get(&kind) else {
			return Err(invalid(format!("{name} is expected to be {kind}")));
		};
		let expected = || invalid(format!("{name} is no {kind}: {value}"));
		let list = || value.as_array().ok_or_else(expected);
		let text = |most: usize| match value {
			Json::Null => Ok(Json::Null),
			Json::String(text)
				if !text.is_empty() && text.chars().count() <= most =>
			{
				Ok(value.clone())
			}
			_ => Err(expected()),
		};
		let held = match kind.as_str() {
			"title" | "rich_text" => Self::write_text(value)?,
			"number" if value.is_null() || value.is_number() => value.clone(),
			"checkbox" if value.is_boolean() => value.clone(),
			"url" => text(2_000)?,
			"select" if value.is_null() => Json::Null,
			"select" | "status" => {
				let options =
					property[&kind]["options"].as_array().unwrap().clone();
				if value.is_null() {
					options[0].clone()
				} else {
					self.choose(&name, &kind, &options, value)?
				}
			}
			"multi_select" => {
				let options =
					property[&kind]["options"].as_array().unwrap().clone();
				let mut chosen = Vec::new();
				for value in list()? {
					chosen.push(self.choose(&name, &kind, &options, value)?);
				}
				chosen.into()
			}
			"date" if value.is_null() => Json::Null,
			"date" => {
				only(value, &["start", "end", "time_zone"])?;
				let part = |key: &str| match &value[key] {
					Json::Null => Ok(Json::Null),
					Json::String(text) => match PrecisionDate::parse(text) {
						Ok(PrecisionDate::YearMonthDay(day)) => {
							Ok(day.to_string().into())
						}
						// told back in a zone of its own
						Ok(PrecisionDate::YearMonthDayTime(time)) => Ok(time
							.format_iso8601()
							.replace('Z', "+00:00")
							.into()),
						_ => Err(expected()),
					},
					_ => Err(expected()),
				};
				if value["start"].is_null() {
					return Err(expected());
				}
				json!({
					"start": part("start")?,
					"end": part("end")?,
					"time_zone": null,
				})
			}
			"people" => list()?
				.iter()
				.map(|person| {
					only(person, &["object", "id"])?;
					let id =
						read_id(person["id"].as_str().unwrap_or_default())?;
					match person["object"] == "group" {
						true => Ok(json!({
							"object": "group", "id": id, "name": "Growers",
						})),
						false => user(&id),
					}
				})
				.collect::<Result<Vec<_>, _>>()?
				.into(),
			"relation" => {
				let pages = list()?;
				if pages.len() > 100 {
					return Err(expected());
				}
				value.clone()
			}
			"files" => value.clone(),
			_ => return Err(expected()),
		};
		Ok((name, held))
	}

	fn write_text(value: &Json) -> Result<Json, Refused> {
		let pieces = value
			.as_array()
			.filter(|pieces| pieces.len() <= 100)
			.ok_or_else(|| invalid("text should be an array of at most 100"))?;
		pieces
			.iter()
			.map(|piece| {
				let content =
					piece["text"]["content"].as_str().ok_or_else(|| {
						invalid("text.content should be a string")
					})?;
				match content.encode_utf16().count() <= 2_000 {
					true => Ok(rich_text(content)),
					false => {
						Err(invalid("text.content.length should be ≤ `2000`"))
					}
				}
			})
			.collect::<Result<Vec<_>, _>>()
			.map(Json::from)
	}

	fn choose(
		&mut self,
		name: &str,
		kind: &str,
		options: &[Json],
		wanted: &Json,
	) -> Result<Json, Refused> {
		only(wanted, &["id", "name"])?;
		if let Some(option) = options.iter().find(|option| {
			option["id"] == wanted["id"] || option["name"] == wanted["name"]
		}) {
			return Ok(option.clone());
		}
		match wanted["name"].as_str().filter(|_| kind != "status") {
			Some(new) => {
				let made = option(&format!("new-{new}"), new);
				self.schema.get_mut(name).unwrap()[kind]["options"]
					.as_array_mut()
					.unwrap()
					.push(made.clone());
				Ok(made)
			}
			None => {
				Err(invalid(format!("{kind} option {wanted} does not exist")))
			}
		}
	}
}

impl MockPage {
	/// Whether it is empty, by the kind of what is held.
	fn is_empty(value: &Json) -> bool {
		match value {
			Json::Null => true,
			Json::Array(items) => items.is_empty(),
			_ => false,
		}
	}

	/// What it holds of a property, whole.
	fn value(&self, name: &str, property: &Json) -> Json {
		let kind = property["type"].as_str().unwrap();
		if let Some(held) = self.held.get(name) {
			return held.clone();
		}
		match kind {
			"title" | "rich_text" | "multi_select" | "people" | "relation"
			| "files" => json!([]),
			"checkbox" => json!(false),
			"status" => property["status"]["options"][0].clone(),
			"unique_id" => json!({ "prefix": "BED", "number": self.number }),
			"created_time" => MockWorkspace::minute(self.created).into(),
			"formula" => json!({
				"type": "number",
				"number": self.held.get("Rows")
					.and_then(Json::as_f64)
					.map(|rows| rows * 12.0),
			}),
			"rollup" => self.rollup(name, usize::MAX),
			_ => Json::Null,
		}
	}

	/// A rollup over the first `most` of its chores: how many they are, or
	/// each by its title, which here is its id. By
	/// [rollup](https://developers.notion.com/reference/page-property-values#rollup).
	fn rollup(&self, name: &str, most: usize) -> Json {
		let related = self
			.held
			.get("Chores")
			.and_then(Json::as_array)
			.into_iter()
			.flatten()
			.take(most)
			.map(|page| page["id"].as_str().unwrap_or_default())
			.collect::<Vec<_>>();
		match name {
			"Chore count" => json!({
				"type": "number",
				"number": related.len(),
				"function": "count",
			}),
			_ => json!({
				"type": "array",
				"array": related
					.into_iter()
					.map(|id| json!({ "type": "title", "title": [rich_text(id)] }))
					.collect::<Vec<_>>(),
				"function": "show_original",
			}),
		}
	}

	/// By
	/// [property items](https://developers.notion.com/reference/property-item-object):
	/// one item, else a page of them.
	fn property_item(
		&self,
		name: &str,
		property: &Json,
		parts: &RequestParts,
	) -> MockAnswer {
		let kind = property["type"].as_str().unwrap();
		let item = |kind: &str, held: Json| {
			json!({
				"object": "property_item",
				"id": property["id"],
				"type": kind,
				kind: held,
			})
		};
		let value = self.value(name, property);
		let listed = |held: &Json| {
			held.as_array()
				.expect("only what is listed is asked for")
				.iter()
				.map(|held| item(kind, held.clone()))
				.collect::<Vec<_>>()
		};
		let (items, calculated) = match kind {
			"formula" => return Ok(item(kind, value)),
			"title" | "rich_text" | "people" | "relation" => {
				(listed(&value), json!({}))
			}
			// its values each by itself, a piece of text at a time
			"rollup" if value["type"] == "array" => (
				value["array"]
					.as_array()
					.unwrap()
					.iter()
					.flat_map(|held| held["title"].as_array().unwrap())
					.map(|piece| item("title", piece.clone()))
					.collect(),
				json!({
					"type": "array",
					"array": [],
					"function": "show_original",
				}),
			),
			// what it is worked out from, beside what it came to
			"rollup" => (
				self.held
					.get("Chores")
					.and_then(Json::as_array)
					.into_iter()
					.flatten()
					.map(|held| item("relation", held.clone()))
					.collect(),
				value,
			),
			_ => panic!("only what is listed is asked for"),
		};
		let mut answer = MockWorkspace::list_by_param(items, parts)?;
		let calculated = match kind == "rollup" && answer["has_more"] == true {
			true => json!({ "type": "incomplete", "incomplete": {} }),
			false => calculated,
		};
		answer["type"] = "property_item".into();
		answer["property_item"] = json!({
			"id": property["id"],
			"type": kind,
			kind: calculated,
		});
		Ok(answer)
	}

	/// By [page](https://developers.notion.com/reference/page), with the
	/// properties `named`, a long one cut short.
	fn answer(&self, source: &MockSource, named: Option<&[String]>) -> Json {
		let properties = source
			.schema
			.iter()
			.filter(|(name, property)| {
				named.is_none_or(|named| {
					named.iter().any(|named| {
						named == *name || property["id"] == **named
					})
				})
			})
			.map(|(name, property)| {
				let kind = property["type"].as_str().unwrap();
				let mut value = match kind {
					"rollup" => self.rollup(name, 25),
					_ => self.value(name, property),
				};
				let mut answer = json!({ "id": property["id"], "type": kind });
				if matches!(kind, "people" | "relation") {
					let items = value.as_array_mut().unwrap();
					if kind == "relation" {
						answer["has_more"] = (items.len() > 25).into();
					}
					items.truncate(25);
				}
				answer[kind] = value;
				(name.clone(), answer)
			})
			.collect::<serde_json::Map<_, _>>();
		json!({
			"object": "page",
			"id": self.id,
			"created_time": MockWorkspace::minute(self.created),
			"last_edited_time": MockWorkspace::minute(self.edited),
			"created_by": { "object": "user", "id": wren() },
			"in_trash": self.is_trashed,
			"is_archived": false,
			"parent": {
				"type": "data_source_id",
				"data_source_id": self.source,
				"database_id": id(4, 1),
			},
			"properties": properties,
			"url": format!("https://app.notion.com/p/{}", self.id.replace('-', "")),
		})
	}

	/// By
	/// [filter data source entries](https://developers.notion.com/reference/filter-data-source-entries).
	fn is_match(
		&self,
		source: &MockSource,
		filter: &Json,
	) -> Result<bool, Refused> {
		if let Some(all) = filter["and"].as_array() {
			only(filter, &["and"])?;
			for filter in all {
				if !self.is_match(source, filter)? {
					return Ok(false);
				}
			}
			return Ok(true);
		}
		// 1. what is compared
		let (kind, value) = match filter["timestamp"].as_str() {
			Some("created_time") => {
				("created_time", MockWorkspace::minute(self.created).into())
			}
			Some("last_edited_time") => (
				"last_edited_time",
				MockWorkspace::minute(self.edited).into(),
			),
			Some(other) => {
				return Err(invalid(format!("no timestamp {other}")));
			}
			None => {
				let named = filter["property"].as_str().unwrap_or_default();
				let (name, property) = source.property(named)?;
				let kind = property["type"].as_str().unwrap();
				(kind, self.value(name, property))
			}
		};
		only(filter, &["timestamp", "property", kind])?;
		// 2. by the one condition
		let condition = filter[kind]
			.as_object()
			.filter(|condition| condition.len() == 1)
			.ok_or_else(|| invalid(format!("{filter} takes one condition")))?;
		let (op, wanted) = condition.iter().next().unwrap();
		if op == "is_empty" {
			return Ok(Self::is_empty(&value));
		}
		let is_named = |name: &Json| -> Result<bool, Refused> {
			let options = match source
				.property(filter["property"].as_str().unwrap_or_default())?
			{
				(_, property) => &property[kind]["options"],
			};
			match options
				.as_array()
				.unwrap()
				.iter()
				.any(|option| option["name"] == *name)
			{
				true => Ok(value["name"] == *name
					|| value.as_array().is_some_and(|held| {
						held.iter().any(|held| held["name"] == *name)
					})),
				false => {
					Err(invalid(format!("{kind} option {name} not found")))
				}
			}
		};
		match (kind, op.as_str()) {
			("title" | "rich_text", "equals") => value
				.as_array()
				.unwrap()
				.iter()
				.map(|piece| piece["plain_text"].as_str().unwrap())
				.collect::<String>()
				.eq(wanted.as_str().unwrap_or_default()),
			("number", "equals") => {
				value.as_f64().is_some() && value.as_f64() == wanted.as_f64()
			}
			("checkbox", "equals") => value == *wanted,
			("unique_id", "equals") => value["number"] == *wanted,
			("select" | "status", "equals") | ("multi_select", "contains") => {
				is_named(wanted)?
			}
			("status", "does_not_equal") => {
				let mut is_any = false;
				for name in wanted.as_array().into_iter().flatten() {
					is_any |= is_named(name)?;
				}
				!is_any
			}
			("people" | "relation", "contains") => value
				.as_array()
				.unwrap()
				.iter()
				.any(|held| held["id"] == *wanted),
			(
				"date" | "created_time" | "last_edited_time",
				"on_or_after" | "on_or_before",
			) => {
				let read = |time: &Json| {
					time.as_str()
						.and_then(|time| PrecisionDate::parse(time).ok())
				};
				let wanted = read(wanted)
					.ok_or_else(|| invalid(format!("{wanted} is no date")))?;
				let held = match kind {
					"date" => read(&value["start"]),
					_ => read(&value),
				};
				let Some(held) = held.and_then(|held| held.timestamp().ok())
				else {
					return Ok(false);
				};
				match op.as_str() {
					"on_or_after" => held >= wanted.timestamp().unwrap(),
					_ => held <= wanted.end_timestamp().unwrap(),
				}
			}
			_ => {
				return Err(invalid(format!("{kind} has no condition {op}")));
			}
		}
		.xmap(Ok)
	}
}

impl MockWorkspace {
	/// A time as Notion tells it, rounded down to the minute.
	fn minute(time: Timestamp) -> String {
		const MINUTE: i64 = 60_000;
		Timestamp::from_millis(time.millis() / MINUTE * MINUTE).format_iso8601()
	}

	/// The time, seven seconds on from the last.
	fn tick(&mut self) -> Timestamp {
		let now = Timestamp::now().max(self.clock) + Duration::from_secs(7);
		self.clock = now;
		now
	}

	fn source(&self, id: &str) -> Result<&MockSource, Refused> {
		let id = read_id(id)?;
		self.sources
			.iter()
			.find(|source| source.id == id)
			.ok_or_else(missing)
	}

	fn page(&self, id: &str) -> Result<usize, Refused> {
		let id = read_id(id)?;
		self.pages
			.iter()
			.position(|page| page.id == id)
			.ok_or_else(missing)
	}

	fn show(&self, page: usize) -> MockAnswer {
		let page = &self.pages[page];
		Ok(page.answer(self.source(&page.source)?, None))
	}

	/// Each property given, as it is kept.
	fn write(
		&mut self,
		source: &str,
		properties: &Json,
	) -> Result<Vec<(String, Json)>, Refused> {
		let source = self
			.sources
			.iter_mut()
			.find(|held| held.id == source)
			.ok_or_else(missing)?;
		properties
			.as_object()
			.ok_or_else(|| invalid("properties should be an object"))?
			.iter()
			.map(|(name, given)| source.write(name, given))
			.collect()
	}

	/// The page `skip` begins of `items`.
	fn list(items: Vec<Json>, cursor: Option<&str>, size: usize) -> MockAnswer {
		if size == 0 || size > 100 {
			return Err(invalid("page_size should be ≤ `100`"));
		}
		let skip = match cursor {
			Some(cursor) => cursor
				.strip_prefix("cursor-")
				.and_then(|skip| skip.parse::<usize>().ok())
				.ok_or_else(|| invalid("start_cursor is invalid"))?,
			None => 0,
		};
		let has_more = items.len() > skip + size;
		Ok(json!({
			"object": "list",
			"results": items.into_iter().skip(skip).take(size)
				.collect::<Vec<_>>(),
			"next_cursor": has_more.then(|| format!("cursor-{}", skip + size)),
			"has_more": has_more,
		}))
	}

	fn list_by_param(items: Vec<Json>, parts: &RequestParts) -> MockAnswer {
		let size = parts
			.get_param("page_size")
			.map_or(100, |size| size.parse().unwrap());
		Self::list(items, parts.get_param("start_cursor"), size)
	}

	fn list_by_body(items: Vec<Json>, body: &Json) -> MockAnswer {
		let size = body["page_size"].as_u64().unwrap_or(100);
		Self::list(items, body["start_cursor"].as_str(), size as usize)
	}

	fn answer(&mut self, parts: &RequestParts, body: &Json) -> MockAnswer {
		let path = parts.path().iter().map(SmolStr::as_str).collect::<Vec<_>>();
		self.asked
			.push(format!("{} {}", parts.method(), path[1..].join("/")));
		match (*parts.method(), &path[1..]) {
			// reference/get-self
			(HttpMethod::Get, ["users", "me"]) => Ok(json!({
				"object": "user",
				"id": id(3, 9),
				"type": "bot",
				"name": "Beet",
				"avatar_url": null,
				"bot": {
					"owner": { "type": "workspace", "workspace": true },
					"workspace_id": id(5, 1),
					"workspace_name": "Example workshop",
				},
			})),
			(HttpMethod::Get, ["users"]) => Self::list_by_param(users(), parts),
			// reference/post-search
			(HttpMethod::Post, ["search"]) => {
				only(body, &["filter", "page_size", "start_cursor"])?;
				if body["filter"]
					!= json!({ "property": "object", "value": "data_source" })
				{
					return Err(invalid("body.filter is not understood"));
				}
				// it has not come to the last yet
				let known = self.sources.iter().take(2).map(MockSource::answer);
				Self::list_by_body(known.collect(), body)
			}
			(HttpMethod::Get, ["data_sources", source]) => {
				self.source(source).map(MockSource::answer)
			}
			(HttpMethod::Post, ["data_sources", source, "query"]) => {
				self.query(source, parts, body)
			}
			(HttpMethod::Get, ["pages", page]) => self.show(self.page(page)?),
			// reference/retrieve-a-page-property
			(HttpMethod::Get, ["pages", page, "properties", named]) => {
				let page = &self.pages[self.page(page)?];
				let source = self.source(&page.source)?;
				// told decoded, as any path is
				let (name, property) = source
					.schema
					.iter()
					.find(|(_, property)| {
						property["id"]
							.as_str()
							.unwrap()
							.replace("%3A", ":")
							.replace("%3D", "=") == *named
					})
					.ok_or_else(missing)?;
				page.property_item(name, property, parts)
			}
			(HttpMethod::Post, ["pages"]) => self.create(body),
			// reference/patch-page
			(HttpMethod::Patch, ["pages", page]) => {
				only(body, &["properties", "in_trash"])?;
				let index = self.page(page)?;
				// what comes of one in the trash is not documented, so it is
				// refused
				if self.pages[index].is_trashed {
					return Err(invalid(
						"Can't edit page on block with an archived ancestor.",
					));
				}
				let source = self.pages[index].source.clone();
				let held = match &body["properties"] {
					Json::Null => default(),
					given => self.write(&source, given)?,
				};
				let edited = self.tick();
				let page = &mut self.pages[index];
				page.held.extend(held);
				page.edited = edited;
				page.is_trashed = body["in_trash"] == true;
				self.show(index)
			}
			// reference/get-block-children
			(HttpMethod::Get, ["blocks", block, "children"]) => {
				let block = read_id(block)?;
				let blocks = match self.page(&block) {
					Ok(page) => &self.pages[page].blocks,
					Err(_) => self
						.pages
						.iter()
						.flat_map(|page| &page.blocks)
						.find(|held| held["id"] == block)
						.and_then(|held| held["children"].as_array())
						.ok_or_else(missing)?,
				};
				let blocks = blocks
					.iter()
					.map(|held| {
						let mut block = held.clone();
						block["object"] = "block".into();
						block["has_children"] =
							held["children"].is_array().into();
						block.as_object_mut().unwrap().remove("children");
						block
					})
					.collect();
				Self::list_by_param(blocks, parts)
			}
			(method, path) => Err((
				400,
				"invalid_request_url",
				format!("no {method} {}", path.join("/")),
			)),
		}
	}

	/// By
	/// [query a data source](https://developers.notion.com/reference/query-a-data-source).
	fn query(
		&self,
		source: &str,
		parts: &RequestParts,
		body: &Json,
	) -> MockAnswer {
		only(body, &[
			"filter",
			"sorts",
			"start_cursor",
			"page_size",
			"result_type",
		])?;
		let source = self.source(source)?;
		// 1. what each is to hold, its title alone where nothing says
		let named = parts
			.url()
			.params()
			.get_all("filter_properties")
			.into_iter()
			.map(str::to_string)
			.collect::<Vec<_>>();
		for name in &named {
			source.property(name)?;
		}
		let named = match named.is_empty() {
			true => vec!["title".to_string()],
			false => named,
		};
		// 2. those that match
		let mut pages = Vec::new();
		for page in &self.pages {
			let is_match = match &body["filter"] {
				Json::Null => true,
				filter => page.is_match(source, filter)?,
			};
			if page.source == source.id && !page.is_trashed && is_match {
				pages.push(page);
			}
		}
		// 3. in order, those of one minute in none
		let sort = &body["sorts"][0];
		let time = |page: &MockPage| match sort["timestamp"].as_str() {
			Some("created_time") => Self::minute(page.created),
			Some("last_edited_time") => Self::minute(page.edited),
			_ => panic!("asked for in no order"),
		};
		pages.sort_by_key(|page| time(page));
		if sort["direction"] == "descending" {
			pages.reverse();
		}
		// 4. as far as it reaches
		let is_cut_short = pages.len() > self.reach;
		pages.truncate(self.reach);
		let mut answer = Self::list_by_body(
			pages
				.into_iter()
				.map(|page| page.answer(source, Some(&named)))
				.collect(),
			body,
		)?;
		// said on every page of a capped result, not on its last alone
		answer["request_status"] = match is_cut_short {
			true => json!({
				"type": "incomplete",
				"incomplete_reason": "query_result_limit_reached",
			}),
			false => json!({ "type": "complete" }),
		};
		Ok(answer)
	}

	/// By [create a page](https://developers.notion.com/reference/post-page).
	fn create(&mut self, body: &Json) -> MockAnswer {
		only(body, &["parent", "properties", "children"])?;
		if body["parent"]["type"] != "data_source_id" {
			return Err(invalid("body.parent.type should be `data_source_id`"));
		}
		let parent = &body["parent"]["data_source_id"];
		let source =
			self.source(parent.as_str().unwrap_or_default())?.id.clone();
		let held = self.write(&source, &body["properties"])?;
		let mut blocks = Vec::new();
		for block in body["children"].as_array().into_iter().flatten() {
			let text = &block["paragraph"]["rich_text"];
			blocks.push(json!({
				"id": id(6, self.pages.len() * 100 + blocks.len()),
				"type": "paragraph",
				"paragraph": { "rich_text": MockSource::write_text(text)? },
			}));
		}
		if blocks.len() > 100 {
			return Err(invalid("body.children.length should be ≤ `100`"));
		}
		let created = self.tick();
		self.add(&source, created, held, blocks);
		self.show(self.pages.len() - 1)
	}

	fn add(
		&mut self,
		source: &str,
		created: Timestamp,
		held: impl IntoIterator<Item = (String, Json)>,
		blocks: Vec<Json>,
	) {
		let number = self.pages.len() + 1;
		self.pages.push(MockPage {
			id: id(2, number),
			source: source.into(),
			held: held.into_iter().collect(),
			number,
			created,
			edited: created,
			is_trashed: false,
			blocks,
		});
	}
}

impl Default for MockNotion {
	fn default() -> Self {
		let mut workspace = MockWorkspace {
			sources: MockSource::all(),
			pages: default(),
			clock: Timestamp::now(),
			reach: 10_000,
			asked: default(),
			is_blocked: false,
		};
		// ten seconds apart, so a minute holds several
		let began = Timestamp::parse_rfc3339("2026-03-20T09:00:00Z").unwrap();
		let after =
			|number: usize| began + Duration::from_secs(number as u64 * 10);
		let title = |text: String| json!([rich_text(&text)]);
		for number in 0..MANY {
			workspace.add(
				&beds(),
				after(number),
				[
					("Crop".into(), title(format!("Crop {number}"))),
					("Rows".into(), json!(number + 1)),
				],
				default(),
			);
			// one nobody has filled in
			if number == 100 {
				workspace.add(&beds(), after(number), [], default());
			}
		}
		for number in 0..MANY {
			let status = [
				option("o/2", "Doing"),
				option("o1", "Not started"),
				option("o4", "Done"),
			][number % 3]
				.clone();
			workspace.add(
				&chores(),
				after(number),
				[
					("Name".into(), title(format!("Chore {number}"))),
					("Status".into(), status),
				],
				default(),
			);
		}
		workspace.add(
			&trips(),
			after(0),
			[
				("Name".into(), title("The coast".into())),
				("Stage".into(), option("o4", "Done")),
			],
			default(),
		);
		Self(Arc::new(Mutex::new(workspace)))
	}
}

impl MockNotion {
	fn workspace(&self) -> MutexGuard<'_, MockWorkspace> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	fn response(status: u16, body: Json) -> Response {
		Response::from_status(StatusCode::new(status))
			.with_header("content-type", "application/json")
			.with_body(body.to_string())
	}

	/// By
	/// [error codes](https://developers.notion.com/reference/status-codes#error-codes).
	fn refused((status, code, message): Refused) -> Response {
		Self::response(
			status,
			json!({
				"object": "error",
				"status": status,
				"code": code,
				"message": message,
				"request_id": id(7, 1),
			}),
		)
	}

	/// The pages of `source`, in the order they were made.
	fn pages_of(&self, source: &str) -> Vec<MockPage> {
		self.workspace()
			.pages
			.iter()
			.filter(|page| page.source == source)
			.cloned()
			.collect()
	}

	/// Change the page at `index` of `source`, as a person does.
	fn edit(&self, source: &str, index: usize, name: &str, held: Json) {
		let id = self.pages_of(source)[index].id.clone();
		let mut workspace = self.workspace();
		let edited = workspace.tick();
		let page = workspace.page(&id).unwrap();
		let page = &mut workspace.pages[page];
		page.held.insert(name.into(), held);
		page.edited = edited;
	}
}

impl VendorMock for MockNotion {
	fn install(&self, app: &mut App) { app.add_plugins(NotionPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			// 1. what every request must say
			let header = |name: &str| parts.headers.first_raw(name);
			if header("authorization") != Some(&format!("Bearer {TOKEN}")) {
				let message = "API token is invalid.".to_string();
				return Self::refused((401, "unauthorized", message)).xok();
			}
			if header("notion-version") != Some("2026-12-01") {
				let message = "Notion-Version header failed validation";
				return Self::refused((400, "missing_version", message.into()))
					.xok();
			}
			if this.workspace().is_blocked {
				let answer = json!({
					"object": "error", "status": 429, "code": "rate_limited",
					"message": "This connection was blocked.",
					"additional_data": {
						"rate_limit_reason": "public_api_request_blocked",
					},
				});
				return Self::response(429, answer).xok();
			}
			// 2. the answer
			let body = body.into_bytes().await?;
			let body = match body.is_empty() {
				true => Json::Null,
				false => serde_json::from_slice::<Json>(&body)?,
			};
			match this.workspace().answer(&parts, &body) {
				Ok(answer) => Self::response(200, answer),
				Err(refused) => Self::refused(refused),
			}
			.xok()
		})
	}

	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		match refusal {
			MockRefusal::LapsedToken => Self::refused((
				401,
				"unauthorized",
				"API token is invalid.".into(),
			)),
			MockRefusal::Forbidden => Self::refused((
				403,
				"restricted_resource",
				"Insufficient permissions for this endpoint.".into(),
			)),
			MockRefusal::Throttled { wait } => Self::refused((
				429,
				"rate_limited",
				"You have been rate limited. Please try again later.".into(),
			))
			.with_header("retry-after", &wait.as_secs().to_string()),
			MockRefusal::NotFound => Self::refused(missing()),
			MockRefusal::Unavailable => Self::refused((
				503,
				"service_unavailable",
				"Notion is unavailable, please try again later.".into(),
			)),
			// a scope short and a page not shared are refused alike, nothing
			// is counted by the day, and nothing says that a cursor lapses
			MockRefusal::RefusedScope
			| MockRefusal::QuotaSpent
			| MockRefusal::CursorExpired => return None,
		}
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		let of = |resource: &str| match resource {
			"tasks" => (chores(), "Name"),
			_ => (beds(), "Crop"),
		};
		match event {
			MockEvent::Arrives { resource } => {
				let (source, title) = of(&resource);
				let mut workspace = self.workspace();
				let created = workspace.tick();
				let held = json!([rich_text("Newcomer")]);
				workspace.add(
					&source,
					created,
					[(title.into(), held)],
					default(),
				);
			}
			MockEvent::Changes { resource } => {
				let (source, title) = of(&resource);
				self.edit(&source, 1, title, json!([rich_text("Changed")]));
			}
			MockEvent::Vanishes { resource } => {
				let (source, _) = of(&resource);
				let id = self.pages_of(&source)[2].id.clone();
				let mut workspace = self.workspace();
				let page = workspace.page(&id).unwrap();
				workspace.pages[page].is_trashed = true;
			}
		}
	}
}

mod test {
	use super::*;
	use beet::exports::bytes::Bytes;

	fn transport(mock: &MockNotion) -> MockTransport {
		MockTransport::new(mock.clone()).with_secret("notion", TOKEN)
	}

	/// The account, and what `product` says of it.
	fn scene(product: &str) -> String {
		format!(
			r#"<NotionAccount bx:ref="notion" name="workshop" secret="notion"/>
			<Notion account=$entity:notion {product}/>"#
		)
	}

	async fn with_tables(
		mock: &MockNotion,
		func: impl 'static + Send + AsyncFnOnce(SharedTables) -> Result,
	) {
		transport(mock)
			.run(&scene(r#"verbs=["table"]"#), async move |scene| {
				func(scene.handle::<SharedTables>().await?).await
			})
			.await
			.unwrap();
	}

	async fn with_tasks(
		mock: &MockNotion,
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

	fn table() -> SharedTableId { SharedTableId::parse(&beds()).unwrap() }
	fn board(id: &str) -> TaskBoardId { TaskBoardId::parse(id).unwrap() }
	fn task(source: &str, page: &MockPage) -> TaskRef {
		TaskRef::new(board(source), TaskId::parse(&page.id).unwrap()).unwrap()
	}

	#[beet::test(timeout_ms = 120_000)]
	async fn keeps_tables() {
		let mock = MockNotion::default();
		let person = mock.clone();
		let ids = SharedTableMockIds {
			table: table(),
			name: "Beds, north field".into(),
			rows: MANY,
			label: "Crop".into(),
			number: "Rows".into(),
			computed: Some("Plants".into()),
			choice: Some(("Season".into(), vec![
				"Spring".into(),
				"Autumn, late".into(),
			])),
			day: Some("Sown".into()),
			// a property is known by its name, so there are no two
			twins: None,
			insert_first: Arc::new(move |label| {
				let first = Timestamp::parse_rfc3339("2026-01-01T09:00:00Z");
				let held = json!([rich_text(label)]);
				person.workspace().add(
					&beds(),
					first.unwrap(),
					[("Crop".into(), held)],
					default(),
				);
			}),
		};
		transport(&mock)
			.run(&scene(r#"verbs=["table"]"#), async move |scene| {
				let tables = scene.handle::<SharedTables>().await?;
				SharedTables::run(tables, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_tasks() {
		let mock = MockNotion::default();
		let ids = TaskMockIds {
			board: board(&chores()),
			tasks: mock
				.pages_of(&chores())
				.iter()
				.map(|page| task(&chores(), page))
				.collect(),
			status: TaskStatusId::parse("o3").unwrap(),
			assignee: AssigneeId::parse(&wren()).ok(),
		};
		transport(&mock)
			.run(&scene(r#"verbs=["tasks"]"#), async move |scene| {
				let tasks = scene.handle::<TaskTracker>().await?;
				TaskTracker::run(tasks, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	/// Every kind of property is written and read back, looked for by what it
	/// holds, and cleared.
	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_each_kind() {
		let mock = MockNotion::default();
		let chore = mock.pages_of(&chores())[0].id.clone();
		with_tables(&mock, async move |tables| {
			let person = |id: String| Value::Map(Map::new([("id", id)]));
			let cells = [
				("Rows", Value::Float(2.5)),
				("Season", "Spring".into()),
				("Needs", Value::List(vec!["Water".into(), "Shade".into()])),
				("Sown", "2027-03-01T09:30:00Z".into()),
				("Netted", true.into()),
				("Notes", "Under glass".into()),
				("Growers", Value::List(vec![person(lark())])),
				("Chores", Value::List(vec![chore.into()])),
			];
			let given = Map::new(cells.clone());
			let row = tables
				.append(table(), vec![given.clone()], CallToken::mint())
				.await?
				.remove(0);
			for (column, value) in cells {
				(column, row.cells.get(column)?).xpect_eq((column, &value));
				let found = tables.find(table(), column.into(), value).await?;
				(column, found.as_slice())
					.xpect_eq((column, [row.clone()].as_slice()));
			}
			// what Notion works out is found as well
			for column in ["Plants", "Label", "Made"] {
				let value = row.cells.get(column)?.clone();
				let found = tables.find(table(), column.into(), value).await?;
				(column, found.as_slice())
					.xpect_eq((column, [row.clone()].as_slice()));
			}
			let cleared = given
				.iter()
				.map(|(column, _)| (column.clone(), Value::Null))
				.chain([("Crop".into(), "Kept".into())])
				.collect::<Vec<(SmolStr, Value)>>();
			let mut cells = Map::default();
			for (column, value) in cleared {
				cells.insert(column, value);
			}
			let row = tables.update(table(), row.reference, cells).await?;
			row.cells.get("Netted")?.xpect_eq(Value::Bool(false));
			for column in ["Rows", "Season", "Needs", "Sown", "Growers"] {
				row.cells.get(column)?.xpect_eq(Value::Null);
			}
			OK
		})
		.await;
	}

	/// A choice there is none of is refused, where Notion would have added it
	/// for everybody.
	#[beet::test]
	async fn adds_no_choice() {
		let mock = MockNotion::default();
		let held = mock.clone();
		with_tables(&mock, async move |tables| {
			for (column, value) in [
				("Season", Value::Str("Winter".into())),
				("Needs", Value::List(vec!["Sun".into()])),
			] {
				let row = Map::new([(column, value)]);
				tables
					.append(table(), vec![row], CallToken::mint())
					.await
					.xpect_err();
			}
			held.workspace().sources[0].schema["Season"]["select"]["options"]
				.as_array()
				.unwrap()
				.len()
				.xpect_eq(2);
			held.pages_of(&beds()).len().xpect_eq(MANY + 1);
			OK
		})
		.await;
	}

	/// Rows past what a query reaches are read all the same, each once, those
	/// of one minute filling several pages among them.
	#[beet::test(timeout_ms = 60_000)]
	async fn reads_past_the_reach_of_a_query() {
		let mock = MockNotion::default();
		{
			let mut workspace = mock.workspace();
			workspace.reach = 230;
			let minute = Timestamp::parse_rfc3339("2026-04-01T09:00:00Z");
			for number in 0..220 {
				let title = json!([rich_text(&format!("Late {number}"))]);
				workspace.add(
					&beds(),
					minute.unwrap(),
					[("Crop".into(), title)],
					default(),
				);
			}
		}
		let held = mock.clone();
		with_tables(&mock, async move |tables| {
			let mut seen = HashSet::<String>::default();
			let mut page = None;
			loop {
				let rows = tables.rows(table(), page).await?;
				for row in rows.items {
					seen.insert(row.reference.to_string()).xpect_true();
				}
				page = rows.next;
				if page.is_none() {
					break;
				}
			}
			seen.len().xpect_eq(MANY + 220);
			// more of one minute than can be told apart is said, not left out
			held.workspace().reach = 150;
			let mut page = None;
			let refused = loop {
				match tables.rows(table(), page).await {
					Ok(rows) => {
						rows.next.is_some().xpect_true();
						page = rows.next;
					}
					Err(err) => break err,
				}
			};
			refused.to_string().xpect_contains("are of one minute");
			OK
		})
		.await;
	}

	/// What a page leaves out of a long value is read by itself.
	#[beet::test]
	async fn reads_a_long_value_whole() {
		let mock = MockNotion::default();
		// more than a page of property items holds
		let ids = (0..130).map(|number| id(2, number + 1)).collect::<Vec<_>>();
		let related =
			ids.iter().map(|id| json!({ "id": id })).collect::<Vec<_>>();
		mock.edit(&beds(), 0, "Chores", related.into());
		let people =
			(0..30).map(|_| user(&wren()).unwrap()).collect::<Vec<_>>();
		mock.edit(&beds(), 0, "Growers", people.into());
		with_tables(&mock, async move |tables| {
			let row = tables
				.find(table(), "Crop".into(), "Crop 0".into())
				.await?
				.remove(0);
			let len = |column: &str| match row.cells.get(column).unwrap() {
				Value::List(items) => items.len(),
				_ => 0,
			};
			(len("Chores"), len("Growers")).xpect_eq((130, 30));
			// what is worked out over them is read whole as well
			row.cells.get("Chore count")?.xpect_eq(Value::Int(130));
			row.cells.get("Chore names")?.xpect_eq(Value::List(
				ids.into_iter().map(|id| Value::Str(id.into())).collect(),
			));
			OK
		})
		.await;
	}

	/// A row of another table, or one in the trash, is not written.
	#[beet::test]
	async fn writes_only_its_own_rows() {
		let mock = MockNotion::default();
		let held = mock.clone();
		with_tables(&mock, async move |tables| {
			let chore = RowRef::parse(&held.pages_of(&chores())[0].id)?;
			let before = held.workspace().pages.clone();
			let cells = Map::new([("Rows", 1i64)]);
			let is_moved = |err: BevyError| {
				matches!(
					err.downcast_ref::<SharedTablesError>(),
					Some(SharedTablesError::RowMoved { .. })
				)
			};
			tables
				.update(table(), chore.clone(), cells.clone())
				.await
				.unwrap_err()
				.xmap(is_moved)
				.xpect_true();
			tables
				.remove(table(), chore)
				.await
				.unwrap_err()
				.xmap(is_moved)
				.xpect_true();
			held.workspace().pages.clone().xpect_eq(before);
			// gone, and asked for again
			let bed = RowRef::parse(&held.pages_of(&beds())[0].id)?;
			tables.remove(table(), bed.clone()).await?;
			tables.remove(table(), bed.clone()).await?;
			tables
				.update(table(), bed, cells)
				.await
				.unwrap_err()
				.xmap(is_moved)
				.xpect_true();
			OK
		})
		.await;
	}

	/// Rows after one that was not made are not, and those before it are said.
	#[beet::test]
	async fn says_which_rows_were_written() {
		let mock = MockNotion::default();
		let held = mock.clone();
		transport(&mock)
			.run(&scene(r#"verbs=["table"]"#), async move |scene| {
				let tables = scene.handle::<SharedTables>().await?;
				let rows = ["First", "Second", "Third"]
					.map(|crop| Map::new([("Crop", crop)]))
					.to_vec();
				// the schema, the first row, and then the second
				scene.mock.fail_after(2, MockFault::LoseReply);
				let err = tables
					.append(table(), rows, CallToken::mint())
					.await
					.unwrap_err();
				let made = held.pages_of(&beds());
				let Some(SharedTablesError::PartlyWritten { confirmed }) =
					err.downcast_ref::<SharedTablesError>()
				else {
					bevybail!("said nothing of the first: {err}");
				};
				confirmed
					.iter()
					.map(|row| row.as_str())
					.collect::<Vec<_>>()
					.xpect_eq(vec![made[MANY + 1].id.as_str()]);
				made.len().xpect_eq(MANY + 3);
				OK
			})
			.await
			.unwrap();
	}

	/// The statuses are those of the board, done being the last of its groups
	/// whatever it is called, and only a data source with one is a board.
	#[beet::test]
	async fn reads_a_board() {
		let product = format!(r#"data_sources=["{}"]"#, trips());
		with_tasks(&MockNotion::default(), &product, async |tasks| {
			// one the tag names, and a search has not come to
			tasks
				.boards(None)
				.await?
				.items
				.into_iter()
				.map(|board| board.name)
				.collect::<Vec<_>>()
				.xpect_eq(vec!["Chores".to_string(), "Untitled".to_string()]);
			for source in [chores(), trips()] {
				tasks
					.statuses(board(&source))
					.await?
					.into_iter()
					.map(|status| (status.name.to_string(), status.done))
					.collect::<Vec<_>>()
					.xpect_eq(vec![
						("Not started".into(), Some(false)),
						("Doing".into(), Some(false)),
						("Waiting".into(), Some(false)),
						("Done".into(), Some(true)),
					]);
			}
			tasks
				.statuses(board(&beds()))
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("has no status property");
			OK
		})
		.await;
	}

	/// Everybody is called by name, else by their address, a group told from a
	/// person, and each can be assigned again.
	#[beet::test]
	async fn reads_a_task() {
		let mock = MockNotion::default();
		let group =
			json!({ "object": "group", "id": id(8, 1), "name": "Growers" });
		let people = json!([user(&lark()).unwrap(), group, { "object": "user", "id": id(3, 7) }]);
		mock.edit(&chores(), 0, "Who", people);
		// one that lasts some days is due as it ends, whatever else has a date
		let due = json!({ "start": "2027-03-01", "end": "2027-03-04" });
		mock.edit(&chores(), 0, "Due date", due);
		mock.edit(&chores(), 0, "Began", json!({ "start": "2027-02-01" }));
		let first = task(&chores(), &mock.pages_of(&chores())[0]);
		with_tasks(&mock, "", async move |tasks| {
			let held = tasks.task(first.clone()).await?.unwrap();
			held.due.xpect_eq(PrecisionDate::parse("2027-03-04").ok());
			held.assignees
				.iter()
				.map(|assignee| {
					(assignee.id.to_string(), assignee.name.to_string())
				})
				.collect::<Vec<_>>()
				.xpect_eq(vec![
					(lark(), "lark@example.com".into()),
					(format!("group-{}", id(8, 1)), "Growers".into()),
					(id(3, 7), id(3, 7)),
				]);
			let ids = held.assignees[..2]
				.iter()
				.map(|assignee| assignee.id.clone())
				.collect();
			tasks
				.apply(first, TaskOp::SetAssignees(ids))
				.await?
				.assignees
				.xpect_eq(held.assignees[..2].to_vec());
			OK
		})
		.await;
	}

	/// Done is a status, taken where there is one to take and asked for where
	/// there are several.
	#[beet::test]
	async fn marks_done_by_its_status() {
		let mock = MockNotion::default();
		let first = task(&chores(), &mock.pages_of(&chores())[0]);
		with_tasks(&mock, "", async move |tasks| {
			// one that says so already keeps its status
			let open =
				tasks.apply(first.clone(), TaskOp::SetDone(false)).await?;
			open.status.unwrap().name.as_str().xpect_eq("Doing");
			let done =
				tasks.apply(first.clone(), TaskOp::SetDone(true)).await?;
			done.done.xpect_true();
			done.status.unwrap().name.as_str().xpect_eq("Done");
			tasks
				.apply(first.clone(), TaskOp::SetDone(false))
				.await
				.unwrap_err()
				.downcast_ref::<TaskError>()
				.unwrap()
				.to_string()
				.xpect_contains("Not started, Doing, Waiting");
			// a slash in its id is written otherwise, and read back
			let doing = tasks.statuses(board(&chores())).await?.remove(1).id;
			doing.as_str().xpect_eq("o%2F2");
			tasks
				.apply(first, TaskOp::SetStatus(doing))
				.await?
				.status
				.unwrap()
				.name
				.as_str()
				.xpect_eq("Doing");
			OK
		})
		.await;
	}

	/// Of several dates none is taken for the one a task is due, until a tag
	/// says which.
	#[beet::test]
	async fn picks_no_date_unasked() {
		let mock = MockNotion::default();
		let trip = task(&trips(), &mock.pages_of(&trips())[0]);
		let day = PrecisionDate::parse("2027-03-01").unwrap();
		let again = trip.clone();
		with_tasks(&mock, "", async move |tasks| {
			tasks
				.apply(trip.clone(), TaskOp::SetDue(Some(day)))
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("name one as `due_property`");
			tasks
				.apply(trip, TaskOp::SetAssignees(default()))
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("has no people property");
			OK
		})
		.await;
		with_tasks(&mock, r#"due_property="Returns""#, async move |tasks| {
			tasks
				.apply(again, TaskOp::SetDue(Some(day)))
				.await?
				.due
				.xpect_eq(Some(day));
			tasks
				.statuses(board(&chores()))
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("no date property called `Returns`");
			OK
		})
		.await;
		mock.pages_of(&trips())[0].held["Returns"]["start"]
			.xpect_eq(json!("2027-03-01"));
	}

	/// A description is every line of the page, those within another and of a
	/// table included, and one of many lines is written whole.
	#[beet::test]
	async fn keeps_a_description() {
		let mock = MockNotion::default();
		let first = mock.pages_of(&chores())[0].clone();
		{
			let mut workspace = mock.workspace();
			let page = workspace.page(&first.id).unwrap();
			let block = |number: usize, kind: &str, text: &str| {
				json!({
					"id": id(6, 90_000 + number),
					"type": kind,
					kind: { "rich_text": [rich_text(text)] },
				})
			};
			let mut toggle = block(1, "toggle", "Bring:");
			toggle["children"] = json!([block(2, "bulleted_list_item", "gloves"), {
				"id": id(6, 90_003),
				"type": "table_row",
				"table_row": { "cells": [
					[rich_text("twine")], [rich_text("2")],
				] },
			}]);
			workspace.pages[page].blocks = vec![
				paragraph("Before noon."),
				paragraph(""),
				toggle,
				json!({ "id": id(6, 90_004), "type": "divider", "divider": {} }),
			];
		}
		with_tasks(&mock, "", async move |tasks| {
			tasks
				.description(task(&chores(), &first))
				.await?
				.xpect_eq("Before noon.\n\nBring:\ngloves\ntwine\t2");
			let long = (0..250)
				.map(|line| format!("line {line}"))
				.collect::<Vec<_>>()
				.join("\n");
			let made = tasks
				.create(
					NewTask {
						board: board(&chores()),
						title: "Long".into(),
						description: Some(long.clone()),
						status: None,
						due: None,
						assignees: default(),
					},
					CallToken::mint(),
				)
				.await?;
			made.status.unwrap().name.as_str().xpect_eq("Not started");
			tasks.description(made.task).await?.xpect_eq(long);
			OK
		})
		.await;
	}

	fn watched(resource: &str) -> String {
		let sources = match resource {
			"tasks" => chores(),
			_ => beds(),
		};
		scene(&format!(
			r#"data_sources=["{sources}"] watch=["{resource}"]"#
		))
	}

	/// Two edits within a minute, which Notion tells the one time of, are told
	/// of as two, and what stood still is not told of again.
	#[beet::test(timeout_ms = 60_000)]
	async fn feeds_its_changes() {
		for resource in ["tasks", "table-rows"] {
			let mock = MockNotion::default();
			let held = mock.clone();
			transport(&mock)
				.run(&watched(resource), async move |scene| {
					let feed = scene.feed(resource).await?;
					ChangeChecks::new(&scene.mock).feed(&feed).await?;
					let landed = feed.pass().await?.landed;
					let (source, title) = match resource {
						"tasks" => (chores(), "Name"),
						_ => (beds(), "Crop"),
					};
					for (index, text) in ["Once", "Twice"].iter().enumerate() {
						// so that both are of one minute
						let mut workspace = held.workspace();
						let minute =
							60_000 * (workspace.clock.millis() / 60_000 + 2);
						workspace.clock = Timestamp::from_millis(
							minute + index as i64 * 10_000,
						);
						drop(workspace);
						held.edit(&source, 3, title, json!([rich_text(text)]));
						if index == 0 {
							let mut workspace = held.workspace();
							workspace.clock =
								Timestamp::from_millis(minute - 120_000);
						}
						feed.pass()
							.await?
							.landed
							.xpect_eq(landed + index as u64 + 1);
						feed.pass()
							.await?
							.landed
							.xpect_eq(landed + index as u64 + 1);
					}
					OK
				})
				.await
				.unwrap();
		}
	}

	/// A table is listed, and polled after, with one query each however many
	/// rows it has.
	/// A connection Notion blocked is watched no more, where one that asked
	/// too often is.
	#[beet::test]
	async fn ends_once_blocked() {
		let mock = MockNotion::default();
		let held = mock.clone();
		transport(&mock)
			.run(&watched("table-rows"), async move |scene| {
				let feed = scene.feed("table-rows").await?;
				feed.pass().await?;
				scene
					.mock
					.fail_next(MockFault::Refuse(MockRefusal::LapsedToken));
				let err = feed.pass().await.unwrap_err();
				WatchEnded::is(&err).xpect_false();
				held.workspace().is_blocked = true;
				let err = feed.pass().await.unwrap_err();
				WatchEnded::is(&err).xpect_true();
				OK
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn asks_no_more_than_it_needs() {
		let mock = MockNotion::default();
		let held = mock.clone();
		transport(&mock)
			.run(&watched("table-rows"), async move |scene| {
				let feed = scene.feed("table-rows").await?;
				feed.pass().await?;
				held.workspace().asked.clear();
				feed.resync().await?;
				held.workspace()
					.asked
					.iter()
					.filter(|asked| asked.ends_with("query"))
					.count()
					.xpect_eq(2);
				OK
			})
			.await
			.unwrap();
	}

	/// By
	/// [webhook payloads](https://developers.notion.com/reference/webhooks-events-delivery),
	/// `signature` being of the body.
	fn delivery(kind: &str, page: &str, source: &str) -> Json {
		json!({
			"id": id(9, 1),
			"timestamp": "2026-12-05T23:55:34.285Z",
			"workspace_id": id(5, 1),
			"workspace_name": "Example workshop",
			"subscription_id": id(5, 2),
			"integration_id": id(5, 3),
			"type": kind,
			"authors": [{ "id": wren(), "type": "person" }],
			"accessible_by": [],
			"attempt_number": 1,
			"entity": { "id": page, "type": "page" },
			"data": { "parent": {
				"id": id(4, 1), "type": "database", "data_source_id": source,
			} },
		})
	}

	fn posted(body: &Json, signature: Option<&str>) -> Request {
		let request = Request::post("changes/hook/notion")
			.with_header_raw("content-type", "application/json")
			.with_body(body.to_string());
		match signature {
			Some(signature) => {
				request.with_header_raw("x-notion-signature", signature)
			}
			None => request,
		}
	}

	async fn read(request: Request) -> Result<(RequestParts, Bytes)> {
		let (parts, body) = request.into_parts();
		(parts, body.into_bytes().await?).xok()
	}

	const VERIFICATION: &str = "secret_exampleverification";

	fn sign(body: &Json) -> String {
		let signature = digest_ext::to_hex(&HmacSha256::sign(
			VERIFICATION.as_bytes(),
			body.to_string().as_bytes(),
		));
		format!("sha256={signature}")
	}

	/// The token is kept as it comes and believed once registered, and a
	/// delivery then proves itself by it.
	#[beet::test]
	async fn takes_its_deliveries() {
		let mock = MockNotion::default();
		let page = mock.pages_of(&chores())[0].id.clone();
		transport(&mock)
			// neither told yet
			.with_secret("notion-workshop-hook-offered", "")
			.with_secret("notion-workshop-hook-token", "")
			.run(&watched("tasks"), async move |scene| {
				let hook = scene.hook().await?;
				let base = Url::parse("https://example.com")?;
				let now = Timestamp::now();
				// 1. made by hand, which it says how to
				hook.register(base.clone())
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains("app.notion.com/developers/connections")
					.xpect_contains("notion-workshop-hook-offered");
				let body =
					delivery("page.properties_updated", &page, &chores());
				let good = || posted(&body, Some(&sign(&body)));
				let (parts, bytes) = read(good()).await?;
				hook.deliver(&parts, &bytes, now).await?.xpect_none();
				// 2. its token, the first and no other
				for (token, is_taken) in [
					(VERIFICATION, true),
					("secret_another", false),
					(VERIFICATION, true),
				] {
					let body = json!({ "verification_token": token });
					let (parts, bytes) = read(posted(&body, None)).await?;
					hook.deliver(&parts, &bytes, now)
						.await?
						.is_some()
						.xpect_eq(is_taken);
				}
				// 3. which proves nothing until whoever runs this says so
				hook.deliver(&parts, &bytes, now).await?.xpect_none();
				hook.register(base.clone()).await?;
				ChangeChecks::new(&scene.mock)
					.hook(&hook, MockDeliveries {
						good: good(),
						old: None,
					})
					.await?;
				// 4. what each says
				let read = async |body: Json| {
					let (parts, bytes) = read(posted(&body, None)).await?;
					hook.hook.read(parts, bytes).await
				};
				matches!(read(body.clone()).await?, HookDelivery::Wake)
					.xpect_true();
				let HookDelivery::Changes(other) =
					read(delivery("page.deleted", &page, &trips())).await?
				else {
					bevybail!("another data source is none of this one's");
				};
				other.len().xpect_eq(0);
				let HookDelivery::Changes(gone) =
					read(delivery("page.deleted", &page, &chores())).await?
				else {
					bevybail!("a page gone is a change");
				};
				gone[0].event.clone().xpect_eq(ChangeEvent::Removed {
					item: format!("{}:{page}", chores()).into(),
				});
				// 5. ended by hand
				hook.hook
					.unregister(hook.url(base))
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains("Webhooks");
				OK
			})
			.await
			.unwrap();
	}

	/// The account says which connection it is, and of which workspace.
	#[beet::test]
	async fn says_who_it_is() {
		transport(&MockNotion::default())
			.run(&scene(r#"verbs=["table"]"#), async move |scene| {
				let account = scene
					.world()
					.with_state::<Query<&VendorAccount>, _>(|query| {
						query.iter().next().cloned()
					})
					.await
					.unwrap();
				let identity = account.check().await?;
				identity
					.name
					.unwrap()
					.as_str()
					.xpect_eq("Beet in Example workshop");
				OK
			})
			.await
			.unwrap();
	}
}
