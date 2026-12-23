//! An answer in the contract's words.
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

impl WireAnswer {
	/// What the part `part` of the question `question` goes by, a `/` escaped
	/// since an id is one path segment.
	pub fn part_id(question: &str, part: &str) -> SmolStr {
		format!("{question}:{}", part.trim().replace('/', "%2F")).into()
	}

	/// Each answer to the question `question`, one for every part of it, and
	/// none for what was left empty.
	///
	/// Read by its own type, the question having perhaps changed since.
	pub fn read(self, question: &SmolStr) -> Result<Vec<(SmolStr, Value)>> {
		if is_empty(&self.answer) {
			return Vec::new().xok();
		}
		let one = |value| vec![(question.clone(), value)];
		match (self.kind(), &self.answer) {
			("fullname" | "address", Json::Object(parts)) => parts
				.iter()
				.filter(|(_, value)| !is_empty(value))
				.map(|(part, value)| {
					(Self::part_id(question, part), Value::Str(text_of(value)))
				})
				.collect(),
			("matrix", Json::Object(rows)) => rows
				.iter()
				.map(|(row, value)| (row, unpacked_list(value)))
				.filter(|(_, value)| !is_empty(value))
				.map(|(row, value)| {
					let value = match value {
						Json::Array(cells) => texts(&cells),
						value => Value::Str(text_of(&value)),
					};
					(Self::part_id(question, row), value)
				})
				.collect(),
			("number" | "spinner" | "rating" | "scale" | "slider", value) => {
				let text = text_of(value);
				one(match text.parse::<f64>() {
					Ok(number) => Value::Float(number),
					Err(_) => Value::Str(text),
				})
			}
			("checkbox", value) => one(match value {
				Json::Array(chosen) => texts(chosen),
				// another typed beside those there are
				Json::Object(chosen) => texts(chosen.values()),
				value => texts([value]),
			}),
			("fileupload", value) => {
				let addresses = match value {
					Json::Array(list) => list.iter().collect(),
					Json::Object(keyed) => keyed.values().collect(),
					value => vec![value],
				};
				one(files(addresses)?)
			}
			("dropdown" | "radio", value) => one(chosen(value)?),
			("phone", value) => one(Value::Str(self.or_pretty(phone(value)))),
			("datetime" | "birthdate", value) => {
				one(Value::Str(self.or_pretty(date(value))))
			}
			("time", value) => one(Value::Str(self.or_pretty(time(value)))),
			(
				"textbox" | "textarea" | "email" | "autocomp" | "hidden"
				| "autoincrement",
				value,
			) => one(Value::Str(text_of(value))),
			// as Jotform has it
			(_, value) => one(Value::from_serde(value.clone())?),
		}
		.xok()
	}

	fn kind(&self) -> &str {
		self.r#type.strip_prefix("control_").unwrap_or(&self.r#type)
	}

	/// What was read, or as a person would write it, or all that is there.
	fn or_pretty(&self, read: Option<String>) -> SmolStr {
		match (read, &self.answer) {
			(Some(read), _) => read.into(),
			(None, _) if !self.pretty.is_empty() => self.pretty.clone(),
			(None, Json::Object(parts)) => parts
				.values()
				.map(text_of)
				.filter(|part| !part.is_empty())
				.collect::<Vec<_>>()
				.join(" ")
				.into(),
			(None, value) => text_of(value),
		}
	}
}

/// Nothing at all, or nothing in any part.
fn is_empty(value: &Json) -> bool {
	match value {
		Json::Null | Json::Bool(false) => true,
		Json::String(text) => text.trim().is_empty(),
		Json::Array(list) => list.iter().all(is_empty),
		Json::Object(parts) => parts.values().all(is_empty),
		_ => false,
	}
}

fn texts<'a>(values: impl IntoIterator<Item = &'a Json>) -> Value {
	values
		.into_iter()
		.map(|value| Value::Str(text_of(value)))
		.collect::<Vec<_>>()
		.xmap(Value::List)
}

/// A row of several cells is a list written as text.
fn unpacked_list(value: &Json) -> Json {
	match unpacked(value) {
		list @ Json::Array(_) => list,
		_ => value.clone(),
	}
}

/// A choice, or what was typed in place of one, or several where the question
/// takes them.
fn chosen(value: &Json) -> Result<Value> {
	match value {
		Json::Object(parts) if parts.len() == 1 => {
			Value::Str(parts.values().map(text_of).map(String::from).collect())
		}
		Json::Array(list) if list.len() == 1 => Value::Str(text_of(&list[0])),
		Json::Array(list) => texts(list),
		Json::Object(_) => Value::from_serde(value.clone())?,
		value => Value::Str(text_of(value)),
	}
	.xok()
}

/// "Open it over HTTPS even if the response shows HTTP", its name being the
/// last of the
/// [address](https://www.jotform.com/developers/api/form-id-files/).
fn files(addresses: Vec<&Json>) -> Result<Value> {
	let files = addresses
		.into_iter()
		.filter(|address| !is_empty(address))
		.map(|address| {
			let address = text_of(address);
			let address = match address.strip_prefix("http://") {
				Some(rest) => format!("https://{rest}"),
				None => address.to_string(),
			};
			let url = Url::parse(address)?;
			FormFile {
				name: url
					.path()
					.last()
					.filter(|name| !name.is_empty())
					.cloned(),
				source: FormFileSource::Url(url),
				media_type: None,
			}
			.xok()
		})
		.collect::<Result<Vec<_>>>()?;
	FormFile::answer(&files)
}

