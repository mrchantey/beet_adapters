//! [`GoogleTranslateMock`], answering as the
//! [reference](https://docs.cloud.google.com/translate/docs/reference/rest)
//! has each method. What is over a limit is refused by the message
//! [Quotas and limits](https://docs.cloud.google.com/translate/quotas) names,
//! the form of its body being `assumed`, as is that a `false` or an empty
//! string is left out of a reply.
use super::client::*;
use super::verbs::*;
use crate::prelude::*;
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;

/// A pottery's project. A text is translated by being told the language it is
/// put in, so what comes back says what was asked.
#[derive(Clone, Default)]
struct GoogleTranslateMock {
	/// Everything charged for, by what each held.
	charged: Arc<Mutex<Vec<Vec<u8>>>>,
}

/// A status, its name and its message.
#[derive(Clone, Copy)]
struct TranslateRefusal(u16, &'static str, &'static str);

impl TranslateRefusal {
	const INVALID: Self = Self(
		400,
		"INVALID_ARGUMENT",
		"Request contains an invalid argument.",
	);
	const NOT_FOUND: Self =
		Self(404, "NOT_FOUND", "Requested entity was not found.");

	fn respond(&self, details: Json) -> Response {
		let Self(code, status, message) = self;
		Response::with_json(&json!({"error": {
			"code": code, "message": message, "status": status,
			"details": details,
		}}))
		.unwrap()
		.with_status(StatusCode::new(*code))
	}
}

