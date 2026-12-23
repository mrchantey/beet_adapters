//! What Typeform sends, by
//! [its forms](https://www.typeform.com/developers/create/reference/create-form/)
//! and
//! [its responses](https://www.typeform.com/developers/responses/JSON-response-explanation/).
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use std::collections::BTreeMap;

/// A page of forms, counted from one.
#[derive(Deserialize)]
pub(crate) struct WireForms {
	pub page_count: u32,
	pub items: Vec<WireListedForm>,
}

#[derive(Deserialize)]
pub(crate) struct WireListedForm {
	pub id: SmolStr,
	pub title: String,
}

#[derive(Deserialize)]
pub(crate) struct WireForm {
	pub id: SmolStr,
	pub title: SmolStr,
	#[serde(default)]
	pub fields: Vec<WireField>,
	/// What a form's address may carry into every response.
	#[serde(default)]
	pub hidden: Option<Vec<SmolStr>>,
	#[serde(default)]
	pub logic: Option<Vec<WireLogic>>,
	#[serde(default, rename = "_links")]
	pub links: WireLinks,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct WireLinks {
	/// Where the form's responses are, which is only in one data center.
	pub responses: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct WireField {
	pub id: SmolStr,
	#[serde(default)]
	pub r#ref: SmolStr,
	#[serde(default)]
	pub title: SmolStr,
	pub r#type: SmolStr,
	#[serde(default)]
	pub properties: WireProperties,
	#[serde(default)]
	pub validations: WireValidations,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct WireProperties {
	pub description: Option<SmolStr>,
	pub choices: Vec<WireChoice>,
	/// The questions of a group, or the rows of a matrix.
	pub fields: Vec<WireField>,
	pub allow_multiple_selection: bool,
	pub allow_other_choice: bool,
	pub steps: Option<u32>,
	pub start_at_one: bool,
	pub labels: WireScaleLabels,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct WireScaleLabels {
	pub left: Option<SmolStr>,
	pub center: Option<SmolStr>,
	pub right: Option<SmolStr>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct WireValidations {
	pub required: bool,
	pub min_value: Option<f64>,
	pub max_value: Option<f64>,
}

/// What follows an answer, by the `ref` of its question.
#[derive(Deserialize)]
pub(crate) struct WireLogic {
	pub r#type: SmolStr,
	#[serde(default)]
	pub r#ref: SmolStr,
	#[serde(default)]
	pub actions: Vec<WireLogicAction>,
}

#[derive(Deserialize)]
pub(crate) struct WireLogicAction {
	pub action: SmolStr,
}

#[derive(Deserialize)]
pub(crate) struct WireResponses {
	#[serde(default)]
	pub page_count: u32,
	pub items: Vec<WireResponse>,
}

/// One response, listed or posted to a webhook.
#[derive(Deserialize)]
pub(crate) struct WireResponse {
	/// Left out of some, whose `token` is the same.
	#[serde(default)]
	response_id: Option<SmolStr>,
	/// What a page is asked for after.
	pub token: SmolStr,
	submitted_at: SmolStr,
	/// Null where nothing was answered, and in no order.
	#[serde(default)]
	answers: Option<Vec<WireAnswer>>,
	#[serde(default)]
	hidden: Option<BTreeMap<SmolStr, Json>>,
}

/// An answer, its value under the name of its type.
#[derive(Deserialize)]
pub(crate) struct WireAnswer {
	field: WireAnswered,
	r#type: SmolStr,
	#[serde(flatten)]
	values: BTreeMap<SmolStr, Json>,
}

#[derive(Deserialize)]
struct WireAnswered {
	id: SmolStr,
}

/// One or several choices, a checkbox's being listed whole. `other` is what
/// was typed in place of any.
#[derive(Deserialize)]
#[serde(untagged)]
enum WireChosen {
	Listed(Vec<WireChoice>),
	Labels {
		#[serde(default)]
		label: Option<SmolStr>,
		#[serde(default)]
		labels: Vec<SmolStr>,
		#[serde(default)]
		other: Option<SmolStr>,
	},
}

#[derive(Deserialize)]
pub(crate) struct WireChoice {
	#[serde(default)]
	pub label: SmolStr,
}

#[derive(Deserialize)]
struct WireSignature {
	url: String,
}

/// What a webhook is posted, by
/// [its example](https://www.typeform.com/developers/webhooks/example-payload/).
#[derive(Deserialize)]
pub(crate) struct WireDelivery {
	pub event_type: SmolStr,
	#[serde(default)]
	pub form_response: Option<WireDelivered>,
}

#[derive(Deserialize)]
pub(crate) struct WireDelivered {
	pub form_id: SmolStr,
	#[serde(flatten)]
	pub response: WireResponse,
}

impl WireResponse {
	pub fn id(&self) -> &SmolStr {
		self.response_id.as_ref().unwrap_or(&self.token)
	}

	pub fn submitted(&self) -> Result<Timestamp> {
		Timestamp::parse_iso8601(&self.submitted_at).ok_or_else(|| {
			bevyhow!("Typeform gave the time `{}`", self.submitted_at)
		})
	}

	pub fn read(self, form: &FormId) -> Result<FormResponse> {
		let (id, submitted) =
			(FormResponseId::parse(self.id())?, self.submitted()?);
		let mut answers = Map::default();
		for answer in self.answers.unwrap_or_default() {
			let question = answer.field.id.clone();
			if let Some(answer) = answer.read()? {
				answers.insert(question, answer);
			}
		}
		for (name, value) in self.hidden.unwrap_or_default() {
			// one the address left out
			if !value.is_null() && value != "" {
				answers.insert(
					WireForm::hidden_id(&name),
					Value::from_serde(value)?,
				);
			}
		}
		FormResponse {
			id,
			form: form.clone(),
			submitted,
			answers,
		}
		.xok()
	}
}

impl WireAnswer {
	/// As the contract has it, `None` where it is nothing.
	///
	/// Read by its own type and not its question's, which may have been changed
	/// since it was given.
	fn read(mut self) -> Result<Option<Value>> {
		let Some(value) = self
			.values
			.remove(&self.r#type)
			.filter(|value| !value.is_null())
		else {
			return None.xok();
		};
		match self.r#type.as_str() {
			"number" => Value::Float(serde_json::from_value(value)?).xsome(),
			// a day, which the listing gives midnight to
			"date" => serde_json::from_value::<SmolStr>(value)?
				.split('T')
				.next()
				.map(|day| Value::Str(day.into())),
			"choice" => serde_json::from_value::<WireChosen>(value)?
				.labels()
				.into_iter()
				.next()
				.map(Value::Str),
			"choices" => serde_json::from_value::<WireChosen>(value)?
				.labels()
				.into_iter()
				.map(Value::Str)
				.collect::<Vec<_>>()
				.xmap(Value::List)
				.xsome(),
			"file_url" => {
				Self::files(vec![serde_json::from_value(value)?])?.xsome()
			}
			"file_urls" => Self::files(serde_json::from_value(value)?)?.xsome(),
			"signature" => Self::files(vec![
				serde_json::from_value::<WireSignature>(value)?.url,
			])?
			.xsome(),
			// text and a bool as they are, and the vendor's own value of any
			// type there is no word for
			_ => Value::from_serde(value)?.xsome(),
		}
		.xok()
	}

	/// "Do not rely on file_url having a certain structure", so a file goes
	/// without the name its address ends in.
	fn files(urls: Vec<String>) -> Result<Value> {
		let files = urls
			.into_iter()
			.map(|url| {
				FormFile {
					source: FormFileSource::Url(Url::parse(url)?),
					name: None,
					media_type: None,
				}
				.xok()
			})
			.collect::<Result<Vec<_>>>()?;
		FormFile::answer(&files)
	}
}

impl WireChosen {
	fn labels(self) -> Vec<SmolStr> {
		match self {
			Self::Listed(choices) => {
				choices.into_iter().map(|choice| choice.label).collect()
			}
			Self::Labels {
				label,
				labels,
				other,
			} => label.into_iter().chain(labels).chain(other).collect(),
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::json;

	fn read(kind: &str, value: Json) -> Option<Value> {
		serde_json::from_value::<WireAnswer>(json!({
			"field": { "id": "K6TP9oLGgHjl", "type": "short_text" },
			"type": kind,
			kind: value,
		}))
		.unwrap()
		.read()
		.unwrap()
	}

	/// Each as the documentation shows it, some two ways.
	#[beet::test]
	fn reads_each_answer() {
		let labels = |labels: &[&str]| {
			labels
				.iter()
				.map(|label| Value::Str((*label).into()))
				.collect::<Vec<_>>()
				.xmap(Value::List)
				.xsome()
		};
		read("text", json!("Lian")).xpect_eq(Some("Lian".into()));
		read("number", json!(1)).xpect_eq(Some(Value::Float(1.0)));
		read("date", json!("2012-03-20T00:00:00Z"))
			.xpect_eq(Some("2012-03-20".into()));
		read("date", json!("2005-10-15")).xpect_eq(Some("2005-10-15".into()));
		read("choice", json!({ "label": "Tokyo" }))
			.xpect_eq(Some("Tokyo".into()));
		read("choice", json!({ "other": "Lima" }))
			.xpect_eq(Some("Lima".into()));
		read(
			"choices",
			json!({ "ids": ["a"], "labels": ["London"], "other": "Lima" }),
		)
		.xpect_eq(labels(&["London", "Lima"]));
		read("choices", json!([{ "id": "a", "label": "I accept" }]))
			.xpect_eq(labels(&["I accept"]));
		read("text", Json::Null).xpect_none();
		// one of a type added since
		read("sketch", json!({ "strokes": 3 }))
			.unwrap()
			.as_map()
			.unwrap()
			.contains("strokes")
			.xpect_true();
	}
}
