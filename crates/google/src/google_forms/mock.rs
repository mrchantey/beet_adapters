//! [`GoogleFormsMock`], answering as the
//! [discovery document](https://forms.googleapis.com/$discovery/rest?version=v1)
//! and the
//! [reference](https://developers.google.com/workspace/forms/api/reference/rest)
//! have each method. Its refusals are of the form
//! [AIP-193](https://google.aip.dev/193) gives, the reference showing none.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;

/// A pottery's forms, one of them with answers.
#[derive(Clone)]
struct GoogleFormsMock(Arc<Mutex<Vec<Json>>>);

#[derive(Clone, Copy)]
struct FormsRefusal(u16, &'static str, &'static str);

impl FormsRefusal {
	const NOT_FOUND: Self =
		Self(404, "NOT_FOUND", "Requested entity was not found.");
	const INVALID: Self = Self(
		400,
		"INVALID_ARGUMENT",
		"Request contains an invalid argument.",
	);

	fn body(&self) -> Json {
		let Self(code, status, message) = self;
		json!({"error": {
			"code": code, "message": message, "status": status,
		}})
	}

	fn respond(&self, body: &Json) -> Response {
		Response::with_json(body)
			.unwrap()
			.with_status(StatusCode::new(self.0))
	}
}

type Answered = Result<Json, FormsRefusal>;

impl GoogleFormsMock {
	const FORM: &'static str = "1IntakeOfThePottery";
	const OTHER: &'static str = "1SurveyOfNobody";
	/// The most on a page, the service being free to give fewer than asked for.
	const PAGE: usize = 2;
	const WHOLE: &'static str = "ACYDBNwhole";

	/// Five responses, a second apart, the third of them whole.
	fn new() -> Self {
		let text = |value: &str| json!([{ "value": value }]);
		let response = |second: usize, id: &str, answers: Json| {
			let time = format!("2026-03-01T09:00:{second:02}.250Z");
			let answers = answers
				.as_object()
				.unwrap()
				.iter()
				.map(|(id, given)| {
					let kind = match given[0]["fileId"].is_string() {
						true => "fileUploadAnswers",
						false => "textAnswers",
					};
					let answer =
						json!({"questionId": id, kind: { "answers": given }});
					(id.clone(), answer)
				})
				.collect::<serde_json::Map<_, _>>();
			json!({
				"formId": Self::FORM,
				"responseId": id,
				"createTime": time,
				"lastSubmittedTime": time,
				"respondentEmail": "robin@example.com",
				"answers": answers,
			})
		};
		let whole = json!({
			"0a000001": text("Robin Reed"),
			"0a000002": text("Two\nlines"),
			"0a000003": text("Blue"),
			"0a000004": text("Green, of my own"),
			"0a000005": [{ "value": "Cup" }, { "value": "Bowl" }],
			"0a000006": text("4"),
			"0a000007": text("3"),
			"0a000008": text("2027-03-05"),
			"0a000009": text("2027-03-05 14:30"),
			"0a00000a": text("03-05"),
			"0a00000b": text("09:15"),
			"0a00000c": text("01:30"),
			"0a00000d": [{
				"fileId": "1PhotoOfACup",
				"fileName": "cup.jpg",
				"mimeType": "image/jpeg",
			}],
			"0a00000e": text("Often"),
			"0a00000f": [{ "value": "Often" }, { "value": "Never" }],
			// no longer asked
			"0b000001": text("as it was"),
		});
		let mut first = response(1, "ACYDBNfirst", json!({}));
		// nothing answered, and so nothing there
		first.as_object_mut().unwrap().remove("answers");
		Self(Arc::new(Mutex::new(vec![
			first,
			response(2, "ACYDBNsecond", json!({"0a000001": text("Wren")})),
			response(3, Self::WHOLE, whole),
			response(4, "ACYDBNfourth", json!({"0a000006": text("many")})),
			response(5, "ACYDBNfifth", json!({"0a000001": text("Ash")})),
		])))
	}