impl GoogleTranslateMock {
	const PROJECT: &'static str = "pottery-1234";
	const TAG: &'static str = r#"verbs=[
		"google_translate/translate", "google_translate/detect",
		"google_translate/languages", "google_translate/translate-document"
	]"#;
	/// One Google fails at.
	const FAILS: &'static str = "untranslatable";
	/// Too short for its language to be told.
	const SHORT: &'static str = "ok";

	/// What Google takes `text` to be in.
	fn detect(text: &str) -> &'static str {
		if text.contains("ist") { "de" } else { "en" }
	}

	/// `body`, having no field but `names`.
	fn body(body: &[u8], names: &[&str]) -> Result<Json, TranslateRefusal> {
		serde_json::from_slice::<Json>(body)
			.ok()
			.filter(|body| {
				body.as_object().is_some_and(|body| {
					body.keys().all(|name| names.contains(&name.as_str()))
				})
			})
			.ok_or(TranslateRefusal::INVALID)
	}

	/// The code at `name`, one Google knows.
	fn code(
		body: &Json,
		name: &str,
	) -> Result<Option<String>, TranslateRefusal> {
		match &body[name] {
			Json::Null => Ok(None),
			Json::String(code)
				if ["en", "de", "fr", "zh-TW"].contains(&code.as_str()) =>
			{
				Ok(Some(code.clone()))
			}
			_ => Err(TranslateRefusal::INVALID),
		}
	}

	/// The kinds of document the
	/// [reference](https://docs.cloud.google.com/translate/docs/reference/rest/v3/projects.locations/translateDocument)
	/// lists, one of which "must be provided" beside its bytes.
	const DOCUMENTS: [&str; 4] = [
		"application/pdf",
		"application/vnd.openxmlformats-officedocument.wordprocessingml.document",
		"application/vnd.openxmlformats-officedocument.presentationml.presentation",
		"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
	];

	fn charge(&self, content: &[u8]) {
		self.charged.lock().unwrap().push(content.to_vec());
	}

	/// What stands in for `text` in the language `to`.
	fn translated(text: &str, to: &str, mime: &str) -> String {
		// html is what was sent without a type, or as one
		let mark = if mime == "text/plain" { "" } else { "html " };
		format!("[{mark}{to}] {text}")
	}

	fn translate(&self, body: &[u8]) -> Result<Json, TranslateRefusal> {
		let body = Self::body(body, &[
			"contents",
			"mimeType",
			"sourceLanguageCode",
			"targetLanguageCode",
		])?;
		let to = Self::code(&body, "targetLanguageCode")?
			.ok_or(TranslateRefusal::INVALID)?;
		let from = Self::code(&body, "sourceLanguageCode")?;
		let mime = body["mimeType"].as_str().unwrap_or("text/html");
		let contents = body["contents"]
			.as_array()
			// 1,024 texts by the reference, 30,000 code points by the quotas
			.filter(|contents| {
				let characters = contents
					.iter()
					.filter_map(Json::as_str)
					.map(|text| text.chars().count())
					.sum::<usize>();
				!contents.is_empty()
					&& contents.len() <= 1024
					&& characters <= 30_000
			})
			.ok_or(TranslateRefusal::INVALID)?;
		let mut translations = Vec::new();
		for text in contents {
			let text = text.as_str().ok_or(TranslateRefusal::INVALID)?;
			if text == Self::SHORT && from.is_none() {
				return Err(TranslateRefusal(
					500,
					"INTERNAL",
					"Internal error",
				));
			}
			// "may be missing if an error occurs", and an empty code left out
			let mut translation = json!({});
			if text != Self::FAILS {
				translation["translatedText"] =
					Self::translated(text, &to, mime).into();
			}
			if from.is_none() {
				translation["detectedLanguageCode"] = Self::detect(text).into();
			}
			self.charge(text.as_bytes());
			translations.push(translation);
		}
		Ok(json!({ "translations": translations }))
	}

	fn translate_document(
		&self,
		body: &[u8],
	) -> Result<Json, TranslateRefusal> {
		let body = Self::body(body, &[
			"documentInputConfig",
			"isTranslateNativePdfOnly",
			"sourceLanguageCode",
			"targetLanguageCode",
		])?;
		let to = Self::code(&body, "targetLanguageCode")?
			.ok_or(TranslateRefusal::INVALID)?;
		let input = &body["documentInputConfig"];
		input["mimeType"]
			.as_str()
			.filter(|mime| Self::DOCUMENTS.contains(mime))
			.ok_or(TranslateRefusal::INVALID)?;
		let content = input["content"]
			.as_str()
			.and_then(|content| BASE64_STANDARD.decode(content).ok())
			.ok_or(TranslateRefusal::INVALID)?;
		let translated = [format!("[{to}] ").as_bytes(), &content].concat();
		self.charge(&content);
		let mut translation = json!({
			"byteStreamOutputs": [BASE64_STANDARD.encode(translated)],
			"mimeType": input["mimeType"],
		});
		// empty, so left out, where the source was named, and `model` only
		// where one was asked for
		if Self::code(&body, "sourceLanguageCode")?.is_none() {
			translation["detectedLanguageCode"] = "en".into();
		}
		Ok(json!({ "documentTranslation": translation }))
	}

	fn reply(
		&self,
		parts: &RequestParts,
		body: &[u8],
	) -> Result<Json, TranslateRefusal> {
		let path = parts
			.url()
			.path()
			.iter()
			.map(SmolStr::as_str)
			.collect::<Vec<_>>();
		if path == ["oauth2", "v2", "userinfo"] {
			return Ok(json!({"id": "1100", "email": "ann@example.com"}));
		}
		// "you must set the quota project" by
		// <https://docs.cloud.google.com/docs/authentication/rest>
		let ["v3", "projects", Self::PROJECT, "locations", rest @ ..] =
			path.as_slice()
		else {
			return Err(TranslateRefusal::NOT_FOUND);
		};
		if parts.headers.first_raw("x-goog-user-project") != Some(Self::PROJECT)
		{
			return Err(TranslateRefusal(
				403,
				"PERMISSION_DENIED",
				"The API requires a quota project, which is not set.",
			));
		}
		match (*parts.method(), rest) {
			(HttpMethod::Post, ["global:translateText"]) => {
				self.translate(body)
			}
			(HttpMethod::Post, ["global:translateDocument"]) => {
				self.translate_document(body)
			}
			(HttpMethod::Post, ["global:detectLanguage"]) => {
				let body = Self::body(body, &["content", "mimeType"])?;
				let text = body["content"]
					.as_str()
					.ok_or(TranslateRefusal::INVALID)?;
				self.charge(text.as_bytes());
				Ok(json!({"languages": [
					{"languageCode": Self::detect(text), "confidence": 0.87},
				]}))
			}
			(HttpMethod::Get, ["global", "supportedLanguages"]) => {
				let named = parts.get_param("displayLanguageCode").is_some();
				// a `false` is left out
				let languages = [("fr", "French", true), ("xx", "Old", false)]
					.map(|(code, name, is_target)| {
						let mut language = json!({
							"languageCode": code, "supportSource": true,
						});
						if named {
							language["displayName"] = name.into();
						}
						if is_target {
							language["supportTarget"] = true.into();
						}
						language
					});
				Ok(json!({ "languages": languages }))
			}
			_ => Err(TranslateRefusal::NOT_FOUND),
		}
	}
}

