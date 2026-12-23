//! [`MockTypeform`], an account at Typeform, and the suites run over it.
//!
//! Written from its reference, ie
//! [forms](https://www.typeform.com/developers/create/reference/retrieve-form/),
//! [responses](https://www.typeform.com/developers/responses/reference/retrieve-responses/)
//! and [webhooks](https://www.typeform.com/developers/webhooks/reference/create-or-update-webhook/),
//! and the examples beside each.
use crate::client::*;
use crate::hook::*;
use crate::prelude::*;
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

const FORM: &str = "u6nXL7";
const OTHER: &str = "lT4Z3j";
/// How many responses make three pages.
const MANY: usize = 2 * TypeformClient::PAGE + 5;
/// The one that answered everything.
const WHOLE: usize = 7;

/// A clone is the same account.
#[derive(Clone)]
struct MockTypeform(Arc<Mutex<MockAccount>>);

struct MockAccount {
	/// The one address answering with its responses.
	host: &'static str,
	/// Of [`FORM`], the first submitted first, among them some never finished.
	responses: Vec<Json>,
	/// By the form and the tag.
	webhooks: BTreeMap<(String, String), Json>,
}

/// A status and a body.
type MockAnswer = (StatusCode, Option<Json>);

fn token(index: usize) -> String { format!("{index:032x}") }

/// "In ISO 8601 format, UTC time, to the second".
fn wire_time(time: Timestamp) -> String {
	Timestamp::from_secs(time.secs()).format_iso8601()
}

/// By [its errors](https://www.typeform.com/developers/troubleshooting/).
fn refused(status: u16, code: &str, description: &str) -> MockAnswer {
	let body = json!({ "code": code, "description": description });
	(StatusCode::new(status), Some(body))
}

fn not_found() -> MockAnswer {
	refused(404, "NOT_EXISTING_ID", "Non existing form with id")
}

fn ok(body: Json) -> MockAnswer { (StatusCode::OK, Some(body)) }

impl Default for MockTypeform {
	fn default() -> Self {
		let mut account = MockAccount {
			host: TypeformAccount::HOSTS[0],
			responses: default(),
			webhooks: default(),
		};
		let first = Timestamp::now()
			- Duration::from_secs(60 * (MANY as u64 + 24 * 60));
		for index in 0..MANY {
			let submitted = first + Duration::from_secs(60 * index as u64);
			account.submit(token(index), submitted);
		}
		account.responses[WHOLE]["answers"] = MockAccount::answers();
		account.responses[WHOLE]["hidden"] = json!({ "member": "m-19" });
		// one that says no `response_id`, and one that came and left
		let known = account.responses[1].as_object_mut().unwrap();
		known.remove("response_id");
		account.submit("landed".into(), first);
		account.responses[MANY]["submitted_at"] = json!("0001-01-01T00:00:00Z");
		account.responses[MANY]["answers"] = Json::Null;
		Self(Arc::new(Mutex::new(account)))
	}
}

impl MockAccount {
	fn submit(&mut self, token: String, submitted: Timestamp) {
		self.responses.push(json!({
			"landing_id": token,
			"token": token,
			"response_id": token,
			"landed_at": wire_time(submitted),
			"submitted_at": wire_time(submitted),
			"metadata": { "browser": "default", "platform": "other" },
			"answers": [{
				"field": { "id": "JwWggjAKtOkA", "type": "short_text", "ref": "name" },
				"type": "text",
				"text": "Lian",
			}],
			"hidden": {},
			"calculated": { "score": 2 },
			"variables": [{ "key": "score", "type": "number", "number": 2 }],
		}));
	}

