//! SurveyMonkey's own shapes, as
//! [its reference](https://api.surveymonkey.com/v3/docs) has them. An id is
//! text in its examples and a number in some of its tables, so each is read
//! either way.
use beet::prelude::*;
use serde::Deserializer;
use serde_json::Value as Json;

/// A page of anything.
#[derive(Deserialize)]
pub(crate) struct WirePage<T> {
	pub data: Vec<T>,
	#[serde(default)]
	pub links: WireLinks,
}

/// Where the other pages are, `next` being there while more follow.
#[derive(Default, Deserialize)]
pub(crate) struct WireLinks {
	#[serde(default)]
	pub next: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct WireUser {
	#[serde(deserialize_with = "text")]
	pub id: SmolStr,
	pub username: SmolStr,
}

/// A survey as it is listed.
#[derive(Deserialize)]
pub(crate) struct WireSurveySummary {
	#[serde(deserialize_with = "text")]
	pub id: SmolStr,
	pub title: String,
}

/// A survey and all it asks.
#[derive(Deserialize)]
pub(crate) struct WireSurvey {
	pub title: String,
	/// What each is called, by its name.
	#[serde(default, deserialize_with = "or_default")]
	pub custom_variables: std::collections::BTreeMap<SmolStr, SmolStr>,
	pub pages: Vec<WireSurveyPage>,
}

#[derive(Deserialize)]
pub(crate) struct WireSurveyPage {
	#[serde(default)]
	pub questions: Vec<WireQuestion>,
}

#[derive(Clone, Deserialize)]
pub(crate) struct WireQuestion {
	#[serde(deserialize_with = "text")]
	pub id: SmolStr,
	#[serde(default)]
	pub headings: Vec<WireHeading>,
	/// "Corresponds with being deleted in the UI" where it is not.
	#[serde(default = "is_shown")]
	pub visible: bool,
	pub family: SmolStr,
	#[serde(default, deserialize_with = "text")]
	pub subtype: SmolStr,
	#[serde(default, deserialize_with = "or_default")]
	pub validation: WireValidation,
	#[serde(default, deserialize_with = "or_default")]
	pub answers: WireOptions,
	#[serde(default, deserialize_with = "or_default")]
	pub display_options: WireDisplay,
}

/// One of the wordings a question may be asked in.
#[derive(Clone, Deserialize)]
pub(crate) struct WireHeading {
	#[serde(default, deserialize_with = "text")]
	pub heading: SmolStr,
}

#[derive(Default, Clone, Deserialize)]
#[serde(default)]
pub(crate) struct WireValidation {
	#[serde(deserialize_with = "text")]
	pub r#type: SmolStr,
	#[serde(deserialize_with = "text")]
	pub min: SmolStr,
	#[serde(deserialize_with = "text")]
	pub max: SmolStr,
}

#[derive(Default, Clone, Deserialize)]
#[serde(default)]
pub(crate) struct WireDisplay {
	#[serde(deserialize_with = "text")]
	pub display_type: SmolStr,
	#[serde(deserialize_with = "text")]
	pub left_label: SmolStr,
	#[serde(deserialize_with = "text")]
	pub right_label: SmolStr,
}

/// What a question may be answered with.
#[derive(Default, Clone, Deserialize)]
#[serde(default)]
pub(crate) struct WireOptions {
	pub choices: Vec<WireOption>,
	pub rows: Vec<WireOption>,
	pub cols: Vec<WireOption>,
	/// A list as one is made and an object as it is read.
	#[serde(deserialize_with = "one_or_many")]
	pub other: Vec<WireOption>,
}

/// A choice, a row, a column, or the box another answer is typed in.
#[derive(Clone, Deserialize)]
pub(crate) struct WireOption {
	#[serde(deserialize_with = "text")]
	pub id: SmolStr,
	#[serde(default, deserialize_with = "text")]
	pub text: SmolStr,
	#[serde(default, deserialize_with = "text")]
	pub description: SmolStr,
	/// Of a contact's part, ie `city`.
	#[serde(default, deserialize_with = "text")]
	pub r#type: SmolStr,
	#[serde(default = "is_shown")]
	pub visible: bool,
	#[serde(default)]
	pub position: u32,
	#[serde(default)]
	pub weight: Option<f64>,
	/// The choice saying that none applies.
	#[serde(default)]
	pub is_na: bool,
	/// Of a column.
	#[serde(default)]
	pub choices: Vec<WireOption>,
	/// Of the box, whether it stands for a choice, being a comment beside them
	/// where it does not.
	#[serde(default)]
	pub is_answer_choice: Option<bool>,
}

#[derive(Deserialize)]
pub(crate) struct WireResponse {
	#[serde(deserialize_with = "text")]
	pub id: SmolStr,
	#[serde(deserialize_with = "text")]
	pub survey_id: SmolStr,
	pub response_status: SmolStr,
	/// When it was begun.
	pub date_created: SmolStr,
	pub date_modified: SmolStr,
	/// How long was spent on it, in seconds.
	#[serde(default)]
	pub total_time: u64,
	#[serde(default, deserialize_with = "or_default")]
	pub custom_variables: std::collections::BTreeMap<SmolStr, Json>,
	#[serde(default)]
	pub pages: Vec<WireResponsePage>,
}

#[derive(Deserialize)]
pub(crate) struct WireResponsePage {
	#[serde(default)]
	pub questions: Vec<WireAnswered>,
}

/// A question that was answered.
#[derive(Deserialize)]
pub(crate) struct WireAnswered {
	#[serde(deserialize_with = "text")]
	pub id: SmolStr,
	#[serde(default)]
	pub answers: Vec<Json>,
}

/// One thing said, naming what it picks by id.
#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub(crate) struct WireAnswer {
	#[serde(deserialize_with = "text")]
	pub choice_id: SmolStr,
	#[serde(deserialize_with = "text")]
	pub row_id: SmolStr,
	#[serde(deserialize_with = "text")]
	pub col_id: SmolStr,
	#[serde(deserialize_with = "text")]
	pub other_id: SmolStr,
	#[serde(deserialize_with = "text")]
	pub text: SmolStr,
	#[serde(deserialize_with = "text")]
	pub download_url: SmolStr,
	#[serde(deserialize_with = "text")]
	pub content_type: SmolStr,
}

