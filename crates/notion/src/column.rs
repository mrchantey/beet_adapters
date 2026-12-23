//! [`PropertyColumn`], a property of a data source as a column of a table.
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// Reads, writes and looks for what a property holds, by
/// [property values](https://developers.notion.com/reference/page-property-values).
#[derive(Debug, Clone)]
pub(crate) struct PropertyColumn {
	/// As its data source has it.
	pub property: WireProperty,
	/// What it chooses from, none for one that does not.
	pub choices: WireChoices,
}

/// How the rows holding a value are found.
#[derive(Debug, PartialEq)]
pub(crate) enum Sought {
	/// No row can hold it.
	Nowhere,
	/// Among those these conditions leave.
	Where(Vec<Json>),
	/// Notion has no condition for it, so every row is read.
	Everywhere,
}

impl PropertyColumn {
	/// The most characters of one piece of
	/// [rich text](https://developers.notion.com/reference/request-limits#limits-for-property-values).
	const PIECE: usize = 2_000;
	/// The most pieces of one value.
	const PIECES: usize = 100;
	/// The largest whole number each before which a number holds as it is.
	const EXACT: u64 = 1 << 53;

	/// The columns of `source`, its title and then by name, Notion keeping no
	/// order of its own.
	pub fn all(source: WireSource) -> Result<Vec<Self>> {
		let mut columns = source
			.properties
			.into_values()
			.map(|property| {
				Self {
					choices: match property.settings.get(&property.kind) {
						Some(settings @ Json::Object(_)) => {
							serde_json::from_value(settings.clone())?
						}
						_ => default(),
					},
					property,
				}
				.xok()
			})
			.collect::<Result<Vec<_>>>()?;
		columns.sort_by_key(|column| column.kind() != "title");
		columns.xok()
	}

	pub fn name(&self) -> &SmolStr { &self.property.name }
	pub fn kind(&self) -> &str { &self.property.kind }

	/// Whether people fill it in, in place of Notion working it out.
	pub fn is_writable(&self) -> bool {
		matches!(
			self.kind(),
			"title"
				| "rich_text"
				| "number" | "checkbox"
				| "select" | "status"
				| "multi_select"
				| "date" | "email"
				| "phone_number"
				| "url" | "people"
				| "relation" | "files"
				| "place"
		)
	}

	pub fn shared(&self) -> SharedColumn {
		let text = || ValueSchema::String(default());
		let choices = || {
			ValueSchema::Enum(EnumSchema {
				variants: self
					.choices
					.options
					.iter()
					.map(|option| VariantSchema {
						name: option.name.clone(),
						payload: None,
					})
					.collect(),
				..default()
			})
		};
		let (schema, holds) = match self.kind() {
			"title" | "rich_text" | "email" | "phone_number" | "url" => {
				(text(), None)
			}
			"number" => (ValueSchema::F64(default()), None),
			"checkbox" => (ValueSchema::Bool(default()), None),
			"select" | "status" => (choices(), None),
			"multi_select" => (
				ValueSchema::List(ListSchema {
					item: Box::new(choices()),
					min_items: None,
					max_items: None,
					unique: true,
				}),
				None,
			),
			"date" => (
				text(),
				Some(
					"a day, ie `2027-03-01`, or an instant, ie \
					 `2027-03-01T09:30:00Z`, two of them with `/` between for \
					 a range",
				),
			),
			"created_time" | "last_edited_time" => {
				(text(), Some("an instant, ie `2027-03-01T09:30:00Z`"))
			}
			"unique_id" => (text(), Some("an id, ie `TASK-42`")),
			kind => (ValueSchema::Any, Some(kind)),
		};
		let mut schema =
			NamedFieldSchema::new(self.name().clone(), schema).optional();
		// what whoever made it says of it, where its type needs no words
		schema.description = holds.map(SmolStr::new).or_else(|| {
			self.property
				.description
				.clone()
				.filter(|said| !said.is_empty())
		});
		SharedColumn {
			schema,
			writable: self.is_writable(),
		}
	}

	// ---- read ----

	/// The words of rich text.
	pub fn words(pieces: &Json) -> String {
		pieces
			.as_array()
			.into_iter()
			.flatten()
			.filter_map(|piece| piece["plain_text"].as_str())
			.collect()
	}