	/// By
	/// <https://developers.google.com/workspace/forms/api/reference/rest/v1/forms>.
	fn form() -> Json {
		let ask = |id: &str, title: &str, kind: &str, about: Json| {
			json!({
				"itemId": format!("1{id}"),
				"title": title,
				"questionItem": {"question": {"questionId": id, kind: about}},
			})
		};
		let choices = |kind: &str, values: &[&str]| {
			let options = values
				.iter()
				.map(|value| json!({ "value": value }))
				.collect::<Vec<_>>();
			json!({"type": kind, "options": options})
		};
		let mut name = ask("0a000001", "Your name", "textQuestion", json!({}));
		name["questionItem"]["question"]["required"] = true.into();
		let mut open = choices("RADIO", &["Blue", "White"]);
		open["options"]
			.as_array_mut()
			.unwrap()
			.push(json!({ "isOther": true }));
		let mut late = ask(
			"0a000006",
			"How keen are you?",
			"scaleQuestion",
			json!({"low": 1, "high": 5, "lowLabel": "Not very"}),
		);
		late["questionItem"]["question"]["required"] = true.into();
		let grid = |id: &str, title: &str, kind: &str| {
			json!({
				"itemId": format!("1{id}"),
				"title": title,
				"questionGroupItem": {
					"questions": [{
						"questionId": id, "rowQuestion": {"title": "Throwing"},
					}],
					"grid": {"columns": choices(kind, &["Often", "Never"])},
				},
			})
		};
		json!({
			"formId": Self::FORM,
			"info": {
				"title": "Pottery intake",
				"documentTitle": "Intake (2027)",
			},
			"settings": {"emailCollectionType": "RESPONDER_INPUT"},
			"revisionId": "00000012",
			"responderUri": "https://docs.google.com/forms/d/e/1Any/viewform",
			"items": [
				{"itemId": "10", "title": "Welcome", "textItem": {}},
				name,
				ask(
					"0a000002",
					"About you",
					"textQuestion",
					json!({"paragraph": true}),
				),
				ask(
					"0a000003",
					"Glaze",
					"choiceQuestion",
					choices("DROP_DOWN", &["Blue", "White"]),
				),
				ask("0a000004", "Clay", "choiceQuestion", open),
				{"itemId": "11", "title": "What to make", "pageBreakItem": {}},
				ask(
					"0a000005",
					"Shapes",
					"choiceQuestion",
					choices("CHECKBOX", &["Cup", "Bowl", "Plate"]),
				),
				late,
				ask(
					"0a000007",
					"Rate us",
					"ratingQuestion",
					json!({"ratingScaleLevel": 5, "iconType": "STAR"}),
				),
				ask(
					"0a000008",
					"First day",
					"dateQuestion",
					json!({"includeYear": true}),
				),
				ask(
					"0a000009",
					"Pick up",
					"dateQuestion",
					json!({"includeYear": true, "includeTime": true}),
				),
				ask("0a00000a", "Birthday", "dateQuestion", json!({})),
				ask("0a00000b", "What time?", "timeQuestion", json!({})),
				ask(
					"0a00000c",
					"How long?",
					"timeQuestion",
					json!({"duration": true}),
				),
				ask(
					"0a00000d",
					"A photo",
					"fileUploadQuestion",
					json!({
						"folderId": "1UploadsOfThePottery",
						"maxFiles": 1, "maxFileSize": "10485760",
					}),
				),
				grid("0a00000e", "How often?", "RADIO"),
				// as the reference of `Grid` spells it
				grid("0a00000f", "Which week?", "CHECK_BOX"),
				ask("0a000010", "Something new", "sketchQuestion", json!({})),
			],
		})
	}

