//! [`GoogleTranslateClient`], what is asked of Google.
use super::types::*;
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use beet::prelude::*;
use serde_json::json;

/// The Cloud project translations are asked for in and billed to.
#[derive(Clone, Component)]
pub struct GoogleTranslateClient {
	/// Based at the project.
	pub(super) api: ApiClient,
	/// Whose charge it is.
	pub(super) project: SmolStr,
}

/// What a text is written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TextFormat {
	Plain,
	/// Its tags kept, and only what is between them translated.
	Html,
}

impl TextFormat {
	pub fn new(is_html: bool) -> Self {
		if is_html { Self::Html } else { Self::Plain }
	}

	/// Always sent, Google taking a text for html where no type is.
	fn as_wire(self) -> &'static str {
		match self {
			Self::Plain => "text/plain",
			Self::Html => "text/html",
		}
	}
}

/// By [Quotas and limits](https://docs.cloud.google.com/translate/quotas).
impl GoogleTranslateClient {
	/// What a refusal of [`translate`](Self::translate) names.
	pub(super) const TRANSLATE: &'static str = "translate text";
	/// The most characters of one request, a character being a code point.
	const MOST_CHARACTERS: usize = 30_000;
	/// The most texts of one, by the
	/// [reference](https://docs.cloud.google.com/translate/docs/reference/rest/v3/projects/translateText).
	const MOST_TEXTS: usize = 1024;
	/// The most bytes of a document, read as the lesser of two megabytes.
	const MOST_BYTES: usize = 20_000_000;
	/// Where to see what became of a text whose answer was lost.
	const CHARGED: &'static str = "Google may have charged for its characters, \
	                               and keeps no translation to look for";

	/// The base of `project`, `global` being everywhere.
	///
	/// # Errors
	/// Errors where it is no project's id or number.
	pub(super) fn base(project: &str) -> Result<String> {
		let is_project = !project.is_empty()
			&& project.chars().all(|char| {
				char.is_ascii_alphanumeric() || matches!(char, '-' | '.' | ':')
			});
		if !is_project {
			bevybail!(
				"`{project}` is no `project`: give the id of your Google Cloud \
				 project, ie `pottery-1234`"
			);
		}
		format!("https://translate.googleapis.com/v3/projects/{project}/").xok()
	}

	/// The address of a method, ie `translateText`.
	fn method(name: &str) -> Url {
		Url::coerce("locations").push(format!("global:{name}"))
	}

	/// A blank text is not sent, so not charged for.
	pub(super) fn is_blank(text: &str) -> bool { text.trim().is_empty() }

