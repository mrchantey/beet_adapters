//! What Jotform sends, by
//! [its reference](https://www.jotform.com/developers/api/).
//!
//! Its examples say little of an answer's shape, so those are as Jotform's own
//! [answer renderer](https://www.npmjs.com/package/jotform-answer-fields-dev-pack)
//! is given them.
use beet::prelude::*;
use serde::Deserializer;
use serde_json::Value as Json;
use std::collections::BTreeMap;

/// What every answer is within.
#[derive(Deserialize)]
pub(crate) struct WireContent<T> {
	pub content: T,
}

/// A page of a list.
#[derive(Deserialize)]
pub(crate) struct WirePage<T> {
	pub content: Vec<T>,
}

impl<T> WirePage<T> {
	/// Whether more may follow:
	/// ["Stop at an empty page"](https://www.jotform.com/developers/api/form-submissions/),
	/// one that was not filled saying nothing of the next.
	pub fn may_follow(&self) -> bool { !self.content.is_empty() }
}

#[derive(Deserialize)]
pub(crate) struct WireUser {
	pub username: SmolStr,
	#[serde(default, deserialize_with = "text")]
	pub name: SmolStr,
}

/// What is kept by a key, one with nothing in it being written as a list.
pub(crate) struct WireKeyed<T>(pub BTreeMap<SmolStr, T>);

impl<'de, T: DeserializeOwned> Deserialize<'de> for WireKeyed<T> {
	fn deserialize<D: Deserializer<'de>>(
		deserializer: D,
	) -> std::result::Result<Self, D::Error> {
		use serde::de::Error;
		match Json::deserialize(deserializer)? {
			keyed @ Json::Object(_) => serde_json::from_value(keyed)
				.map(Self)
				.map_err(Error::custom),
			Json::Array(list) if !list.is_empty() => {
				Err(Error::custom("expected what is kept by a key"))
			}
			_ => Self(BTreeMap::new()).xok(),
		}
	}
}

#[derive(Deserialize)]
pub(crate) struct WireForm {
	#[serde(deserialize_with = "text")]
	pub id: SmolStr,
	#[serde(default, deserialize_with = "text")]
	pub title: SmolStr,
	#[serde(default, deserialize_with = "text")]
	pub status: SmolStr,
}

/// What a form is set to, its questions aside.
#[derive(Deserialize)]
pub(crate) struct WireProperties {
	#[serde(default, deserialize_with = "text")]
	pub title: SmolStr,
	#[serde(default)]
	conditions: Json,
}

impl WireProperties {
	/// Whether a [condition](https://www.jotform.com/developers/api/properties/)
	/// may pass over a question, ie "Show or Hide a form field" or "Skip to a
	/// page or end of the form".
	pub fn may_pass_over(&self) -> bool {
		let conditions = unpacked(&self.conditions);
		let conditions = match &conditions {
			Json::Array(list) => list.iter().collect::<Vec<_>>(),
			Json::Object(keyed) => keyed.values().collect(),
			_ => Vec::new(),
		};
		conditions.into_iter().any(|condition| {
			let is_kind_harmless =
				condition.get("type").and_then(Json::as_str).is_some_and(
					|kind| matches!(kind, "email" | "url" | "message"),
				);
			let is_disabled = condition
				.get("disabled")
				.is_some_and(|disabled| text_of(disabled) == "1");
			!is_kind_harmless && !is_disabled
		})
	}
}

/// A question by its properties, each of them text.
#[derive(Deserialize)]
pub(crate) struct WireQuestion(BTreeMap<SmolStr, Json>);

impl WireQuestion {
	/// A property, empty where it has none.
	pub fn get(&self, name: &str) -> SmolStr {
		self.0.get(name).map(text_of).unwrap_or_default()
	}

	pub fn is(&self, name: &str) -> bool { self.get(name) == "Yes" }

	/// A property that is a list, "separated with pipe character".
	pub fn list(&self, name: &str) -> Vec<SmolStr> {
		self.get(name)
			.split('|')
			.map(str::trim)
			.filter(|item| !item.is_empty())
			.map(SmolStr::new)
			.collect()
	}

	/// The words under each part of it, by the part.
	pub fn sublabel(&self, part: &str) -> SmolStr {
		self.0
			.get("sublabels")
			.map(unpacked)
			.and_then(|labels| labels.get(part).map(text_of))
			.unwrap_or_default()
	}

	/// Its place, a form being given in no order.
	pub fn order(&self) -> u32 { self.get("order").parse().unwrap_or(u32::MAX) }
}

#[derive(Deserialize)]
pub(crate) struct WireSubmission {
	#[serde(deserialize_with = "text")]
	pub id: SmolStr,
	#[serde(deserialize_with = "text")]
	pub form_id: SmolStr,
	#[serde(deserialize_with = "text")]
	pub created_at: SmolStr,
	/// Empty until it is edited.
	#[serde(default, deserialize_with = "text")]
	pub updated_at: SmolStr,
	#[serde(default, deserialize_with = "text")]
	pub status: SmolStr,
	pub answers: WireKeyed<WireAnswer>,
}

/// A question as one response has it, with no answer where none was given.
#[derive(Deserialize)]
pub(crate) struct WireAnswer {
	#[serde(default, deserialize_with = "text")]
	pub r#type: SmolStr,
	#[serde(default)]
	pub answer: Json,
	/// Several parts as a person would write them.
	#[serde(default, rename = "prettyFormat", deserialize_with = "text")]
	pub pretty: SmolStr,
}

/// What Jotform may write as text or as a number, nothing being empty.
fn text<'de, D: Deserializer<'de>>(
	deserializer: D,
) -> std::result::Result<SmolStr, D::Error> {
	Json::deserialize(deserializer).map(|value| text_of(&value))
}

pub(crate) fn text_of(value: &Json) -> SmolStr {
	match value {
		Json::String(text) => text.as_str().into(),
		Json::Null => SmolStr::default(),
		value => value.to_string().into(),
	}
}

/// What may be written as JSON within text.
pub(crate) fn unpacked(value: &Json) -> Json {
	value
		.as_str()
		.and_then(|text| serde_json::from_str(text).ok())
		.unwrap_or_else(|| value.clone())
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn follows_until_an_empty_page() {
		let follows = |content: &str| {
			let page = format!(
				r#"{{"content":{content},"resultSet":{{"offset":0,"limit":20}}}}"#
			);
			serde_json::from_str::<WirePage<u32>>(&page)
				.unwrap()
				.may_follow()
		};
		follows("[1]").xpect_true();
		follows("[]").xpect_false();
	}
}