	/// An answer to each question, in no order.
	fn answers() -> Json {
		let answer = |id: &str, field: &str, kind: &str, value: Json| {
			json!({
				"field": { "id": id, "type": field, "ref": id },
				"type": kind,
				kind: value,
			})
		};
		let file = |name: &str| {
			format!(
				"https://api.typeform.com/forms/{FORM}/responses/{}/fields/X4BgU2f1K6tG/files/{name}",
				token(WHOLE)
			)
		};
		json!([
			answer("hVONkQcnSNRj", "dropdown", "text", json!("Studio")),
			answer("JwWggjAKtOkA", "short_text", "text", json!("Sarah")),
			answer("DlXFaesGBpoF", "long_text", "text", json!("Quiet.")),
			answer(
				"SMEUb7VJz92Q",
				"email",
				"email",
				json!("sarah@example.com")
			),
			answer(
				"K4tBip2OUqNQ",
				"phone_number",
				"phone_number",
				json!("+15005550006")
			),
			answer(
				"r5TP2oPGgHpc",
				"website",
				"url",
				json!("https://example.com")
			),
			answer("pn48RmPazVdM", "number", "number", json!(21)),
			answer("WOTdC00F8A3h", "rating", "number", json!(3)),
			answer("NRsxU591jIW9", "opinion_scale", "number", json!(0)),
			answer("RUqkXSeXBXSd", "yes_no", "boolean", json!(false)),
			answer(
				"KoJxDM3c6x8h",
				"date",
				"date",
				json!("2016-05-13T00:00:00Z")
			),
			answer(
				"ceIXxpbP3t2q",
				"multiple_choice",
				"choice",
				json!({ "label": "Glaze" })
			),
			answer(
				"k6TP9oLGgHjl",
				"multiple_choice",
				"choice",
				json!({ "other": "Raku" })
			),
			answer(
				"PNe8ZKBK8C2Q",
				"picture_choice",
				"choices",
				json!({ "labels": ["Bowl", "Mug"] })
			),
			answer(
				"abISxvbD5t1p",
				"ranking",
				"choices",
				json!({ "labels": ["Mug", "Bowl"] })
			),
			answer(
				"OU3E4w2zbpno",
				"checkbox",
				"choices",
				json!([{ "id": "m3", "label": "I agree", "ref": "agree" }])
			),
			answer(
				"rowMorning01",
				"multiple_choice",
				"choice",
				json!({ "label": "Yes" })
			),
			answer(
				"X4BgU2f1K6tG",
				"file_upload",
				"file_urls",
				json!([file("a-plan.pdf"), file("b-pot.jpg")])
			),
			answer(
				"9tz6uYjjiSWr",
				"signature",
				"signature",
				json!({ "url": file("signature.png"), "type": "drawn" })
			),
			answer(
				"T6E2XAwU83AS",
				"payment",
				"payment",
				json!({ "amount": "1", "last4": "1234", "name": "Sarah", "success": true })
			),
		])
	}