	fn whole() -> FormResponse {
		let mut answers = Map::default();
		for (question, answer) in [
			("respondentEmail", Value::Str("robin@example.com".into())),
			("0a000001", "Robin Reed".into()),
			("0a000002", "Two\nlines".into()),
			("0a000003", "Blue".into()),
			("0a000004", "Green, of my own".into()),
			("0a000005", Value::List(vec!["Cup".into(), "Bowl".into()])),
			("0a000006", Value::Float(4.0)),
			("0a000007", Value::Float(3.0)),
			("0a000008", "2027-03-05".into()),
			("0a000009", "2027-03-05T14:30:00".into()),
			("0a00000a", "03-05".into()),
			("0a00000b", "09:15:00".into()),
			("0a00000c", "PT1H30M".into()),
			(
				"0a00000d",
				FormFile::answer(&[FormFile {
					source: FormFileSource::Stored(
						FileId::parse("1PhotoOfACup").unwrap(),
					),
					name: Some("cup.jpg".into()),
					media_type: Some(MediaType::from_content_type(
						"image/jpeg",
					)),
				}])
				.unwrap(),
			),
			("0a00000e", "Often".into()),
			(
				"0a00000f",
				Value::List(vec!["Often".into(), "Never".into()]),
			),
			("0b000001", "as it was".into()),
		] {
			answers.insert(question, answer);
		}
		FormResponse {
			id: FormResponseId::parse(Self::WHOLE).unwrap(),
			form: FormId::parse(Self::FORM).unwrap(),
			submitted: Timestamp::parse_iso8601("2026-03-01T09:00:03.250Z")
				.unwrap(),
			answers,
		}
	}

	fn ids(&self) -> FormMockIds {
		use FormMockKind::*;
		let form = |id: &str| FormId::parse(id).unwrap();
		let response = |id: &str| FormResponseId::parse(id).unwrap();
		FormMockIds {
			form: form(Self::FORM),
			title: "Pottery intake".into(),
			questions: [
				("respondentEmail", Email),
				("0a000001", Text),
				("0a000002", Text),
				("0a000003", Choice),
				("0a000004", OpenChoice),
				("0a000005", Choices),
				("0a000006", Number),
				("0a000007", Number),
				("0a000008", Time),
				("0a000009", Time),
				("0a00000a", Time),
				("0a00000b", Time),
				("0a00000c", Time),
				("0a00000d", Files),
				("0a00000e", Choice),
				("0a00000f", Choices),
				("0a000010", Other),
			]
			.map(|(id, kind)| (QuestionId::parse(id).unwrap(), kind))
			.to_vec(),
			responses: self
				.0
				.lock()
				.unwrap()
				.iter()
				.map(|found| response(found["responseId"].as_str().unwrap()))
				.collect(),
			whole: Self::whole(),
			files: Some(QuestionId::parse("0a00000d").unwrap()),
			other: form(Self::OTHER),
			missing: form("1FormOfNobody"),
			missing_response: response("ACYDBNnobody"),
		}
	}

	/// A page of `items` from the one `pageToken` names.
	fn page(name: &str, items: Vec<Json>, parts: &RequestParts) -> Answered {
		let start = match parts.get_param("pageToken") {
			Some(token) => token
				.strip_prefix("page-")
				.and_then(|token| token.parse::<usize>().ok())
				.ok_or(FormsRefusal::INVALID)?,
			None => 0,
		};
		let rest = items.iter().skip(start);
		let page = rest.take(Self::PAGE).cloned().collect::<Vec<_>>();
		let end = start + page.len();
		// an empty list is left out, as the api leaves out every default
		let mut answer = json!({});
		if !page.is_empty() {
			answer[name] = page.into();
		}
		if end < items.len() {
			answer["nextPageToken"] = format!("page-{end}").into();
		}
		Ok(answer)
	}

