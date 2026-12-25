//! What the verbs answer, and the wire types they are read from, each the
//! fields read of a message of the
//! [reference](https://docs.cloud.google.com/translate/docs/reference/rest).
use beet::prelude::*;

/// Texts in another language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoogleTranslation {
	/// One for each text given, in their order.
	pub texts: Vec<GoogleTranslatedText>,
	/// What Google's terms have shown beside a translation
	/// ([Attribution](https://docs.cloud.google.com/translate/attribution)).
	pub attribution: SmolStr,
}

impl GoogleTranslation {
	pub(super) const ATTRIBUTION: &'static str = "Powered by Google Translate";
}

/// One text of a [`GoogleTranslation`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoogleTranslatedText {
	/// `None` where Google failed at this one alone.
	pub text: Option<String>,
	/// The language it was in, as it was given or as Google took it to be.
	pub from: Option<SmolStr>,
}

/// The language a text is most likely in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GoogleDetectedLanguage {
	/// Ie `fr`.
	pub language: SmolStr,
	/// How sure Google is, more being surer.
	pub confidence: Option<f64>,
}

/// A language Google knows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoogleTranslateLanguage {
	/// Ie `fr` or `zh-TW`.
	pub code: SmolStr,
	/// Where a language to name it in was given.
	pub name: Option<String>,
	/// Whether it can be translated from.
	pub is_source: bool,
	/// Whether it can be translated to.
	pub is_target: bool,
}

/// `TranslateTextResponse`.
#[derive(Deserialize)]
pub(super) struct WireTranslations {
	pub translations: Vec<WireTranslation>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WireTranslation {
	pub translated_text: Option<String>,
	/// Empty where the source was named.
	#[serde(default)]
	pub detected_language_code: SmolStr,
}

/// `DetectLanguageResponse`, always of one.
#[derive(Deserialize)]
pub(super) struct WireDetected {
	pub languages: [WireDetectedLanguage; 1],
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WireDetectedLanguage {
	pub language_code: SmolStr,
	pub confidence: Option<f64>,
}

/// `SupportedLanguages`, a `false` assumed to be left out.
#[derive(Deserialize)]
pub(super) struct WireLanguages {
	pub languages: Vec<WireLanguage>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WireLanguage {
	language_code: SmolStr,
	display_name: Option<String>,
	#[serde(default)]
	support_source: bool,
	#[serde(default)]
	support_target: bool,
}

impl From<WireLanguage> for GoogleTranslateLanguage {
	fn from(language: WireLanguage) -> Self {
		Self {
			code: language.language_code,
			name: language.display_name,
			is_source: language.support_source,
			is_target: language.support_target,
		}
	}
}

/// `TranslateDocumentResponse`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WireDocumentTranslation {
	pub document_translation: WireDocument,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WireDocument {
	/// In base64, "expected to be size 1 for now".
	pub byte_stream_outputs: [String; 1],
}