	/// Every question of [`FORM`] by its kind, as the reference has a field.
	fn form(&self) -> Json {
		let field = |id: &str, kind: &str, title: &str, properties: Json| {
			json!({
				"id": id, "ref": id, "title": title, "type": kind,
				"properties": properties,
				"validations": { "required": true },
			})
		};
		let choices = |labels: &[&str]| {
			labels
				.iter()
				.map(
					|label| json!({ "id": label, "ref": label, "label": label }),
				)
				.collect::<Vec<_>>()
		};
		let plain = || json!({});
		let mut held = Self::envelope(FORM, "Workshop survey", self.host);
		held["hidden"] = json!(["member"]);
		// "by a question", so nothing after it is always asked
		held["logic"] = json!([
			{ "type": "field", "ref": "SMEUb7VJz92Q", "actions": [{
				"action": "add", "details": {}, "condition": { "op": "always", "vars": [] },
			}] },
			{ "type": "field", "ref": "K4tBip2OUqNQ", "actions": [{
				"action": "jump",
				"details": { "to": { "type": "field", "value": "RUqkXSeXBXSd" } },
				"condition": { "op": "always", "vars": [] },
			}] },
		]);
		held["fields"] = json!([
			field("statement001", "statement", "Welcome", plain()),
			field(
				"JwWggjAKtOkA",
				"short_text",
				"What is your first name?",
				plain()
			),
			field(
				"groupAbout01",
				"group",
				"About you",
				json!({ "fields": [
				field("SMEUb7VJz92Q", "email", "Your email", plain()),
				field("K4tBip2OUqNQ", "phone_number", "Your phone", json!({ "default_country_code": "us" })),
			] })
			),
			field(
				"DlXFaesGBpoF",
				"long_text",
				"What is it like where you live?",
				plain()
			),
			field("r5TP2oPGgHpc", "website", "Your site", plain()),
			field("pn48RmPazVdM", "number", "Your age", plain()),
			field(
				"WOTdC00F8A3h",
				"rating",
				"How was it?",
				json!({ "steps": 5, "shape": "star" })
			),
			field(
				"NRsxU591jIW9",
				"opinion_scale",
				"Would you come again?",
				json!({
					"steps": 11, "start_at_one": false,
					"labels": { "left": "Never", "right": "Surely" },
				})
			),
			field("RUqkXSeXBXSd", "yes_no", "Have you thrown a pot?", plain()),
			field(
				"KoJxDM3c6x8h",
				"date",
				"Which day?",
				json!({ "structure": "DDMMYYYY", "separator": "/" })
			),
			field(
				"hVONkQcnSNRj",
				"dropdown",
				"Where?",
				json!({ "choices": choices(&["Studio", "Home"]) })
			),
			field(
				"ceIXxpbP3t2q",
				"multiple_choice",
				"Which class?",
				json!({
					"choices": choices(&["Glaze", "Wheel"]),
					"allow_multiple_selection": false, "allow_other_choice": false,
				})
			),
			field(
				"k6TP9oLGgHjl",
				"multiple_choice",
				"Which firing?",
				json!({
					"choices": choices(&["Gas", "Wood"]),
					"allow_multiple_selection": false, "allow_other_choice": true,
				})
			),
			field(
				"PNe8ZKBK8C2Q",
				"picture_choice",
				"Which do you like?",
				json!({
					"choices": choices(&["Bowl", "Mug"]), "allow_multiple_selection": true,
				})
			),
			field(
				"abISxvbD5t1p",
				"ranking",
				"In which order?",
				json!({ "choices": choices(&["Bowl", "Mug"]) })
			),
			field(
				"OU3E4w2zbpno",
				"checkbox",
				"Our terms",
				json!({ "choices": choices(&["I agree"]) })
			),
			field(
				"matrixTimes1",
				"matrix",
				"When are you free?",
				json!({ "fields": [
				field("rowMorning01", "multiple_choice", "Mornings", json!({
					"choices": choices(&["Yes", "No"]), "allow_multiple_selection": false,
				})),
			] })
			),
			field("X4BgU2f1K6tG", "file_upload", "Your sketches", plain()),
			field("9tz6uYjjiSWr", "signature", "Sign here", plain()),
			field(
				"T6E2XAwU83AS",
				"payment",
				"Your deposit",
				json!({ "currency": "USD" })
			),
		]);
		held
	}

	fn envelope(id: &str, title: &str, host: &str) -> Json {
		json!({
			"id": id,
			"type": "quiz",
			"title": title,
			"fields": [],
			"settings": { "is_public": true },
			"_links": {
				"display": format!("https://example.typeform.com/to/{id}"),
				"responses": format!("https://{host}/forms/{id}/responses"),
			},
		})
	}

	/// Two pages of them.
	fn forms() -> Vec<(String, String)> {
		[(FORM, "Workshop survey"), (OTHER, "Webhooks example")]
			.into_iter()
			.map(|(id, title)| (id.to_string(), title.to_string()))
			.chain((0..203).map(|index| {
				(format!("form{index:03}"), format!("Form {index}"))
			}))
			.collect()
	}

	fn is_form(id: &str) -> bool {
		Self::forms().iter().any(|(form, _)| form == id)
	}

	fn listed(params: &RequestParams) -> MockAnswer {
		let number = |name: &str, usual: usize| {
			params.get(name).map_or(usual, |text| text.parse().unwrap())
		};
		let (page, size) = (number("page", 1), number("page_size", 10));
		if page == 0 || size > 200 {
			return refused(400, "VALIDATION_ERROR", "page_size is too large");
		}
		let forms = Self::forms();
		let items = forms
			.iter()
			.skip((page - 1) * size)
			.take(size)
			.map(|(id, title)| json!({ "id": id, "title": title }))
			.collect::<Vec<_>>();
		ok(json!({
			"total_items": forms.len(),
			"page_count": forms.len().div_ceil(size),
			"items": items,
		}))
	}

