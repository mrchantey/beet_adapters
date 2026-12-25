//! Forms: what a form asks and what was answered, in Beet's own schemas and
//! values.
//!
//! Each question is a [`NamedFieldSchema`]: its key the question's id, its
//! label the question, `required` only where the form always asks it and
//! insists. Its schema and answer are:
//!
//! | Question | Schema | Answer |
//! |---|---|---|
//! | text, phone, a url | `String` | as typed |
//! | email | `String` with `StringConstraint::Email` | as typed |
//! | a number, a scale, a rating | `F64` | a number |
//! | yes or no | `Bool` | a bool |
//! | a day, a time | `String`, its description saying which | ISO 8601 |
//! | one choice | an `Enum` of the labels, a `String` where another may be typed | the label |
//! | several, or a ranking | a `List` of that | the labels in order |
//! | files | [`FormFile::list_schema`] | read by [`FormResponse::files`] |
//! | any other | `Any`, its description the vendor's word for it | the vendor's own value |
//!
//! Text that does not parse as what its question asked for stays text.
use crate::prelude::*;
use beet::prelude::*;

vendor_ids! {
	pub struct FormId;
	/// Its parts joined with `:` for an input of a compound question.
	pub struct QuestionId;
	pub struct FormResponseId;
}

/// Reads alone.
pub trait FormProvider: ProductProvider {
	/// What was tried for an ability the product has not got.
	fn lacks(&self, ability: FormAbility) -> Option<&'static str>;

	fn form(&self, form: FormId) -> Reply<Option<FormDefinition>>;
	/// Finished responses, in no promised order.
	fn responses(
		&self,
		query: ResponseQuery,
		page: Option<PageCursor>,
	) -> Reply<Paged<FormResponse>>;
	fn response(
		&self,
		form: FormId,
		response: FormResponseId,
	) -> Reply<Option<FormResponse>>;

	// by ability

	fn forms(&self, page: Option<PageCursor>) -> Reply<Paged<FormSummary>> {
		let _ = page;
		Unsupported::reply(self, FormAbility::ListForms)
	}
}

#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Reflect,
)]
pub enum FormAbility {
	ListForms,
	/// The vendor applies `since`, else every response is read each time.
	SinceFilter,
	/// `since` also answers a response edited after it was submitted.
	SeesEdited,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct FormSummary {
	pub id: FormId,
	pub title: String,
}

/// `schema` is named by the form's title and holds a field for each question,
/// in the order asked, headings and pages left out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct FormDefinition {
	pub id: FormId,
	pub schema: StructSchema,
}

/// `answers` is by question id, only those that were answered.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct FormResponse {
	pub id: FormResponseId,
	pub form: FormId,
	pub submitted: Timestamp,
	pub answers: Map,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct FormFile {
	pub source: FormFileSource,
	pub name: Option<SmolStr>,
	pub media_type: Option<MediaType>,
}

/// `Stored` is a file of the account's drive, ie a Google Drive id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum FormFileSource {
	Url(Url),
	Stored(FileId),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ResponseQuery {
	pub form: FormId,
	pub since: Option<Timestamp>,
}

impl FormResponse {
	/// The files answering a question, empty where it holds none.
	///
	/// # Errors
	/// Errors where the question was answered with something else.
	pub fn files(&self, question: &QuestionId) -> Result<Vec<FormFile>> {
		if !self.answers.contains(question.as_str()) {
			return Ok(Vec::new());
		}
		self.answers
			.get(question.as_str())?
			.clone()
			.into_serde::<Vec<FormFile>>()
			.map_err(|err| {
				bevyhow!(
					"question `{question}` was not answered with files: {err}"
				)
			})
	}
}

impl FormFile {
	/// The schema of a question answered with files.
	pub fn list_schema() -> ValueSchema {
		ValueSchema::List(ListSchema {
			item: Box::new(ValueSchema::of::<Self>()),
			..default()
		})
	}

	/// The answer [`FormResponse::files`] reads back.
	pub fn answer(files: &[Self]) -> Result<Value> { Value::from_serde(files) }
}

contract_handle! {
	/// The forms of the product it was landed by.
	pub struct Forms(FormProvider, FormAbility);
	fn form(form: FormId) -> Option<FormDefinition>;
	fn responses(query: ResponseQuery, page: Option<PageCursor>) -> Paged<FormResponse>;
	fn response(form: FormId, response: FormResponseId) -> Option<FormResponse>;
	fn forms(page: Option<PageCursor>) -> Paged<FormSummary>, needs ListForms;
}

impl Contract for Forms {
	const PREFIX: &'static str = "forms";

	fn verbs() -> Vec<Verb> {
		vec![
			Verb::read::<FormsList>("forms/list"),
			Verb::read::<FormsGet>("forms/get"),
			Verb::read::<FormsResponses>("forms/responses"),
			Verb::read::<FormsResponse>("forms/response"),
		]
	}
	fn provider(&self) -> &dyn ProductProvider { &*self.provider }
	fn with_receipts(mut self, receipts: CallReceipts) -> Self {
		self.receipts = Some(receipts);
		self
	}
}

/// The account's forms, a page at a time.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn FormsList(
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let forms = Forms::of(&cx.caller)
		.await?
		.forms(page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &forms)
}

/// What a form asks, `null` where there is no such form.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn FormsGet(
	/// The form's id.
	#[param(path)]
	form: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let form = Forms::of(&cx.caller)
		.await?
		.form(FormId::parse(&form)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &form)
}

/// A form's finished responses, a page at a time.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn FormsResponses(
	/// The form's id.
	#[param(path)]
	form: SmolStr,
	/// Only those submitted at or after this, ie `2026-07-01`.
	#[param]
	since: Option<PrecisionDate>,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let query = ResponseQuery {
		form: FormId::parse(&form)?,
		since: since.map(|since| since.timestamp()).transpose()?,
	};
	let responses = Forms::of(&cx.caller)
		.await?
		.responses(query, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &responses)
}

/// One response, `null` where there is none.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn FormsResponse(
	/// The form's id.
	#[param(path)]
	form: SmolStr,
	/// The response's id.
	#[param(path)]
	response: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let response = Forms::of(&cx.caller)
		.await?
		.response(FormId::parse(&form)?, FormResponseId::parse(&response)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &response)
}

#[cfg(test)]
mod test {
	use super::*;

	/// Files read back as they were answered, and text is no file.
	#[beet::test]
	fn reads_files() {
		let file = FormFile {
			source: FormFileSource::Url(
				Url::parse("https://example.com/plan.pdf").unwrap(),
			),
			name: Some("plan.pdf".into()),
			media_type: Some(MediaType::Pdf),
		};
		let mut answers = Map::default();
		answers.insert("plan", FormFile::answer(&[file.clone()]).unwrap());
		answers.insert("name", "Ada");
		let response = FormResponse {
			id: FormResponseId::parse("1").unwrap(),
			form: FormId::parse("intake").unwrap(),
			submitted: Timestamp::from_secs(0),
			answers,
		};
		let files = |id: &str| response.files(&QuestionId::parse(id).unwrap());
		files("plan").unwrap().xpect_eq(vec![file]);
		files("photo").unwrap().xpect_empty();
		files("name")
			.unwrap_err()
			.to_string()
			.xpect_contains("`name` was not answered with files");
	}

	#[beet::test]
	fn a_compound_question_joins_its_parts() {
		QuestionId::parse("address:city").xpect_ok();
		QuestionId::parse("address/city").xpect_err();
	}
}
