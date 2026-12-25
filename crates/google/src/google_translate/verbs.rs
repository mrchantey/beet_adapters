//! What Google Translate does, no contract being about languages.
use super::client::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Texts in another language, for which Google charges by the character.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleTranslateText(
	cx: ActionContext<GoogleTranslateTextInput>,
) -> Result<MediaBytes> {
	let GoogleTranslateTextInput {
		texts,
		to,
		from,
		html,
	} = cx.input;
	let translation = ProductMount::own_of::<GoogleTranslateClient>(&cx.caller)
		.await?
		.translate(texts, to, from, TextFormat::new(html))
		.await?;
	MediaBytes::serialize(MediaType::Json, &translation)
}

/// What [`GoogleTranslateText`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct GoogleTranslateTextInput {
	/// 30,000 characters among them at most.
	pub texts: Vec<String>,
	/// The language to have them in, ie `fr`, as `google_translate/languages`
	/// has it.
	pub to: SmolStr,
	/// The one they are in. Google tells it for each where left out, which it
	/// may fail to of one very short.
	#[serde(default)]
	pub from: Option<SmolStr>,
	/// Whether they are html, whose tags are kept.
	#[serde(default)]
	pub html: bool,
}

impl GoogleTranslateText {
	/// What a call would translate, for whoever is asked to consent to its
	/// charge.
	pub(crate) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let GoogleTranslateTextInput { texts, to, .. } =
			cx.input.body.into_json().await?;
		// a blank one is not sent
		let sent = texts
			.iter()
			.map(String::as_str)
			.filter(|text| !GoogleTranslateClient::is_blank(text));
		let first = sent.clone().next().unwrap_or_default();
		let characters = GoogleTranslateClient::check(sent)?;
		format!(
			"{} into `{to}`, {characters} characters in all, {}",
			quote(first),
			charged(&cx.caller).await?
		)
		.xok()
	}
}

/// The language a text is in, for which Google charges as for translating it.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleTranslateDetect(
	cx: ActionContext<GoogleTranslateDetectInput>,
) -> Result<MediaBytes> {
	let GoogleTranslateDetectInput { text, html } = cx.input;
	let language = ProductMount::own_of::<GoogleTranslateClient>(&cx.caller)
		.await?
		.detect(text, TextFormat::new(html))
		.await?;
	MediaBytes::serialize(MediaType::Json, &language)
}

/// What [`GoogleTranslateDetect`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct GoogleTranslateDetectInput {
	/// 30,000 characters at most.
	pub text: String,
	/// Whether it is html.
	#[serde(default)]
	pub html: bool,
}

impl GoogleTranslateDetect {
	/// What a call would read, for whoever is asked to consent to its charge.
	pub(crate) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let GoogleTranslateDetectInput { text, .. } =
			cx.input.body.into_json().await?;
		let characters =
			GoogleTranslateClient::check([text.as_str()].into_iter())?;
		format!(
			"{}, {characters} characters in all, {}",
			quote(&text),
			charged(&cx.caller).await?
		)
		.xok()
	}
}

/// The languages Google translates from and to.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleTranslateLanguages(
	/// The language to name each in, ie `en`. They come without names where
	/// left out.
	#[param]
	named_in: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let languages = ProductMount::own_of::<GoogleTranslateClient>(&cx.caller)
		.await?
		.languages(named_in)
		.await?;
	MediaBytes::serialize(MediaType::Json, &languages)
}

/// A pdf, docx, pptx or xlsx in another language, its layout kept, for which
/// Google charges by the page, or an xlsx by the character. Answers the
/// document itself.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleTranslateDocument(
	cx: ActionContext<GoogleTranslateDocumentInput>,
) -> Result<MediaBytes> {
	let document = cx.input.document.read(&cx.caller).await?;
	let GoogleTranslateDocumentInput {
		to,
		from,
		text_pages_only,
		..
	} = cx.input;
	ProductMount::own_of::<GoogleTranslateClient>(&cx.caller)
		.await?
		.translate_document(document, to, from, text_pages_only)
		.await
}

/// What [`GoogleTranslateDocument`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct GoogleTranslateDocumentInput {
	/// 20 MB at most, and of a pdf 20 pages unless `text_pages_only`.
	pub document: FileArgument,
	/// The language to have it in, ie `fr`.
	pub to: SmolStr,
	/// The one it is in, which Google tells where left out.
	#[serde(default)]
	pub from: Option<SmolStr>,
	/// Translate only the native pages of a pdf, which may then have 300.
	#[serde(default)]
	pub text_pages_only: bool,
}

impl GoogleTranslateDocument {
	/// What a call would translate, for whoever is asked to consent to its
	/// charge.
	pub(crate) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let GoogleTranslateDocumentInput { document, to, .. } =
			cx.input.body.into_json().await?;
		let bytes = document.read(&cx.caller).await?;
		GoogleTranslateClient::check_document(&bytes)?;
		let name = document
			.name()
			.unwrap_or_else(|| "a document of no name".into());
		// an xlsx is charged among the texts
		let unit = match bytes.media_type() {
			MediaType::Xlsx => "character",
			_ => "page",
		};
		format!(
			"`{name}`, {} KB, into `{to}`, each {unit} {}",
			bytes.bytes().len().div_ceil(1000),
			charged(&cx.caller).await?
		)
		.xok()
	}
}

/// Whom Google charges.
async fn charged(caller: &AsyncEntity) -> Result<String> {
	let client = ProductMount::own_of::<GoogleTranslateClient>(caller).await?;
	format!("charged to the project `{}`", client.project).xok()
}

/// The beginning of `text`, enough to tell it by.
fn quote(text: &str) -> String {
	const MOST: usize = 60;
	let mut start = text.chars().take(MOST).collect::<String>();
	if text.chars().nth(MOST).is_some() {
		start.push('…');
	}
	// a debug string is one line
	format!("{start:?}")
}