	fn listed_responses(
		&self,
		form: &str,
		host: &str,
		params: &RequestParams,
	) -> MockAnswer {
		let size = params
			.get("page_size")
			.map_or(25, |size| size.parse::<usize>().unwrap());
		if size > 1_000 {
			return refused(400, "VALIDATION_ERROR", "page_size is too large");
		}
		let submitted = |response: &Json| {
			Timestamp::parse_iso8601(response["submitted_at"].as_str().unwrap())
				.unwrap()
				.secs()
		};
		// 1. "will not return any results when queried in a region different"
		let mut held = match form == FORM && host == self.host {
			true => self.responses.clone(),
			false => Vec::new(),
		};
		// 2. what is asked for
		if params.get("response_type").unwrap_or("completed") == "completed" {
			held.retain(|response| submitted(response) > 0);
		}
		if let Some(since) = params.get("since") {
			let since = since.parse::<i64>().unwrap();
			held.retain(|response| submitted(response) >= since);
		}
		if let Some(ids) = params.get("included_response_ids") {
			held.retain(|response| {
				ids.split(',').any(|id| response["token"] == id)
			});
		}
		// 3. "default is submitted_at,desc", going on past a token
		held.reverse();
		if let Some(before) = params.get("before") {
			let place =
				held.iter().position(|response| response["token"] == before);
			held.drain(..place.map_or(0, |place| place + 1));
		}
		ok(json!({
			"total_items": held.len(),
			"page_count": held.len().div_ceil(size),
			"items": held.into_iter().take(size).collect::<Vec<_>>(),
		}))
	}

	fn answer(
		&mut self,
		method: HttpMethod,
		host: &str,
		path: &[&str],
		params: &RequestParams,
		body: Json,
	) -> MockAnswer {
		match (method, path) {
			(HttpMethod::Get, ["me"]) => ok(json!({
				"alias": "Batman", "email": "bruce@example.com", "language": "en",
			})),
			(HttpMethod::Get, ["forms"]) => Self::listed(params),
			(_, ["forms", form, ..]) if !Self::is_form(form) => not_found(),
			(HttpMethod::Get, ["forms", FORM]) => ok(self.form()),
			(HttpMethod::Get, ["forms", form]) => {
				ok(Self::envelope(form, "Webhooks example", self.host))
			}
			(HttpMethod::Get, ["forms", form, "responses"]) => {
				self.listed_responses(form, host, params)
			}
			(HttpMethod::Put, ["forms", form, "webhooks", tag]) => {
				if !body["url"].as_str().unwrap().starts_with("https://") {
					return refused(
						400,
						"webhook_url_https_required",
						"The webhook URL must use https",
					);
				}
				let key = (form.to_string(), tag.to_string());
				self.webhooks.insert(key, body.clone());
				ok(body)
			}
			(HttpMethod::Delete, ["forms", form, "webhooks", tag]) => {
				let key = (form.to_string(), tag.to_string());
				match self.webhooks.remove(&key) {
					Some(_) => (StatusCode::NO_CONTENT, None),
					None => not_found(),
				}
			}
			_ => not_found(),
		}
	}
}

impl MockTypeform {
	fn account(&self) -> MutexGuard<'_, MockAccount> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	fn response((status, body): MockAnswer) -> Response {
		match body {
			Some(body) => Response::from_status_body(
				status,
				body.to_string(),
				MediaType::Json,
			),
			None => Response::from_status(status),
		}
	}
}

impl VendorMock for MockTypeform {
	fn install(&self, app: &mut App) { app.add_plugins(TypeformPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			let body = match body.is_empty() {
				true => Json::Null,
				false => serde_json::from_slice(&body)?,
			};
			let path = parts
				.path()
				.iter()
				.map(SmolStr::as_str)
				.filter(|segment| !segment.is_empty())
				.collect::<Vec<_>>();
			let answer = this.account().answer(
				*parts.method(),
				parts.url().host().unwrap_or_default(),
				&path,
				parts.url().params(),
				body,
			);
			Self::response(answer).xok()
		})
	}

	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		let answer = match refusal {
			MockRefusal::LapsedToken => refused(
				403,
				"AUTHENTICATION_ERROR",
				"Authentication credentials not found on the Request Headers",
			),
			MockRefusal::NotFound => not_found(),
			MockRefusal::Unavailable => {
				refused(503, "SERVICE_UNAVAILABLE", "Service unavailable")
			}
			// two a second are allowed, and no answer past that is documented
			MockRefusal::Throttled { .. } => {
				(StatusCode::TOO_MANY_REQUESTS, None)
			}
			// what a token without a scope is told is documented nowhere, nor
			// is any allowance or cursor that lapses
			MockRefusal::RefusedScope
			| MockRefusal::Forbidden
			| MockRefusal::QuotaSpent
			| MockRefusal::CursorExpired => return None,
		};
		Self::response(answer).xsome()
	}

	/// Somebody submits. A response is never changed, and one deleted is told
	/// of by nothing.
	fn happen(&self, event: MockEvent) {
		let mut account = self.account();
		match event {
			MockEvent::Arrives { .. } => {
				let token = token(account.responses.len() + MANY);
				account.submit(token, Timestamp::now());
			}
			MockEvent::Changes { .. } => {}
			MockEvent::Vanishes { .. } => drop(account.responses.remove(0)),
		}
	}
}