/// The part `name` of an answer, `None` where it is empty.
fn part(value: &Json, name: &str) -> Option<SmolStr> {
	value
		.get(name)
		.map(text_of)
		.filter(|text| !text.trim().is_empty())
}

/// `(312) 2992320` whole, or of its parts.
fn phone(value: &Json) -> Option<String> {
	if let Some(full) = part(value, "full") {
		return full.to_string().xsome();
	}
	let country = part(value, "country")
		.map(|code| format!("+{}", code.trim_start_matches('+')));
	let number = country
		.into_iter()
		.chain(
			["area", "phone"]
				.into_iter()
				.filter_map(|name| part(value, name))
				.map(String::from),
		)
		.collect::<Vec<_>>()
		.join(" ");
	(!number.is_empty()).then_some(number)
}

/// A day, and a time of it where one was asked, in no zone.
fn date(value: &Json) -> Option<String> {
	const MONTHS: [&str; 12] = [
		"January",
		"February",
		"March",
		"April",
		"May",
		"June",
		"July",
		"August",
		"September",
		"October",
		"November",
		"December",
	];
	let [year, month, day] =
		["year", "month", "day"].map(|name| part(value, name));
	let month = month?;
	let month = match month.parse::<u32>() {
		Ok(month) => month,
		Err(_) => {
			let place = MONTHS.iter().position(|name| *name == month)?;
			place as u32 + 1
		}
	};
	let date = Date::from_civil(year?.parse().ok()?, month, day?.parse().ok()?)
		.ok()?;
	match clock(value, ["hour", "min", "ampm"]) {
		Some(time) => format!("{date}T{time}"),
		None => date.to_string(),
	}
	.xsome()
}

/// A time of day, or the first and last of a range.
fn time(value: &Json) -> Option<String> {
	let from = clock(value, ["hourSelect", "minuteSelect", "ampm"])?;
	let until =
		clock(value, ["hourSelectRange", "minuteSelectRange", "ampmRange"]);
	match until {
		Some(until) => format!("{from}/{until}"),
		None => from,
	}
	.xsome()
}

/// `14:10`, by the names of its hour, its minute and its half of the day.
fn clock(value: &Json, [hour, minute, half]: [&str; 3]) -> Option<String> {
	let hour = part(value, hour)?.parse::<u32>().ok()?;
	let minute = part(value, minute)?.parse::<u32>().ok()?;
	let hour = match part(value, half).as_deref() {
		Some("PM") if hour < 12 => hour + 12,
		Some("AM") if hour == 12 => 0,
		_ => hour,
	};
	(hour < 24 && minute < 60).then(|| format!("{hour:02}:{minute:02}"))
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::json;

	fn read(kind: &str, answer: Json) -> Vec<(SmolStr, Value)> {
		serde_json::from_value::<WireAnswer>(json!({
			"type": format!("control_{kind}"),
			"answer": answer,
		}))
		.unwrap()
		.read(&"4".into())
		.unwrap()
	}

	#[beet::test]
	fn reads_one_answer() {
		for (kind, answer, expected) in [
			(
				"birthdate",
				json!({ "month": "October", "day": "11", "year": "2018" }),
				"2018-10-11",
			),
			(
				"datetime",
				json!({ "year": "2018", "month": "10", "day": "31", "hour": "2", "min": "10", "ampm": "PM" }),
				"2018-10-31T14:10",
			),
			(
				"time",
				json!({ "hourSelect": "12", "minuteSelect": "00", "ampm": "AM" }),
				"00:00",
			),
			(
				"time",
				json!({ "hourSelect": "9", "minuteSelect": "00", "hourSelectRange": "17", "minuteSelectRange": "30" }),
				"09:00/17:30",
			),
			(
				"phone",
				json!({ "country": "90", "area": "312", "phone": "2992320" }),
				"+90 312 2992320",
			),
			(
				"phone",
				json!({ "area": "312", "phone": "2992320", "full": "(312) 2992320" }),
				"(312) 2992320",
			),
			("radio", json!({ "other": "Raku" }), "Raku"),
			("dropdown", json!(["Studio"]), "Studio"),
			// no date there is, so all that was given
			(
				"birthdate",
				json!({ "day": "11", "month": "", "year": "2018" }),
				"11 2018",
			),
			("number", json!("a few"), "a few"),
		] {
			read(kind, answer)
				.xpect_eq(vec![("4".into(), Value::Str(expected.into()))]);
		}
	}

	#[beet::test]
	fn reads_each_part() {
		let texts = |texts: &[&str]| {
			Value::List(
				texts
					.iter()
					.map(|text| Value::Str((*text).into()))
					.collect(),
			)
		};
		read(
			"fullname",
			json!({ "first": "John", "middle": "", "last": "Smith" }),
		)
		.xpect_eq(vec![
			("4:first".into(), "John".into()),
			("4:last".into(), "Smith".into()),
		]);
		read(
			"matrix",
			json!({
				"Completion/ Punchlist": "Satisfied",
				"Quality ": "[\"Yes\",\"\"]",
				"Safety": "[\"\",\"\"]",
			}),
		)
		.xpect_eq(vec![
			("4:Completion%2F Punchlist".into(), "Satisfied".into()),
			("4:Quality".into(), texts(&["Yes", ""])),
		]);
		read("checkbox", json!({ "0": "Glaze", "other": "Raku" }))
			.xpect_eq(vec![("4".into(), texts(&["Glaze", "Raku"]))]);
		for nothing in [
			json!(null),
			json!(""),
			json!([]),
			json!({}),
			json!({ "first": "" }),
		] {
			read("fullname", nothing).xpect_empty();
		}
	}
}