/// A webhook as it is listed, which leaves out where it posts.
#[derive(Deserialize)]
pub(crate) struct WireWebhook {
	#[serde(deserialize_with = "text")]
	pub id: SmolStr,
	#[serde(default, deserialize_with = "text")]
	pub name: SmolStr,
}

/// What a webhook posts.
#[derive(Deserialize)]
pub(crate) struct WireDelivery {
	pub event_type: SmolStr,
	#[serde(deserialize_with = "text")]
	pub object_id: SmolStr,
	pub resources: WireResources,
}

#[derive(Deserialize)]
pub(crate) struct WireResources {
	#[serde(default, deserialize_with = "text")]
	pub survey_id: SmolStr,
}

impl WireResponse {
	pub const COMPLETED: &'static str = "completed";

	fn time(text: &str) -> Result<Timestamp> {
		Timestamp::parse_rfc3339(text)
			.ok_or_else(|| bevyhow!("SurveyMonkey gave the time `{text}`"))
	}

	/// When it was begun and the time spent on it, which for one filled in at
	/// one sitting is when it was sent.
	pub fn submitted(&self) -> Result<Timestamp> {
		(Self::time(&self.date_created)? + Duration::from_secs(self.total_time))
			.min(self.modified()?)
			.xok()
	}

	pub fn modified(&self) -> Result<Timestamp> {
		Self::time(&self.date_modified)
	}
}

fn is_shown() -> bool { true }

/// What may be written as text or as a number, nothing being empty.
pub(crate) fn text<'de, D: Deserializer<'de>>(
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

/// What may be `null`.
fn or_default<'de, D, T>(deserializer: D) -> std::result::Result<T, D::Error>
where
	D: Deserializer<'de>,
	T: Default + Deserialize<'de>,
{
	Option::<T>::deserialize(deserializer).map(Option::unwrap_or_default)
}

/// What may be one alone, a list or `null`.
fn one_or_many<'de, D>(
	deserializer: D,
) -> std::result::Result<Vec<WireOption>, D::Error>
where
	D: Deserializer<'de>,
{
	match Json::deserialize(deserializer)? {
		Json::Null => Vec::new(),
		Json::Array(many) => many,
		one => vec![one],
	}
	.into_iter()
	.map(|one| serde_json::from_value(one).map_err(serde::de::Error::custom))
	.collect()
}