	/// How many characters `texts` have.
	///
	/// # Errors
	/// Errors where they are more than one request holds, before Google is
	/// asked.
	pub(super) fn check<'a>(
		texts: impl Iterator<Item = &'a str>,
	) -> Result<usize> {
		let (count, characters) =
			texts.fold((0, 0), |(count, characters), text| {
				(count + 1, characters + text.chars().count())
			});
		if characters > Self::MOST_CHARACTERS || count > Self::MOST_TEXTS {
			bevybail!(
				"Google takes {} characters in {} texts at a time, and this is \
				 {characters} in {count}: ask for it in parts",
				Self::MOST_CHARACTERS,
				Self::MOST_TEXTS
			);
		}
		characters.xok()
	}

	/// `texts` in the language `to`, from `from` or whichever each is in
	/// ([translateText](https://docs.cloud.google.com/translate/docs/reference/rest/v3/projects/translateText)).
	///
	/// A blank one is answered as it is, and Google, who charges for it, not
	/// asked.
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::OutcomeUnknown`] where no reply came,
	/// since asking again may be charged for again.
	pub(super) async fn translate(
		&self,
		texts: Vec<String>,
		to: SmolStr,
		from: Option<SmolStr>,
		format: TextFormat,
	) -> Result<GoogleTranslation> {
		// 1. what there is to translate
		let contents = texts
			.iter()
			.map(String::as_str)
			.filter(|text| !Self::is_blank(text))
			.collect::<Vec<_>>();
		Self::check(contents.iter().copied())?;
		// 2. ask for it
		let mut translated = Vec::new();
		if !contents.is_empty() {
			let mut body = json!({
				"contents": contents,
				"targetLanguageCode": to,
				"mimeType": format.as_wire(),
			});
			if let Some(from) = &from {
				body["sourceLanguageCode"] = from.as_str().into();
			}
			let request = Request::post(Self::method("translateText"))
				.with_json_body(&body)?;
			translated = self
				.api
				.send(Self::TRANSLATE, request, Resend::Once {
					look: Self::CHARGED,
				})
				.await?
				.json::<WireTranslations>()?
				.translations;
			if translated.len() != contents.len() {
				return Err(self.error(
					Self::TRANSLATE,
					ApiFailureKind::OutcomeUnknown,
					"it answered another count of texts than it was given",
				));
			}
		}
		// 3. each beside the text it is of
		let mut translated = translated.into_iter();
		let texts = texts
			.into_iter()
			.filter_map(|text| {
				if Self::is_blank(&text) {
					return Some(GoogleTranslatedText {
						text: Some(text),
						from: from.clone(),
					});
				}
				let WireTranslation {
					translated_text,
					detected_language_code: detected,
				} = translated.next()?;
				Some(GoogleTranslatedText {
					text: translated_text,
					from: from
						.clone()
						.or((!detected.is_empty()).then_some(detected)),
				})
			})
			.collect();
		GoogleTranslation {
			texts,
			attribution: GoogleTranslation::ATTRIBUTION.into(),
		}
		.xok()
	}

	/// The language `text` is in
	/// ([detectLanguage](https://docs.cloud.google.com/translate/docs/reference/rest/v3/projects/detectLanguage)).
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::OutcomeUnknown`] where no reply came,
	/// as [`translate`](Self::translate) does.
	pub(super) async fn detect(
		&self,
		text: String,
		format: TextFormat,
	) -> Result<GoogleDetectedLanguage> {
		if Self::is_blank(&text) {
			bevybail!("a blank text is in no language");
		}
		Self::check([text.as_str()].into_iter())?;
		let request = Request::post(Self::method("detectLanguage"))
			.with_json_body(&json!({
				"content": text,
				"mimeType": format.as_wire(),
			}))?;
		let [found] = self
			.api
			.send("detect language", request, Resend::Once {
				look: Self::CHARGED,
			})
			.await?
			.json::<WireDetected>()?
			.languages;
		GoogleDetectedLanguage {
			language: found.language_code,
			confidence: found.confidence,
		}
		.xok()
	}

	/// Every language there is, each named in the language `named_in`
	/// ([getSupportedLanguages](https://docs.cloud.google.com/translate/docs/reference/rest/v3/projects/getSupportedLanguages)).
	pub(super) async fn languages(
		&self,
		named_in: Option<SmolStr>,
	) -> Result<Vec<GoogleTranslateLanguage>> {
		let mut request = Request::get("locations/global/supportedLanguages");
		if let Some(named_in) = &named_in {
			request = request.with_param("displayLanguageCode", named_in);
		}
		self.api
			.send("list languages", request, Resend::Safe)
			.await?
			.json::<WireLanguages>()?
			.languages
			.into_iter()
			.map(GoogleTranslateLanguage::from)
			.collect::<Vec<_>>()
			.xok()
	}

	/// # Errors
	/// Errors where `document` is of a kind Google does not take or too large,
	/// before Google is asked.
	pub(super) fn check_document(document: &MediaBytes) -> Result {
		let kind = document.media_type();
		// those both the reference and the guide have
		if !matches!(
			kind,
			MediaType::Pdf
				| MediaType::Docx
				| MediaType::Pptx
				| MediaType::Xlsx
		) {
			bevybail!(
				"Google translates a pdf, docx, pptx or xlsx, and this is \
				 `{kind}`"
			);
		}
		let bytes = document.bytes().len();
		if bytes > Self::MOST_BYTES {
			bevybail!(
				"Google translates a document of 20 MB at most, and this is \
				 {bytes} bytes"
			);
		}
		OK
	}

	/// `document` in the language `to`, of the same kind and layout
	/// ([translateDocument](https://docs.cloud.google.com/translate/docs/reference/rest/v3/projects.locations/translateDocument)).
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::OutcomeUnknown`] where no reply came,
	/// since asking again may be charged for again.
	pub(super) async fn translate_document(
		&self,
		document: MediaBytes,
		to: SmolStr,
		from: Option<SmolStr>,
		text_pages_only: bool,
	) -> Result<MediaBytes> {
		const ACTION: &str = "translate document";
		Self::check_document(&document)?;
		let kind = document.media_type().clone();
		// 1. ask for it
		let mut body = json!({
			"targetLanguageCode": to,
			"documentInputConfig": {
				"mimeType": kind.as_str(),
				"content": BASE64_STANDARD.encode(document.bytes()),
			},
		});
		if let Some(from) = from {
			body["sourceLanguageCode"] = from.as_str().into();
		}
		if text_pages_only {
			body["isTranslateNativePdfOnly"] = true.into();
		}
		let request = Request::post(Self::method("translateDocument"))
			.with_json_body(&body)?;
		let [translated] = self
			.api
			.send(ACTION, request, Resend::Once {
				look: "Google may have charged for its pages, and keeps no \
				       translation to look for",
			})
			.await?
			.json::<WireDocumentTranslation>()?
			.document_translation
			.byte_stream_outputs;
		// 2. read it
		let bytes = BASE64_STANDARD.decode(translated).map_err(|_| {
			self.error(
				ACTION,
				ApiFailureKind::OutcomeUnknown,
				"it was translated, and the answer is no base64",
			)
		})?;
		MediaBytes::new(kind, bytes).xok()
	}

	fn error(
		&self,
		action: &'static str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: self.api.product().into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}
}