	/// What the column comes to on `page`, `Null` where nothing is in it.
	pub fn read(&self, page: &WirePage) -> Value {
		match page.properties.get(self.name()) {
			Some(value) => Self::read_kind(self.kind(), &value[self.kind()]),
			None => Value::Null,
		}
	}

	/// What tells one value of the column from another, the same each time it is
	/// asked for, which the address of a hosted file is not.
	pub fn digest(&self, page: &WirePage) -> String {
		match (self.kind(), page.properties.get(self.name())) {
			("files", Some(value)) => value["files"]
				.as_array()
				.into_iter()
				.flatten()
				.map(|file| file["name"].to_string())
				.collect(),
			_ => self.read(page).to_string(),
		}
	}

	fn read_kind(kind: &str, value: &Json) -> Value {
		let text = |value: &Json| match value.as_str() {
			Some(text) if !text.is_empty() => Value::Str(text.into()),
			_ => Value::Null,
		};
		match kind {
			"title" | "rich_text" => match Self::words(value) {
				words if words.is_empty() => Value::Null,
				words => Value::Str(words.into()),
			},
			"email" | "phone_number" | "url" | "string" => text(value),
			"number" => match value.as_f64() {
				Some(number) => Self::number(number),
				None => Value::Null,
			},
			"checkbox" | "boolean" => {
				value.as_bool().map(Value::Bool).unwrap_or_default()
			}
			"select" | "status" => text(&value["name"]),
			"verification" => text(&value["state"]),
			"multi_select" => Self::list(value, |option| text(&option["name"])),
			"date" => Self::read_date(value),
			"created_time" | "last_edited_time" => match value.as_str() {
				Some(time) => Self::read_time(time).into(),
				None => Value::Null,
			},
			"unique_id" => match (value["number"].as_i64(), &value["prefix"]) {
				(Some(number), Json::String(prefix)) if !prefix.is_empty() => {
					Value::Str(format!("{prefix}-{number}").into())
				}
				(Some(number), _) => Value::Str(number.to_string().into()),
				(None, _) => Value::Null,
			},
			"relation" => Self::list(value, |page| text(&page["id"])),
			"people" => Self::list(value, Self::read_person),
			"created_by" | "last_edited_by" => match value["id"].is_string() {
				true => Self::read_person(value),
				false => Value::Null,
			},
			"files" => Self::list(value, |file| {
				let hosted = &file["file"];
				let url = match hosted["url"].is_string() {
					true => &hosted["url"],
					false => &file["external"]["url"],
				};
				[
					("name", &file["name"]),
					("url", url),
					// after which the address of a hosted one ends
					("expires", &hosted["expiry_time"]),
				]
				.into_iter()
				.map(|(key, value)| (key, text(value)))
				.filter(|(_, value)| *value != Value::Null)
				.xmap(Self::map)
			}),
			"place" => match value.as_object() {
				Some(place) => place
					.iter()
					.map(|(key, value)| {
						let value = match value.as_f64() {
							Some(number) => Self::number(number),
							None => text(value),
						};
						(key.as_str(), value)
					})
					.filter(|(_, value)| *value != Value::Null)
					.xmap(Self::map),
				None => Value::Null,
			},
			// each holds another kind, under its name
			"formula" | "rollup" => {
				let kind = value["type"].as_str().unwrap_or_default();
				Self::read_kind(kind, &value[kind])
			}
			"array" => Self::list(value, |item| {
				let kind = item["type"].as_str().unwrap_or_default();
				Self::read_kind(kind, &item[kind])
			}),
			// a button holds nothing, and what Notion cannot work out is
			// `unsupported`
			_ => Value::Null,
		}
	}