	fn reply(&self, parts: &RequestParts) -> Answered {
		if *parts.method() != HttpMethod::Get {
			return Err(FormsRefusal::NOT_FOUND);
		}
		let responses = self.0.lock().unwrap().clone();
		let path = parts
			.url()
			.path()
			.iter()
			.map(SmolStr::as_str)
			.collect::<Vec<_>>();
		match path.as_slice() {
			["oauth2", "v2", "userinfo"] => {
				Ok(json!({"id": "1100", "email": "ann@example.com"}))
			}
			["v1", "forms", Self::FORM] => Ok(Self::form()),
			["v1", "forms", Self::OTHER] => {
				Ok(json!({"formId": Self::OTHER, "info": {"title": "Survey"}}))
			}
			["v1", "forms", Self::OTHER, "responses"] => {
				Self::page("responses", Vec::new(), parts)
			}
			// v1/forms.responses/list
			["v1", "forms", Self::FORM, "responses"] => {
				// "timestamp > N" and "timestamp >= N"
				let after = match parts.get_param("filter") {
					Some(filter) => {
						let (is_from, since) =
							match filter.strip_prefix("timestamp >= ") {
								Some(since) => (true, Some(since)),
								None => {
									(false, filter.strip_prefix("timestamp > "))
								}
							};
						let since = since
							.and_then(Timestamp::parse_iso8601)
							.ok_or(FormsRefusal::INVALID)?;
						since.millis() - i64::from(is_from)
					}
					None => -1,
				};
				let found = responses
					.into_iter()
					.filter(|found| {
						let time = found["lastSubmittedTime"].as_str().unwrap();
						Timestamp::parse_iso8601(time).unwrap().millis() > after
					})
					// "the `formId` field is not returned"
					.map(|mut found| {
						found.as_object_mut().unwrap().remove("formId");
						found
					})
					.collect();
				Self::page("responses", found, parts)
			}
			// v1/forms.responses/get
			["v1", "forms", Self::FORM, "responses", id] => responses
				.into_iter()
				.find(|found| found["responseId"] == **id)
				.ok_or(FormsRefusal::NOT_FOUND),
			// drive/v3/files/list
			["drive", "v3", "files"] => {
				assert!(parts.get_param("q").unwrap().starts_with(
					"mimeType = 'application/vnd.google-apps.form'"
				));
				let forms = vec![
					json!({"id": Self::FORM, "name": "Pottery intake"}),
					json!({"id": Self::OTHER, "name": "Survey"}),
					json!({"id": "1Third", "name": "A third"}),
				];
				Self::page("files", forms, parts)
			}
			_ => Err(FormsRefusal::NOT_FOUND),
		}
	}
}