mod test {
	use super::*;

	/// The account, and what `product` says of it.
	fn scene(product: &str) -> String {
		format!(
			r#"<TypeformAccount bx:ref="studio" name="studio" secret="typeform"/>
			<Typeform account=$entity:studio {product}/>"#
		)
	}

	fn form(id: &str) -> FormId { FormId::parse(id).unwrap() }
	fn response(id: &str) -> FormResponseId {
		FormResponseId::parse(id).unwrap()
	}

	/// What [`WHOLE`] answered, as the contract has it.
	fn whole(mock: &MockTypeform) -> FormResponse {
		let submitted = &mock.account().responses[WHOLE]["submitted_at"];
		let file = |name: &str| {
			FormFile {
			source: FormFileSource::Url(
				Url::parse(format!(
					"https://api.typeform.com/forms/{FORM}/responses/{}/fields/X4BgU2f1K6tG/files/{name}",
					token(WHOLE)
				))
				.unwrap(),
			),
			name: None,
			media_type: None,
		}
		};
		let list = |labels: &[&str]| {
			Value::List(
				labels
					.iter()
					.map(|label| Value::Str((*label).into()))
					.collect(),
			)
		};
		let files = |files: &[FormFile]| FormFile::answer(files).unwrap();
		let mut answers = Map::default();
		for (question, answer) in [
			("JwWggjAKtOkA", Value::from("Sarah")),
			("SMEUb7VJz92Q", "sarah@example.com".into()),
			("K4tBip2OUqNQ", "+15005550006".into()),
			("DlXFaesGBpoF", "Quiet.".into()),
			("r5TP2oPGgHpc", "https://example.com".into()),
			("pn48RmPazVdM", Value::Float(21.)),
			("WOTdC00F8A3h", Value::Float(3.)),
			("NRsxU591jIW9", Value::Float(0.)),
			("RUqkXSeXBXSd", Value::Bool(false)),
			("KoJxDM3c6x8h", "2016-05-13".into()),
			("hVONkQcnSNRj", "Studio".into()),
			("ceIXxpbP3t2q", "Glaze".into()),
			("k6TP9oLGgHjl", "Raku".into()),
			("PNe8ZKBK8C2Q", list(&["Bowl", "Mug"])),
			("abISxvbD5t1p", list(&["Mug", "Bowl"])),
			("OU3E4w2zbpno", list(&["I agree"])),
			("rowMorning01", "Yes".into()),
			(
				"X4BgU2f1K6tG",
				files(&[file("a-plan.pdf"), file("b-pot.jpg")]),
			),
			("9tz6uYjjiSWr", files(&[file("signature.png")])),
			(
				"T6E2XAwU83AS",
				value!({
					"amount": "1", "last4": "1234", "name": "Sarah", "success": true,
				}),
			),
			("hidden:member", "m-19".into()),
		] {
			answers.insert(question, answer);
		}
		FormResponse {
			id: response(&token(WHOLE)),
			form: form(FORM),
			submitted: Timestamp::parse_iso8601(submitted.as_str().unwrap())
				.unwrap(),
			answers,
		}
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_forms() {
		let mock = MockTypeform::default();
		let ids = FormMockIds {
			form: form(FORM),
			title: "Workshop survey".into(),
			questions: [
				("JwWggjAKtOkA", FormMockKind::Text),
				("SMEUb7VJz92Q", FormMockKind::Email),
				("K4tBip2OUqNQ", FormMockKind::Text),
				("DlXFaesGBpoF", FormMockKind::Text),
				("r5TP2oPGgHpc", FormMockKind::Text),
				("pn48RmPazVdM", FormMockKind::Number),
				("WOTdC00F8A3h", FormMockKind::Number),
				("NRsxU591jIW9", FormMockKind::Number),
				("RUqkXSeXBXSd", FormMockKind::Bool),
				("KoJxDM3c6x8h", FormMockKind::Time),
				("hVONkQcnSNRj", FormMockKind::Choice),
				("ceIXxpbP3t2q", FormMockKind::Choice),
				("k6TP9oLGgHjl", FormMockKind::OpenChoice),
				("PNe8ZKBK8C2Q", FormMockKind::Choices),
				("abISxvbD5t1p", FormMockKind::Choices),
				("OU3E4w2zbpno", FormMockKind::Choices),
				("rowMorning01", FormMockKind::Choice),
				("X4BgU2f1K6tG", FormMockKind::Files),
				("9tz6uYjjiSWr", FormMockKind::Files),
				("T6E2XAwU83AS", FormMockKind::Other),
				("hidden:member", FormMockKind::Text),
			]
			.into_iter()
			.map(|(question, kind)| {
				(QuestionId::parse(question).unwrap(), kind)
			})
			.collect(),
			responses: (0..MANY).map(|index| response(&token(index))).collect(),
			whole: whole(&mock),
			files: Some(QuestionId::parse("X4BgU2f1K6tG").unwrap()),
			other: form(OTHER),
			missing: form("zzzzzz"),
			missing_response: response(&token(MANY * 2)),
		};
		MockTransport::new(mock)
			.run(&scene(r#"verbs=["forms"]"#), async move |scene| {
				let forms = scene.handle::<Forms>().await?;
				Forms::run(forms, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn feeds_its_changes() {
		let tag = r#"watch=["form-responses"] forms=["lT4Z3j", "u6nXL7"]"#;
		MockTransport::new(MockTypeform::default())
			.run(&scene(tag), async move |scene| {
				let feed = scene.feed("form-responses").await?;
				ChangeChecks::new(&scene.mock).feed(&feed).await
			})
			.await
			.unwrap();
	}

	/// What a jump may pass over is never required, and the row of a matrix
	/// says what the matrix does.
	#[beet::test]
	async fn requires_what_is_always_asked() {
		MockTransport::new(MockTypeform::default())
			.run(&scene(r#"verbs=["forms"]"#), async move |scene| {
				let forms = scene.handle::<Forms>().await?;
				let fields =
					forms.form(form(FORM)).await?.unwrap().schema.fields;
				fields
					.iter()
					.filter(|field| field.required)
					.map(|field| field.key.as_str())
					.collect::<Vec<_>>()
					.xpect_eq(vec![
						"JwWggjAKtOkA",
						"SMEUb7VJz92Q",
						"K4tBip2OUqNQ",
					]);
				let field = |id: &str| {
					fields.iter().find(|field| field.key == id).unwrap()
				};
				field("rowMorning01")
					.label
					.as_deref()
					.xpect_eq(Some("When are you free?: Mornings"));
				field("NRsxU591jIW9")
					.description
					.as_deref()
					.xpect_eq(Some("0 is `Never`. 10 is `Surely`."));
				OK
			})
			.await
			.unwrap();
	}

	/// An account's responses are in one data center, and any other answers
	/// that it has none.
	#[beet::test]
	async fn says_where_responses_are_kept() {
		let kept = TypeformAccount::HOSTS[1];
		for (host, is_found) in
			[("", false), (r#"host="api.eu.typeform.com""#, true)]
		{
			let mock = MockTypeform::default();
			mock.account().host = kept;
			let scene = format!(
				r#"<TypeformAccount bx:ref="studio" name="studio" secret="typeform" {host}/>
				<Typeform account=$entity:studio verbs=["forms"]/>"#
			);
			MockTransport::new(mock)
				.run(&scene, async move |scene| {
					let forms = scene.handle::<Forms>().await?;
					let query = ResponseQuery {
						form: form(FORM),
						since: None,
					};
					match (forms.responses(query, None).await, is_found) {
						(Ok(found), true) => {
							found.items.is_empty().xpect_false();
						}
						(Err(err), false) => {
							err.to_string().xpect_contains(kept);
						}
						_ => bevybail!("it asked the wrong address"),
					}
					OK
				})
				.await
				.unwrap();
		}
	}

	/// "Webhooks and applications are using responses", so one is added only at
	/// [the address](https://www.typeform.com/developers/get-started/responses-data-center/)
	/// the responses are kept at.
	#[beet::test]
	async fn registers_where_responses_are_kept() {
		let kept = TypeformAccount::HOSTS[1];
		let mock = MockTypeform::default();
		mock.account().host = kept;
		let tag = r#"watch=["form-responses"] forms=["u6nXL7"]"#;
		MockTransport::new(mock.clone())
			.run(&scene(tag), async move |scene| {
				let hook = scene.hook().await?;
				hook.register(Url::parse("https://example.com")?)
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains(kept);
				mock.account().webhooks.is_empty().xpect_true();
				OK
			})
			.await
			.unwrap();
	}

	/// What Typeform posts, by
	/// [how it signs](https://www.typeform.com/developers/webhooks/secure-your-webhooks/).
	fn delivery(
		event: &str,
		form: &str,
		response: &Json,
		key: &str,
	) -> Request {
		let mut posted = response.clone();
		let posted_fields = posted.as_object_mut().unwrap();
		posted_fields.remove("response_id");
		posted_fields.insert("form_id".into(), json!(form));
		let body = json!({
			"event_id": "LtWXD3crgy",
			"event_type": event,
			"form_response": posted,
		})
		.to_string();
		let mac = HmacSha256::sign(key.as_bytes(), body.as_bytes());
		let signature = format!("sha256={}", BASE64_STANDARD.encode(mac));
		Request::post("https://example.com/changes/hook/typeform")
			.with_header_raw(TypeformHook::HEADER, &signature)
			.with_header_raw("content-type", "application/json")
			.with_body(body)
	}

	/// Each form has one webhook of ours, and a delivery lands what the feed
	/// would have, once.
	#[beet::test(timeout_ms = 30_000)]
	async fn takes_its_deliveries() {
		let mock = MockTypeform::default();
		let tag = r#"watch=["form-responses"] forms=["lT4Z3j", "u6nXL7"]"#;
		MockTransport::new(mock.clone())
			.run(&scene(tag), async move |scene| {
				let feed = scene.feed("form-responses").await?;
				feed.pass().await?;
				// 1. subscribed twice, beside another machine's
				let hook = scene.hook().await?;
				let base = Url::parse("https://example.com")?;
				mock.account()
					.webhooks
					.insert((FORM.into(), "theirs".into()), json!({}));
				hook.register(base.clone()).await?;
				hook.register(base.clone()).await?;
				let held = mock.account().webhooks.clone();
				held.len().xpect_eq(3);
				let key = held
					.values()
					.find_map(|webhook| webhook["secret"].as_str())
					.unwrap()
					.to_string();
				// 2. proven by its key
				mock.account().submit(token(MANY * 3), Timestamp::now());
				let submitted =
					mock.account().responses.last().unwrap().clone();
				let good = || delivery("form_response", FORM, &submitted, &key);
				ChangeChecks::new(&scene.mock)
					.hook(&hook, MockDeliveries {
						good: good(),
						// nothing signed says when
						old: None,
					})
					.await?;
				// 3. landed once, however it is heard
				feed.state().await?.landed.xpect_eq(1);
				feed.pass().await?.landed.xpect_eq(1);
				// 4. and neither one unfinished nor another form's
				for (event, form) in [
					("form_response_partial", FORM),
					("form_response", "another"),
				] {
					let (parts, body) =
						delivery(event, form, &submitted, &key).into_parts();
					let body = body.into_bytes().await?;
					match hook.hook.read(parts, body).await? {
						HookDelivery::Changes(none) => {
							none.is_empty().xpect_true();
						}
						_ => bevybail!("expected no change"),
					}
				}
				// 5. ended twice, another's being its own
				for _ in 0..2 {
					hook.hook.unregister(hook.url(base.clone())).await?;
				}
				mock.account()
					.webhooks
					.keys()
					.map(|(_, tag)| tag.clone())
					.collect::<Vec<_>>()
					.xpect_eq(vec!["theirs".to_string()]);
				OK
			})
			.await
			.unwrap();
	}
}