	fn map<'a>(fields: impl Iterator<Item = (&'a str, Value)>) -> Value {
		let mut map = Map::default();
		for (key, value) in fields {
			map.insert(key, value);
		}
		Value::Map(map)
	}

	/// `Null` for none.
	fn list(value: &Json, read: impl Fn(&Json) -> Value) -> Value {
		match value.as_array() {
			Some(items) if !items.is_empty() => {
				Value::List(items.iter().map(read).collect())
			}
			_ => Value::Null,
		}
	}

	/// A whole number as one.
	fn number(number: f64) -> Value {
		match number.fract() == 0.0 && number.abs() < Self::EXACT as f64 {
			true => Value::Int(number as i64),
			false => Value::Float(number),
		}
	}

	/// Somebody by their id and, where the token may know it, their name.
	fn read_person(person: &Json) -> Value {
		let id = AssignedPerson::id_of(person).to_string();
		match person["name"].as_str() {
			Some(name) => {
				Value::Map(Map::new([("id", id), ("name", name.to_string())]))
			}
			None => Value::Map(Map::new([("id", id)])),
		}
	}

	/// The start and the end of a date, by
	/// [date](https://developers.notion.com/reference/page-property-values#date).
	fn read_date(value: &Json) -> Value {
		let part = |key: &str| value[key].as_str().map(Self::read_time);
		match (part("start"), part("end")) {
			(Some(start), Some(end)) => {
				Value::Str(format!("{start}/{end}").into())
			}
			(Some(start), None) => start.into(),
			(None, _) => Value::Null,
		}
	}

	/// A day as it is, and an instant as Beet writes its own.
	fn read_time(text: &str) -> SmolStr {
		match Timestamp::parse_rfc3339(text) {
			Some(time) if text.contains('T') => Self::time(time).into(),
			_ => text.into(),
		}
	}

	fn time(time: Timestamp) -> String {
		match time.millis() % 1_000 {
			0 => time.format_iso8601_secs(),
			_ => time.format_iso8601(),
		}
	}

	// ---- written ----

	/// What to give the property for it to hold `value`, `Null` clearing it.
	///
	/// ## Errors
	/// Errors where it holds no such value, a choice there is none of being
	/// one: Notion would add it for everybody.
	pub fn write(&self, value: &Value) -> Result<Json> {
		if !self.is_writable() {
			return Err(SharedTablesError::NotWritable {
				column: self.name().clone(),
			}
			.into());
		}
		let is_empty = match value {
			Value::Null => true,
			Value::Str(text) => text.is_empty(),
			Value::List(items) => items.is_empty(),
			_ => false,
		};
		let refuse = |wanted: &str| {
			bevyhow!(
				"the column `{}` holds {wanted}, not `{value}`",
				self.name()
			)
		};
		let text = |wanted: &str| value.as_str().map_err(|_| refuse(wanted));
		let items = |wanted: &str| match value {
			Value::List(items) => items.as_slice().xok(),
			_ => Err(refuse(wanted)),
		};
		let held = match self.kind() {
			"title" | "rich_text" | "multi_select" | "people" | "relation"
			| "files"
				if is_empty =>
			{
				json!([])
			}
			"checkbox" if is_empty => json!(false),
			_ if is_empty => Json::Null,
			"title" | "rich_text" => Self::write_text(text("text")?)?.into(),
			"email" | "phone_number" | "url" => text("text")?.into(),
			"number" => {
				self.exact(value).ok_or_else(|| refuse("numbers"))?.into()
			}
			"checkbox" => value
				.as_bool()
				.map_err(|_| refuse("true and false"))?
				.into(),
			"select" | "status" => {
				let wanted = self.wanted();
				let option = self
					.option(text(&wanted)?)
					.ok_or_else(|| refuse(&wanted))?;
				json!({ "id": option.id })
			}
			"multi_select" => {
				let wanted = format!("a list of any {}", self.wanted());
				items(&wanted)?
					.iter()
					.map(|item| {
						item.as_str()
							.ok()
							.and_then(|name| self.option(name))
							.map(|option| json!({ "id": option.id }))
							.ok_or_else(|| refuse(&wanted))
					})
					.collect::<Result<Vec<_>>>()?
					.into()
			}
			"date" => {
				let wanted = "a day, an instant or two with `/` between";
				Self::write_date(text(wanted)?).ok_or_else(|| refuse(wanted))?
			}
			"people" => {
				let wanted = "a list of people, by their ids";
				items(wanted)?
					.iter()
					.map(|person| {
						Self::id_in(person)
							.ok_or_else(|| refuse(wanted))
							.and_then(AssignedPerson::write)
					})
					.collect::<Result<Vec<_>>>()?
					.into()
			}
			"relation" => {
				let wanted = "a list of pages, by their ids";
				items(wanted)?
					.iter()
					.map(|page| {
						let id =
							Self::id_in(page).ok_or_else(|| refuse(wanted))?;
						json!({ "id": NotionId::check("page", id)? }).xok()
					})
					.collect::<Result<Vec<_>>>()?
					.into()
			}
			"files" => {
				let wanted = "a list of files, each its `name` and `url`";
				items(wanted)?
					.iter()
					.map(|file| {
						Self::write_file(file).ok_or_else(|| refuse(wanted))
					})
					.collect::<Result<Vec<_>>>()?
					.into()
			}
			_ => Self::write_place(value).ok_or_else(|| {
				refuse("a place, its `lat`, `lon`, `name` and `address`")
			})?,
		};
		json!({ self.kind(): held }).xok()
	}

	fn option(&self, name: &str) -> Option<&WireOption> {
		self.choices
			.options
			.iter()
			.find(|option| option.name == name)
	}

	fn wanted(&self) -> String {
		let names = self
			.choices
			.options
			.iter()
			.map(|option| format!("`{}`", option.name))
			.collect::<Vec<_>>();
		format!("of {}", names.join(", "))
	}

	/// The id somebody or something is given by, alone or as it was read.
	fn id_in(value: &Value) -> Option<&str> {
		match value {
			Value::Map(map) => map.get("id").ok()?.as_str().ok(),
			value => value.as_str().ok(),
		}
	}

	/// `text` in as many pieces as it takes.
	///
	/// ## Errors
	/// Errors for more than a value has room for.
	pub fn write_text(text: &str) -> Result<Vec<Json>> {
		let mut pieces = vec![String::new()];
		let mut len = 0;
		for char in text.chars() {
			// as a script counts, which is never fewer
			len += char.len_utf16();
			if len > Self::PIECE {
				len = char.len_utf16();
				pieces.push(default());
			}
			if let Some(piece) = pieces.last_mut() {
				piece.push(char);
			}
		}
		if pieces.len() > Self::PIECES {
			bevybail!(
				"Notion takes no text of more than {} characters",
				Self::PIECE * Self::PIECES
			);
		}
		pieces
			.into_iter()
			.filter(|piece| !piece.is_empty())
			.map(
				|piece| json!({ "type": "text", "text": { "content": piece } }),
			)
			.collect::<Vec<_>>()
			.xok()
	}

	/// A number it holds as it is.
	fn exact(&self, value: &Value) -> Option<f64> {
		let is_exact = match value {
			Value::Int(number) => number.unsigned_abs() <= Self::EXACT,
			Value::Uint(number) => *number <= Self::EXACT,
			Value::Float(number) => number.is_finite(),
			_ => false,
		};
		is_exact.then(|| value.as_f64().ok()).flatten()
	}

	/// The value of a date, `None` where the text is none.
	fn write_date(text: &str) -> Option<Json> {
		let (start, end) = match text.split_once('/') {
			Some((start, end)) => (start, Some(end)),
			None => (text, None),
		};
		let part = |text: &str| {
			PrecisionDate::parse(text)
				.ok()
				.and_then(|date| Self::write_time(date))
		};
		match end {
			Some(end) => json!({ "start": part(start)?, "end": part(end)? }),
			None => json!({ "start": part(start)? }),
		}
		.xsome()
	}

	/// A day or an instant, `None` for a month or a year.
	pub fn write_time(date: PrecisionDate) -> Option<String> {
		match date {
			PrecisionDate::YearMonthDay(day) => day.to_string().xsome(),
			PrecisionDate::YearMonthDayTime(time) => Self::time(time).xsome(),
			_ => None,
		}
	}

	/// A file by its address, one Notion hosts being given back as it was read.
	fn write_file(file: &Value) -> Option<Json> {
		let Value::Map(file) = file else {
			return None;
		};
		let field = |key: &str| file.get(key).ok()?.as_str().ok();
		let (name, url) = (field("name")?, field("url")?);
		match field("expires") {
			Some(expires) => json!({
				"type": "file",
				"name": name,
				"file": { "url": url, "expiry_time": expires },
			}),
			None => json!({
				"type": "external",
				"name": name,
				"external": { "url": url },
			}),
		}
		.xsome()
	}

	fn write_place(place: &Value) -> Option<Json> {
		const WORDS: [&str; 4] =
			["name", "address", "aws_place_id", "google_place_id"];
		let Value::Map(place) = place else {
			return None;
		};
		let number = |key: &str| place.get(key).ok()?.as_f64().ok();
		let mut held = json!({
			"lat": number("lat")?,
			"lon": number("lon")?,
		});
		for key in WORDS {
			if let Ok(value) = place.get(key) {
				held[key] = value.as_str().ok()?.into();
			}
		}
		held.xsome()
	}

	// ---- looked for ----

	/// Where the rows holding `value` are, by
	/// [filter data source entries](https://developers.notion.com/reference/filter-data-source-entries).
	/// The conditions may let others by, never leave one out.
	pub fn seek(&self, value: &Value) -> Sought {
		let kind = self.kind();
		let when = |condition: Json| json!({ "property": self.name(), kind: condition });
		let equals =
			|value: Json| Sought::Where(vec![when(json!({ "equals": value }))]);
		let holds =
			|id: &str| Sought::Where(vec![when(json!({ "contains": id }))]);
		if matches!(value, Value::Null) {
			return match kind {
				// each always holds something
				"checkbox" | "created_time" | "last_edited_time"
				| "created_by" | "last_edited_by" => Sought::Nowhere,
				"title" | "rich_text" | "email" | "phone_number" | "url"
				| "number" | "select" | "status" | "multi_select" | "date"
				| "people" | "relation" | "files" => {
					Sought::Where(vec![when(json!({ "is_empty": true }))])
				}
				_ => Sought::Everywhere,
			};
		}
		let text = value.as_str().ok();
		let first = match value {
			Value::List(items) => items.first(),
			_ => None,
		};
		match kind {
			"title" | "rich_text" | "email" | "phone_number" | "url" => {
				match text {
					None | Some("") => Sought::Nowhere,
					// longer than a condition is sure to take
					Some(text) if text.len() > Self::PIECE => {
						Sought::Everywhere
					}
					Some(text) => equals(text.into()),
				}
			}
			"number" => match value.as_f64() {
				Ok(number) if number.is_finite() => equals(number.into()),
				_ => Sought::Nowhere,
			},
			"checkbox" => match value.as_bool() {
				Ok(is_checked) => equals(is_checked.into()),
				Err(_) => Sought::Nowhere,
			},
			"select" | "status" => {
				match text.and_then(|name| self.option(name)) {
					Some(option) => equals(option.name.as_str().into()),
					None => Sought::Nowhere,
				}
			}
			"multi_select" => match first
				.and_then(|name| name.as_str().ok())
				.and_then(|name| self.option(name))
			{
				Some(option) => holds(&option.name),
				None => Sought::Nowhere,
			},
			"date" | "created_time" | "last_edited_time" => {
				let start = text
					.and_then(|text| text.split('/').next())
					.and_then(|start| PrecisionDate::parse(start).ok())
					.and_then(|start| start.timestamp().ok());
				let Some(start) = start else {
					return Sought::Nowhere;
				};
				// the days around it, whichever zone each is told in
				let day = Date::from(start);
				Sought::Where(
					[("on_or_after", -1), ("on_or_before", 1)]
						.into_iter()
						.map(|(bound, days)| {
							let day = day.add_days(days).to_string();
							when(json!({ bound: day }))
						})
						.collect(),
				)
			}
			"unique_id" => match text
				.and_then(|text| text.rsplit('-').next())
				.and_then(|number| number.parse::<i64>().ok())
			{
				Some(number) => equals(number.into()),
				None => Sought::Nowhere,
			},
			"people" | "relation" => match first
				.and_then(Self::id_in)
				// a condition takes a group by its own id
				.map(|id| AssignedPerson::group(id).unwrap_or(id))
			{
				Some(id) => match NotionId::check("page", id) {
					Ok(id) => holds(&id),
					Err(_) => Sought::Nowhere,
				},
				None => Sought::Everywhere,
			},
			_ => Sought::Everywhere,
		}
	}
}