impl VendorMock for GoogleFormsMock {
	fn install(&self, app: &mut App) { app.add_plugins(GooglePlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let is_known = request
			.headers
			.first_raw("authorization")
			.is_some_and(|sent| sent.contains(MockTransport::CREDENTIAL));
		let response = match is_known {
			false => self.refuse(&request, MockRefusal::LapsedToken).unwrap(),
			true => match self.reply(request.parts()) {
				Ok(reply) => Response::with_json(&reply).unwrap(),
				Err(refusal) => refusal.respond(&refusal.body()),
			},
		};
		Box::pin(async move { Ok(response) })
	}

	/// By <https://developers.google.com/workspace/forms/api/limits>, which
	/// names no time to wait. A refused scope is as
	/// <https://github.com/googleapis/googleapis/blob/master/google/api/error_reason.proto>
	/// has it.
	fn refuse(
		&self,
		_request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		let refused = match refusal {
			MockRefusal::LapsedToken => FormsRefusal(
				401,
				"UNAUTHENTICATED",
				"Request had invalid authentication credentials.",
			),
			MockRefusal::RefusedScope => FormsRefusal(
				403,
				"PERMISSION_DENIED",
				"Request had insufficient authentication scopes.",
			),
			MockRefusal::Forbidden => FormsRefusal(
				403,
				"PERMISSION_DENIED",
				"The caller does not have permission",
			),
			MockRefusal::Throttled { .. } => FormsRefusal(
				429,
				"RESOURCE_EXHAUSTED",
				"Quota exceeded for quota metric 'Expensive read requests'",
			),
			MockRefusal::NotFound => FormsRefusal::NOT_FOUND,
			MockRefusal::Unavailable => FormsRefusal(
				503,
				"UNAVAILABLE",
				"The service is currently unavailable.",
			),
			MockRefusal::QuotaSpent | MockRefusal::CursorExpired => {
				return None;
			}
		};
		let mut body = refused.body();
		if refusal == MockRefusal::RefusedScope {
			body["error"]["details"] = json!([{
				"@type": "type.googleapis.com/google.rpc.ErrorInfo",
				"reason": "ACCESS_TOKEN_SCOPE_INSUFFICIENT",
				"domain": "googleapis.com",
			}]);
		}
		refused.respond(&body).xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut responses = self.0.lock().unwrap();
		let now = Timestamp::now().format_iso8601();
		match event {
			MockEvent::Arrives { .. } => {
				let id = format!("ACYDBNnew{}", responses.len());
				responses.push(json!({
					"formId": Self::FORM,
					"responseId": id,
					"createTime": now,
					"lastSubmittedTime": now,
				}));
			}
			MockEvent::Changes { .. } => {
				responses[0]["lastSubmittedTime"] = now.into();
			}
			MockEvent::Vanishes { .. } => drop(responses.remove(0)),
		}
	}
}

/// Run `test` with the forms, their account and the tag declaring `tag` too.
async fn with_scene<Fut>(
	mock: &GoogleFormsMock,
	tag: &str,
	test: impl 'static + FnOnce(MockScene) -> Fut,
) where
	Fut: 'static + Future<Output = Result>,
{
	let scene = format!(
		r#"
<GoogleAccount bx:ref="office" name="office"
	client_id="1234.apps.googleusercontent.com" secret="OFFICE_GOOGLE"/>
<Router>
	<GoogleForms account=$entity:office {tag}/>
</Router>
"#
	);
	MockTransport::new(mock.clone())
		.run(&scene, test)
		.await
		.unwrap();
}

#[beet::test(timeout_ms = 30_000)]
async fn conforms() {
	let mock = GoogleFormsMock::new();
	let ids = mock.ids();
	with_scene(&mock, "", |scene| async move {
		let forms = scene.handle::<Forms>().await?;
		Forms::run(forms, scene.mock.clone(), ids).await
	})
	.await;
}

#[beet::test(timeout_ms = 30_000)]
async fn its_feed_conforms() {
	let tag = r#"watch=["form-responses"] forms=["1IntakeOfThePottery"]"#;
	with_scene(&GoogleFormsMock::new(), tag, |scene| async move {
		let feed = scene.feed("form-responses").await?;
		ChangeChecks::new(&scene.mock).feed(&feed).await
	})
	.await;
}

/// By the scopes of `drive.files.list` in Drive's
/// [discovery document](https://www.googleapis.com/discovery/v1/apis/drive/v3/rest).
#[beet::test]
fn lists_forms_under_a_metadata_scope() {
	let need = GoogleForms::scopes()
		.into_iter()
		.find(|need| need.used_by == "forms/list")
		.unwrap();
	for scope in ["drive.metadata.readonly", "drive.metadata"] {
		let scope = format!("https://www.googleapis.com/auth/{scope}");
		need.is_met(&ScopeSet::parse(&scope)).xpect_true();
	}
}

/// A later page may be passed over, and what it asks with it. What an end of a
/// scale is called is told.
#[beet::test]
async fn requires_the_first_page_alone() {
	with_scene(&GoogleFormsMock::new(), "", |scene| async move {
		let forms = scene.handle::<Forms>().await?;
		let form = FormId::parse(GoogleFormsMock::FORM)?;
		let fields = forms.form(form).await?.unwrap().schema.fields;
		let scale = fields.iter().find(|field| field.key == "0a000006");
		scale
			.unwrap()
			.description
			.as_deref()
			.xpect_eq(Some("1 is `Not very`."));
		fields
			.iter()
			.filter(|field| field.required)
			.map(|field| field.key.as_str())
			.collect::<Vec<_>>()
			.xpect_eq(vec!["respondentEmail", "0a000001"]);
		OK
	})
	.await;
}
