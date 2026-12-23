//! What of the
//! [Google Forms API](https://forms.googleapis.com/$discovery/rest?version=v1)
//! is read, each type and field as it spells them.
use beet::prelude::*;

/// `Form`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GoogleForm {
	pub form_id: SmolStr,
	#[serde(default)]
	pub info: Info,
	#[serde(default)]
	pub settings: FormSettings,
	#[serde(default)]
	pub items: Vec<Item>,
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Info {
	/// What a responder sees, absent where nobody named it.
	#[serde(default)]
	pub title: String,
	/// Its name in Drive.
	#[serde(default)]
	pub document_title: String,
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct FormSettings {
	pub email_collection_type: Option<SmolStr>,
}

/// `Item`, the kinds that ask nothing left out.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Item {
	#[serde(default)]
	pub title: SmolStr,
	#[serde(default)]
	pub description: SmolStr,
	pub page_break_item: Option<serde::de::IgnoredAny>,
	pub question_item: Option<QuestionItem>,
	pub question_group_item: Option<QuestionGroupItem>,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct QuestionItem {
	pub question: Question,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct QuestionGroupItem {
	pub questions: Vec<Question>,
	pub grid: Option<Grid>,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct Grid {
	pub columns: ChoiceQuestion,
}

/// `Question`, one of its kinds there and none where it is of one since added.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Question {
	pub question_id: SmolStr,
	#[serde(default)]
	pub required: bool,
	pub choice_question: Option<ChoiceQuestion>,
	pub text_question: Option<TextQuestion>,
	pub scale_question: Option<ScaleQuestion>,
	pub date_question: Option<DateQuestion>,
	pub time_question: Option<TimeQuestion>,
	pub file_upload_question: Option<serde::de::IgnoredAny>,
	pub row_question: Option<RowQuestion>,
	pub rating_question: Option<RatingQuestion>,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct ChoiceQuestion {
	/// `RADIO`, `DROP_DOWN` or `CHECKBOX`, which the reference of
	/// [`Grid`](https://developers.google.com/workspace/forms/api/reference/rest/v1/forms#Grid)
	/// spells `CHECK_BOX`.
	#[serde(rename = "type")]
	pub kind: SmolStr,
	#[serde(default)]
	pub options: Vec<ChoiceOption>,
}

/// `Option`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ChoiceOption {
	#[serde(default)]
	pub value: SmolStr,
	#[serde(default)]
	pub is_other: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct TextQuestion {
	#[serde(default)]
	pub paragraph: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ScaleQuestion {
	#[serde(default)]
	pub low: i32,
	pub high: i32,
	#[serde(default)]
	pub low_label: SmolStr,
	#[serde(default)]
	pub high_label: SmolStr,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DateQuestion {
	#[serde(default)]
	pub include_time: bool,
	#[serde(default)]
	pub include_year: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct TimeQuestion {
	#[serde(default)]
	pub duration: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct RowQuestion {
	#[serde(default)]
	pub title: SmolStr,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RatingQuestion {
	pub rating_scale_level: i32,
}

/// `ListFormResponsesResponse`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ResponsePage {
	#[serde(default)]
	pub responses: Vec<Submission>,
	pub next_page_token: Option<SmolStr>,
}

/// `FormResponse`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Submission {
	pub response_id: SmolStr,
	pub create_time: SmolStr,
	pub last_submitted_time: SmolStr,
	pub respondent_email: Option<SmolStr>,
	/// By the question's id, absent where nothing was answered.
	#[serde(default)]
	pub answers: HashMap<SmolStr, GoogleAnswer>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GoogleAnswer {
	pub text_answers: Option<TextAnswers>,
	pub file_upload_answers: Option<FileUploadAnswers>,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct TextAnswers {
	#[serde(default)]
	pub answers: Vec<TextAnswer>,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct TextAnswer {
	#[serde(default)]
	pub value: SmolStr,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct FileUploadAnswers {
	#[serde(default)]
	pub answers: Vec<FileUploadAnswer>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct FileUploadAnswer {
	pub file_id: SmolStr,
	pub file_name: Option<SmolStr>,
	pub mime_type: Option<SmolStr>,
}

/// `FileList` of the
/// [Drive API](https://developers.google.com/workspace/drive/api/reference/rest/v3/files/list),
/// which alone lists forms.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct FormFiles {
	#[serde(default)]
	pub files: Vec<FormFileName>,
	pub next_page_token: Option<SmolStr>,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct FormFileName {
	pub id: SmolStr,
	pub name: String,
}