/// Somebody a people property holds: a person, a bot or a group of people.
pub(crate) struct AssignedPerson;

impl AssignedPerson {
	/// Tells the id of a group from that of a user.
	const GROUP: &'static str = "group-";

	pub fn group(id: &str) -> Option<&str> { id.strip_prefix(Self::GROUP) }

	/// The id by which [`Self::write`] knows somebody.
	pub fn id_of(person: &Json) -> SmolStr {
		let id = person["id"].as_str().unwrap_or_default();
		match person["object"] == "group" {
			true => format!("{}{id}", Self::GROUP).into(),
			false => id.into(),
		}
	}

	pub fn write(id: &str) -> Result<Json> {
		match Self::group(id) {
			Some(group) => json!({
				"object": "group",
				"id": NotionId::check("group", group)?,
			}),
			None => json!({
				"object": "user",
				"id": NotionId::check("user", id)?,
			}),
		}
		.xok()
	}

	/// `person` as somebody a task is assigned to, by their id where the token
	/// may not know their name.
	pub fn assignee(person: &Json) -> Result<TaskAssignee> {
		let id = Self::id_of(person);
		TaskAssignee {
			name: person["name"]
				.as_str()
				.or_else(|| person["person"]["email"].as_str())
				.map_or_else(|| id.clone(), SmolStr::new),
			kind: match (person["object"].as_str(), person["type"].as_str()) {
				(Some("group"), _) => AssigneeKind::Team,
				(_, Some("person")) => AssigneeKind::Person,
				(_, Some("bot")) => AssigneeKind::Agent,
				(_, kind) => {
					AssigneeKind::Unknown(kind.unwrap_or("user").into())
				}
			},
			id: AssigneeId::parse(&id)?,
		}
		.xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn column(kind: &str) -> PropertyColumn {
		PropertyColumn {
			property: WireProperty {
				id: "a%3Ab".into(),
				name: "Held".into(),
				kind: kind.into(),
				description: None,
				settings: default(),
			},
			choices: WireChoices {
				options: ["Low", "High"]
					.map(|name| WireOption {
						id: format!("id-{name}").into(),
						name: name.into(),
					})
					.into(),
				groups: default(),
			},
		}
	}

	const PAGE: &str = "59833787-2cf9-4fdf-8782-e53db20768a5";

	/// What is written reads back, as an answer holds it.
	#[beet::test]
	fn writes_what_it_reads() {
		let place = Value::Map(Map::new([
			("lat", Value::Float(-34.5)),
			("lon", Value::Int(150)),
			("name", Value::Str("The shed".into())),
		]));
		let file = Value::Map(Map::new([
			("name", "plan.pdf"),
			("url", "https://example.com/plan.pdf"),
		]));
		let hosted = Value::Map(Map::new([
			("name", "plan.pdf"),
			("url", "https://files.example.com/plan.pdf"),
			("expires", "2027-03-01T09:30:00.000Z"),
		]));
		for (kind, value) in [
			("number", Value::Int(3)),
			("number", Value::Float(1.5)),
			("checkbox", Value::Bool(true)),
			("url", "https://example.com".into()),
			("date", "2027-03-01".into()),
			("date", "2027-03-01T09:30:00Z".into()),
			("date", "2027-03-01/2027-03-04".into()),
			("relation", Value::List(vec![PAGE.into()])),
			("files", Value::List(vec![file, hosted])),
			("place", place),
		] {
			let column = column(kind);
			let written = column.write(&value).unwrap();
			PropertyColumn::read_kind(kind, &written[kind]).xpect_eq(value);
			for empty in [Value::Null, "".into()] {
				let cleared = column.write(&empty).unwrap();
				let expected = match kind {
					"checkbox" => Value::Bool(false),
					_ => Value::Null,
				};
				PropertyColumn::read_kind(kind, &cleared[kind])
					.xpect_eq(expected);
			}
		}
	}

	/// Whatever a column does not hold is refused, a choice there is none of
	/// among them.
	#[beet::test]
	fn refuses_what_it_does_not_hold() {
		for (kind, value) in [
			("rich_text", Value::Int(1)),
			("number", "1".into()),
			("number", Value::Int(i64::MAX)),
			("number", Value::Float(f64::NAN)),
			("select", "Medium".into()),
			("select", "low".into()),
			("status", "Medium".into()),
			(
				"multi_select",
				Value::List(vec!["Low".into(), "Other".into()]),
			),
			("multi_select", "Low".into()),
			("date", "2027-03".into()),
			("date", "soon".into()),
			("people", Value::List(vec!["Wren".into()])),
			("files", Value::List(vec!["plan.pdf".into()])),
			("place", "The shed".into()),
		] {
			column(kind).write(&value).xpect_err();
		}
		column("formula")
			.write(&Value::Int(1))
			.unwrap_err()
			.downcast_ref::<SharedTablesError>()
			.unwrap()
			.clone()
			.xpect_eq(SharedTablesError::NotWritable {
				column: "Held".into(),
			});
	}

	/// Text too long for one piece is written in several, none too long and
	/// nothing lost.
	#[beet::test]
	fn parts_long_text() {
		let text = "wren 🐦 ".repeat(1_000);
		let pieces = PropertyColumn::write_text(&text).unwrap();
		pieces.len().xpect_eq(4);
		let content = |piece: &Json| {
			piece["text"]["content"].as_str().unwrap().to_string()
		};
		pieces
			.iter()
			.all(|piece| content(piece).encode_utf16().count() <= 2_000)
			.xpect_true();
		pieces
			.iter()
			.map(content)
			.collect::<String>()
			.xpect_eq(text);
		PropertyColumn::write_text(&"a".repeat(200_001)).xpect_err();
	}

	/// What Notion works out reads as what it came to.
	#[beet::test]
	fn reads_what_is_worked_out() {
		for (kind, value, expected) in [
			(
				"formula",
				json!({ "type": "string", "string": "late" }),
				Value::Str("late".into()),
			),
			(
				"formula",
				json!({ "type": "boolean", "boolean": false }),
				Value::Bool(false),
			),
			(
				"formula",
				json!({ "type": "date", "date": { "start": "2027-03-01T09:30:00.000+11:00" } }),
				Value::Str("2027-02-28T22:30:00Z".into()),
			),
			(
				"rollup",
				json!({ "type": "array", "array": [
					{ "type": "number", "number": 2 },
					{ "type": "title", "title": [{ "plain_text": "Beds" }] },
				] }),
				Value::List(vec![Value::Int(2), "Beds".into()]),
			),
			(
				"rollup",
				json!({ "type": "unsupported", "unsupported": {} }),
				Value::Null,
			),
			(
				"unique_id",
				json!({ "prefix": "TASK", "number": 42 }),
				Value::Str("TASK-42".into()),
			),
			("button", json!({}), Value::Null),
		] {
			PropertyColumn::read_kind(kind, &value).xpect_eq(expected);
		}
	}

	/// A value is sought by a condition where Notion has one.
	#[beet::test]
	fn seeks_by_kind() {
		let sought = |kind: &str, value: Value| column(kind).seek(&value);
		sought("select", "Low".into()).xpect_eq(Sought::Where(vec![json!({
			"property": "Held",
			"select": { "equals": "Low" },
		})]));
		// it would be refused, there being none
		sought("select", "Medium".into()).xpect_eq(Sought::Nowhere);
		sought("date", "2027-03-01T09:30:00Z".into()).xpect_eq(Sought::Where(
			vec![
				json!({
					"property": "Held",
					"date": { "on_or_after": "2027-02-28" },
				}),
				json!({
					"property": "Held",
					"date": { "on_or_before": "2027-03-02" },
				}),
			],
		));
		sought("unique_id", "TASK-42".into()).xpect_eq(Sought::Where(vec![
			json!({ "property": "Held", "unique_id": { "equals": 42 } }),
		]));
		let group = Value::List(vec![format!("group-{PAGE}").into()]);
		sought("people", group).xpect_eq(Sought::Where(vec![json!({
			"property": "Held",
			"people": { "contains": PAGE },
		})]));
		sought("number", Value::Null).xpect_eq(Sought::Where(vec![json!({
			"property": "Held",
			"number": { "is_empty": true },
		})]));
		sought("formula", 1i64.into()).xpect_eq(Sought::Everywhere);
	}
}