impl VendorMock for GoogleTranslateMock {
	fn install(&self, app: &mut App) { app.add_plugins(GooglePlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let mock = self.clone();
		Box::pin(async move {
			let is_known = request
				.headers
				.first_raw("authorization")
				.is_some_and(|sent| sent.contains(MockTransport::CREDENTIAL));
			if !is_known {
				return mock
					.refuse(&request, MockRefusal::LapsedToken)
					.unwrap()
					.xok();
			}
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			match mock.reply(&parts, &body) {
				Ok(reply) => Response::with_json(&reply),
				Err(refusal) => refusal.respond(json!([])).xok(),
			}
		})
	}

	/// The two of a quota by <https://docs.cloud.google.com/translate/quotas>,
	/// which says each is a `403` and what its message states. The others as
	/// <https://github.com/googleapis/googleapis/blob/master/google/api/error_reason.proto>
	/// has them.
	fn refuse(
		&self,
		_request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		const DENIED: &str = "PERMISSION_DENIED";
		let reason = |reason: &str| {
			json!([{
				"@type": "type.googleapis.com/google.rpc.ErrorInfo",
				"reason": reason, "domain": "googleapis.com",
			}])
		};
		match refusal {
			MockRefusal::LapsedToken => TranslateRefusal(
				401,
				"UNAUTHENTICATED",
				"Request had invalid authentication credentials.",
			)
			.respond(reason("ACCESS_TOKEN_EXPIRED")),
			MockRefusal::RefusedScope => TranslateRefusal(
				403,
				DENIED,
				"Request had insufficient authentication scopes.",
			)
			.respond(reason("ACCESS_TOKEN_SCOPE_INSUFFICIENT")),
			MockRefusal::Forbidden => TranslateRefusal(
				403,
				DENIED,
				"The caller does not have permission",
			)
			.respond(json!([])),
			MockRefusal::Throttled { .. } => {
				TranslateRefusal(403, DENIED, "User Rate Limit Exceeded")
					.respond(json!([]))
			}
			MockRefusal::QuotaSpent => {
				TranslateRefusal(403, DENIED, "Daily Limit Exceeded")
					.respond(json!([]))
			}
			MockRefusal::NotFound => {
				TranslateRefusal::NOT_FOUND.respond(json!([]))
			}
			MockRefusal::Unavailable => TranslateRefusal(
				503,
				"UNAVAILABLE",
				"The service is currently unavailable.",
			)
			.respond(json!([])),
			MockRefusal::CursorExpired => return None,
		}
		.xsome()
	}

	/// Nothing happens at a translator.
	fn happen(&self, _event: MockEvent) {}
}

/// Run `test` with the pottery's project, every verb mounted.
async fn with_scene<Fut>(
	mock: &GoogleTranslateMock,
	test: impl 'static + FnOnce(MockScene) -> Fut,
) where
	Fut: 'static + Future<Output = Result>,
{
	let scene = format!(
		r#"
<GoogleAccount bx:ref="office" name="office"
	client_id="1234.apps.googleusercontent.com" secret="OFFICE_GOOGLE"/>
<Router>
	<GoogleTranslate account=$entity:office project="{}" {}/>
</Router>
"#,
		GoogleTranslateMock::PROJECT,
		GoogleTranslateMock::TAG
	);
	MockTransport::new(mock.clone())
		.run(&scene, test)
		.await
		.unwrap();
}

/// Ask the scene's router, as its owner does.
async fn ask(scene: &MockScene, request: Request) -> Result<MediaBytes> {
	let router = scene
		.world()
		.with_state::<Query<Entity, With<Router>>, _>(|routers| {
			routers.iter().next()
		})
		.await
		.ok_or_else(|| bevyhow!("the scene has no router"))?;
	scene
		.world()
		.entity(router)
		.exchange(request)
		.await
		.into_result()
		.await?
		.into_media_bytes()
		.await
}

async fn post(scene: &MockScene, path: &str, body: Json) -> Result<MediaBytes> {
	ask(scene, Request::post(path).with_json_body(&body)?).await
}

fn json_of(answer: MediaBytes) -> Json {
	serde_json::from_slice(answer.bytes()).unwrap()
}

/// The failure `answer` is.
fn failed<T>(answer: Result<T>) -> ApiFailure {
	let Err(err) = answer else {
		panic!("it was answered");
	};
	err.downcast_ref::<ApiError>()
		.unwrap_or_else(|| panic!("no failure of Google's: {err}"))
		.failure
		.clone()
}

fn texts(texts: &[&str]) -> Vec<String> {
	texts.iter().map(ToString::to_string).collect()
}

#[beet::test(timeout_ms = 60_000)]
async fn reads_conform() {
	with_scene(&default(), |scene| async move {
		let google = scene.own::<GoogleTranslateClient>().await?;
		let checks = ContractChecks::new(&scene.mock);
		checks
			.read("google_translate/languages", || {
				let google = google.clone();
				Box::pin(async move { google.languages(None).await })
			})
			.await?;
		OK
	})
	.await;
}

/// Google charges for each asking, so a text whose answer is lost or does not
/// read is not sent again.
#[beet::test(timeout_ms = 60_000)]
async fn charges_a_text_once() {
	let mock = GoogleTranslateMock::default();
	let charged = mock.charged.clone();
	with_scene(&mock, |scene| async move {
		let google = scene.own::<GoogleTranslateClient>().await?;
		let checks = ContractChecks::new(&scene.mock);
		let times = |act: usize| -> Reply<usize> {
			let act = format!("act {act}").into_bytes();
			let times = charged
				.lock()
				.unwrap()
				.iter()
				.filter(|one| **one == act)
				.count();
			Box::pin(async move { times.xok() })
		};
		checks
			.spoiled(
				"google_translate/translate",
				false,
				|act, _| {
					let google = google.clone();
					Box::pin(async move {
						google
							.translate(
								vec![format!("act {act}")],
								"fr".into(),
								None,
								TextFormat::Plain,
							)
							.await
					})
				},
				times,
			)
			.await?;
		checks
			.spoiled(
				"google_translate/detect",
				false,
				|act, _| {
					let google = google.clone();
					Box::pin(async move {
						google
							.detect(format!("act {act}"), TextFormat::Plain)
							.await
					})
				},
				times,
			)
			.await
	})
	.await;
}

/// Each answer stands beside the text it is of, whichever were blank or
/// failed.
#[beet::test]
async fn translates_texts() {
	with_scene(&default(), |scene| async move {
		let path = "google_translate/translate";
		let answer = post(
			&scene,
			path,
			json!({
				"texts": [
					"The kiln is hot.", " \n", GoogleTranslateMock::FAILS,
					"Das ist Ton."
				],
				"to": "fr",
			}),
		)
		.await?;
		json_of(answer).xpect_eq(json!({
			"texts": [
				{"text": "[fr] The kiln is hot.", "from": "en"},
				{"text": " \n", "from": null},
				{"text": null, "from": "en"},
				{"text": "[fr] Das ist Ton.", "from": "de"},
			],
			"attribution": "Powered by Google Translate",
		}));
		// html, from a language that is named
		let answer = post(
			&scene,
			path,
			json!({
				"texts": ["<b>Ton</b>"], "to": "en", "from": "de", "html": true,
			}),
		)
		.await?;
		json_of(answer)["texts"].xpect_eq(json!([
			{"text": "[html en] <b>Ton</b>", "from": "de"},
		]));
		OK
	})
	.await;
}

/// Nothing is asked, nor charged for, where there is nothing to translate or
/// more than Google takes.
#[beet::test]
async fn asks_only_what_google_takes() {
	with_scene(&default(), |scene| async move {
		let google = scene.own::<GoogleTranslateClient>().await?;
		let translate = |texts: Vec<String>| {
			google.translate(texts, "fr".into(), None, TextFormat::Plain)
		};
		let before = scene.mock.calls().len();
		translate(Vec::new()).await?.texts.len().xpect_eq(0);
		translate(texts(&["", " "])).await?.texts.len().xpect_eq(2);
		translate(vec!["é".repeat(30_001)])
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("30001 in 1");
		translate(vec!["a".into(); 1025]).await.xpect_err();
		google
			.detect(" ".into(), TextFormat::Plain)
			.await
			.xpect_err();
		for (kind, bytes) in
			[(MediaType::Markdown, 1), (MediaType::Pdf, 20_000_001)]
		{
			google
				.translate_document(
					MediaBytes::new(kind, vec![0; bytes]),
					"fr".into(),
					None,
					false,
				)
				.await
				.xpect_err();
		}
		scene.mock.calls().len().xpect_eq(before);
		// a character is a code point, however many bytes it has
		translate(vec!["é".repeat(30_000)]).await?;
		OK
	})
	.await;
}

/// Google fails at a text too short to tell the language of, which asking
/// again does not help.
#[beet::test]
async fn says_to_name_the_language() {
	with_scene(&default(), |scene| async move {
		let google = scene.own::<GoogleTranslateClient>().await?;
		let translate = |from: Option<SmolStr>| {
			google.translate(
				texts(&[GoogleTranslateMock::SHORT]),
				"fr".into(),
				from,
				TextFormat::Plain,
			)
		};
		let before = scene.mock.calls().len();
		let failure = failed(translate(None).await);
		failure.kind.xpect_eq(ApiFailureKind::Unknown);
		failure
			.message
			.as_str()
			.xpect_contains("say which it is in");
		(scene.mock.calls().len() - before).xpect_eq(1);
		translate(Some("en".into())).await?;
		OK
	})
	.await;
}

#[beet::test]
async fn lists_and_detects_languages() {
	with_scene(&default(), |scene| async move {
		let named = Request::get("google_translate/languages?named-in=en");
		json_of(ask(&scene, named).await?).xpect_eq(json!([
			{
				"code": "fr", "name": "French",
				"is_source": true, "is_target": true,
			},
			{
				"code": "xx", "name": "Old",
				"is_source": true, "is_target": false,
			},
		]));
		let bare = Request::get("google_translate/languages");
		json_of(ask(&scene, bare).await?)[0]["name"].xpect_eq(Json::Null);
		let found = post(
			&scene,
			"google_translate/detect",
			json!({"text": "Das ist Ton."}),
		)
		.await?;
		json_of(found).xpect_eq(json!({"language": "de", "confidence": 0.87}));
		OK
	})
	.await;
}

/// It answers the document, and asks once however the answer is spoiled, each
/// asking being charged for.
#[beet::test(timeout_ms = 60_000)]
async fn translates_a_document_once() {
	let mock = GoogleTranslateMock::default();
	let charged = mock.charged.clone();
	with_scene(&mock, |scene| async move {
		let body = json!({
			"document": {
				"name": "glazes.docx",
				"source": {"base64": BASE64_STANDARD.encode("Glazes")},
			},
			"to": "fr",
		});
		let path = "google_translate/translate-document";
		let answer = post(&scene, path, body).await?;
		answer.media_type().xpect_eq(MediaType::Docx);
		answer.bytes().as_ref().xpect_eq(b"[fr] Glazes".as_slice());
		// a spoiled answer is not asked for again
		let google = scene.own::<GoogleTranslateClient>().await?;
		ContractChecks::new(&scene.mock)
			.spoiled(
				path,
				false,
				|act, _| {
					let google = google.clone();
					Box::pin(async move {
						google
							.translate_document(
								MediaBytes::new(
									MediaType::Pdf,
									format!("act {act}").into_bytes(),
								),
								"fr".into(),
								None,
								true,
							)
							.await
					})
				},
				|act| {
					let act = format!("act {act}").into_bytes();
					let times = charged
						.lock()
						.unwrap()
						.iter()
						.filter(|one| **one == act)
						.count();
					Box::pin(async move { times.xok() })
				},
			)
			.await
	})
	.await;
}

/// What whoever is asked to consent is told.
#[beet::test]
async fn shows_what_is_charged() {
	with_scene(&default(), |scene| async move {
		let tag = scene
			.world()
			.with_state::<Query<Entity, With<GoogleTranslateClient>>, _>(
				|query| query.iter().next(),
			)
			.await
			.unwrap();
		let tag = scene.world().entity(tag);
		let request =
			|body: Json| Request::post("ask").with_json_body(&body).unwrap();
		tag.call_detached(
			GoogleTranslateText::describe.into_action(),
			// a blank one is not sent, so not shown or counted
			request(json!({
				"texts": ["  ", "The kiln\nis hot.", "Ton"], "to": "fr",
			})),
		)
		.await?
		.xpect_eq(
			r#""The kiln\nis hot." into `fr`, 19 characters in all, charged to the project `pottery-1234`"#,
		);
		tag.call_detached(
			GoogleTranslateDetect::describe.into_action(),
			request(json!({"text": "a".repeat(100)})),
		)
		.await?
		.xpect_eq(format!(
			"\"{}…\", 100 characters in all, charged to the project \
			 `pottery-1234`",
			"a".repeat(60)
		));
		// an xlsx is charged as a text is
		tag.call_detached(
			GoogleTranslateDocument::describe.into_action(),
			request(json!({
				"document": {
					"name": "prices.xlsx",
					"source": {"base64": BASE64_STANDARD.encode("Glazes")},
				},
				"to": "fr",
			})),
		)
		.await?
		.xpect_eq(
			"`prices.xlsx`, 1 KB, into `fr`, each character charged to the \
			 project `pottery-1234`",
		);
		tag.call_detached(
			GoogleTranslateDocument::describe.into_action(),
			request(json!({
				"document": {
					"name": "glazes.pdf",
					"source": {"base64": BASE64_STANDARD.encode("Glazes")},
				},
				"to": "fr",
			})),
		)
		.await?
		.xpect_eq(
			"`glazes.pdf`, 1 KB, into `fr`, each page charged to the project \
			 `pottery-1234`",
		);
		OK
	})
	.await;
}

/// The project is put in an address, so it is one name and nothing else.
#[beet::test]
fn a_project_is_a_name() {
	GoogleTranslateClient::base("example.com:pottery-1").xpect_ok();
	for project in ["", "a/b", "a?b", "a b", "../b"] {
		GoogleTranslateClient::base(project).xpect_err();
	}
}

/// The readme's own scene for an agent that translates without asking.
#[beet::test]
fn a_scene_lets_an_agent_translate() {
	let scene = include_str!("README.md")
		.split("```html")
		.nth(2)
		.and_then(|scene| scene.split("```").next())
		.unwrap();
	let mut app = App::new();
	app.add_plugins((BeetPlugins, GooglePlugin));
	BsxParser::spawn_checked(
		app.world_mut(),
		&format!(
			r#"<Entity>
				<GoogleAccount bx:ref="office" name="office"
					client_id="1234.apps.googleusercontent.com"
					secret="OFFICE_GOOGLE"/>
				<Router>{scene}</Router>
			</Entity>"#
		),
	)
	.unwrap();
	app.world_mut()
		.query::<&VerbRules>()
		.single(app.world())
		.unwrap()
		.verbs
		.get("google_translate/translate")
		.copied()
		.xpect_eq(Some(VerbRule::Allow));
}
