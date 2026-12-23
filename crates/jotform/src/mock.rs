//! [`MockJotform`], an account at Jotform, and the suites run over it.
//!
//! Written from its reference, ie
//! [submissions](https://www.jotform.com/developers/api/form-submissions/),
//! [questions](https://www.jotform.com/developers/api/questions/) and
//! [webhooks](https://www.jotform.com/developers/api/webhooks/), an answer's
//! shape from its own
//! [answer renderer](https://www.npmjs.com/package/jotform-answer-fields-dev-pack).
use crate::client::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

const FORM: &str = "251234567890123";
const OTHER: &str = "251234567890124";
/// How many submissions make three pages.
const MANY: usize = 2 * JotformClient::PAGE + 5;
/// The one that answered everything.
const WHOLE: usize = 7;
/// One whose clocks never change, so that no run falls in an hour read twice.
const ZONE: &str = "Australia/Brisbane";

/// A clone is the same account.
#[derive(Clone)]
struct MockJotform(Arc<Mutex<MockAccount>>);

struct MockAccount {
	/// The first submitted first.
	submissions: Vec<Json>,
	/// Of [`FORM`], each by its place.
	webhooks: Vec<String>,
	conditions: Json,
}

/// A status and a body.
type MockAnswer = (StatusCode, Json);

fn id(index: usize) -> String {
	format!("{}", 6_246_813_579_000_000_000_u64 + index as u64)
}

fn wire_time(time: Timestamp) -> String {
	ZonedTime::new(time, TimeZoneId::parse(ZONE).unwrap())
		.format_local()
		.unwrap()
		.replacen('T', " ", 1)
}

fn read_time(text: &str) -> Timestamp {
	let zone = TimeZoneId::parse(ZONE).unwrap();
	ZonedTime::from_local(&text.replacen(' ', "T", 1), zone)
		.unwrap()
		.at
}

fn ok(content: Json) -> MockAnswer {
	let body = json!({
		"responseCode": 200, "message": "success", "content": content,
		"duration": "21.05ms", "limit-left": 9_921,
	});
	(StatusCode::OK, body)
}

/// By [what each status means](https://www.jotform.com/developers/api/get-submission/).
fn refused(status: u16, message: &str) -> MockAnswer {
	let body = json!({
		"responseCode": status, "message": message, "content": "",
	});
	(StatusCode::new(status), body)
}

fn not_found() -> MockAnswer { refused(404, "User not found") }

impl Default for MockJotform {
	fn default() -> Self {
		let mut account = MockAccount {
			submissions: default(),
			webhooks: vec!["https://example.com/another/".into()],
			conditions: json!([{
				"action": [{ "to": "owner@example.com" }],
				"index": "0", "type": "email",
			}]),
		};
		let first = Timestamp::from_secs(Timestamp::now().secs())
			- Duration::from_secs(60 * (MANY as u64 + 24 * 60));
		for index in 0..MANY {
			let submitted = first + Duration::from_secs(60 * index as u64);
			account.submit(id(index), submitted);
		}
		account.submissions[WHOLE]["answers"] = MockAccount::answers();
		// one put in the trash
		account.submit(id(MANY), first + Duration::from_secs(30));
		account.submissions[MANY]["status"] = json!("DELETED");
		Self(Arc::new(Mutex::new(account)))
	}
}

impl MockAccount {
	fn submit(&mut self, id: String, submitted: Timestamp) {
		self.submissions.push(json!({
			"id": id,
			"form_id": FORM,
			"ip": "203.0.113.7",
			"created_at": wire_time(submitted),
			"status": "ACTIVE",
			"new": "1",
			"flag": "0",
			"notes": "",
			"updated_at": null,
			"answers": {
				"1": { "name": "heading", "order": "1", "text": "Workshop survey", "type": "control_head" },
				"5": { "name": "nickname", "order": "3", "text": "What do we call you?", "type": "control_textbox", "answer": "Lian" },
				"6": { "name": "note", "order": "4", "text": "Anything else?", "type": "control_textarea" },
			},
		}));
	}

	/// Each question by its id, its order, its kind, its words and what it is
	/// set to.
	fn questions() -> Json {
		let mut questions = serde_json::Map::new();
		for (order, (id, kind, text, more)) in [
			("1", "head", "Workshop survey", json!({})),
			("3", "fullname", "Full Name", json!({
				"sublabels": "{\"prefix\":\"Prefix\",\"first\":\"First Name\",\"middle\":\"Middle Name\",\"last\":\"Family Name\"}",
				"middle": "Yes", "prefix": "No",
			})),
			("5", "textbox", "What do we call you?", json!({ "validation": "None" })),
			("6", "textarea", "Anything else?", json!({ "required": "No" })),
			("4", "email", "E-mail", json!({})),
			("7", "address", "Address", json!({ "subfields": "st1|city|zip" })),
			("8", "phone", "Phone", json!({})),
			("9", "datetime", "Which day?", json!({ "allowTime": "No", "format": "ddmmyyyy" })),
			("10", "datetime", "And when?", json!({ "allowTime": "Yes" })),
			("11", "time", "Between", json!({ "range": "Yes" })),
			("12", "birthdate", "Birth Date", json!({})),
			("13", "number", "How many of you?", json!({ "minValue": "1", "maxValue": "8" })),
			("14", "rating", "How was it?", json!({ "stars": "5" })),
			("15", "scale", "Would you come again?", json!({ "scaleAmount": "10", "fromText": "Never", "toText": "Surely" })),
			("16", "dropdown", "Which class?", json!({ "options": "Glaze|Wheel", "special": "None" })),
			("17", "radio", "Which firing?", json!({ "options": "Gas|Wood", "allowOther": "Yes" })),
			("18", "checkbox", "What have you made?", json!({ "options": "Bowl|Mug|Plate" })),
			("19", "matrix", "How satisfied are you?", json!({
				"inputType": "Radio Button",
				"mrows": "Service Quality|Cleanliness", "mcolumns": "Not Satisfied|Satisfied",
			})),
			("20", "matrix", "When are you free?", json!({
				"inputType": "Check Box",
				"mrows": "Weekdays|Weekends", "mcolumns": "Morning|Evening",
			})),
			("21", "fileupload", "Your sketches", json!({ "allowMultiple": "Yes" })),
			("22", "signature", "Sign here", json!({})),
			("23", "hidden", "Member", json!({ "required": "No" })),
			("2", "button", "Submit", json!({})),
		]
		.into_iter()
		.enumerate()
		{
			let mut question = json!({
				"qid": id, "name": format!("q{id}"), "order": (order + 1).to_string(),
				"type": format!("control_{kind}"), "text": text,
				"required": "Yes",
			});
			for (name, value) in more.as_object().unwrap() {
				question[name] = value.clone();
			}
			questions.insert(id.into(), question);
		}
		Json::Object(questions)
	}

	/// An answer to each question, as the renderer is given one.
	fn answers() -> Json {
		let mut answers = Self::questions();
		for (id, answer) in [
			(
				"3",
				json!({ "first": "Sarah", "middle": "", "last": "Okafor" }),
			),
			("4", json!("sarah@example.com")),
			("5", json!("Sal")),
			("6", json!("Quiet.")),
			(
				"7",
				json!({ "addr_line1": "1 Example St", "city": "Exampleton", "postal": "06660" }),
			),
			(
				"8",
				json!({ "area": "312", "phone": "5550106", "full": "(312) 5550106" }),
			),
			("9", json!({ "day": "31", "month": "10", "year": "2026" })),
			(
				"10",
				json!({ "year": "2026", "month": "10", "day": "31", "hour": "2", "min": "10", "ampm": "PM" }),
			),
			(
				"11",
				json!({ "hourSelect": "9", "minuteSelect": "00", "ampm": "AM", "hourSelectRange": "5", "minuteSelectRange": "30", "ampmRange": "PM" }),
			),
			(
				"12",
				json!({ "month": "October", "day": "11", "year": "1990" }),
			),
			("13", json!("2")),
			("14", json!("4")),
			("15", json!("9")),
			("16", json!("Glaze")),
			("17", json!({ "other": "Raku" })),
			("18", json!(["Bowl", "Mug"])),
			(
				"19",
				json!({ "Service Quality": "Satisfied", "Cleanliness": "Not Satisfied" }),
			),
			(
				"20",
				json!({ "Weekdays": "[\"Evening\"]", "Weekends": "[\"Morning\",\"Evening\"]" }),
			),
			(
				"21",
				json!([
					format!(
						"http://www.jotform.com/uploads/example/{FORM}/{}/bowl.png",
						id_of_whole()
					),
					format!(
						"http://www.jotform.com/uploads/example/{FORM}/{}/mug.png",
						id_of_whole()
					),
				]),
			),
			(
				"22",
				json!("https://www.jotform.com/uploads/example/signature.png"),
			),
			("23", json!("m-19")),
		] {
			answers[id]["answer"] = answer;
		}
		answers
	}

	/// Two pages of them, and one in the trash.
	fn forms() -> Vec<Json> {
		let form = |id: &str, title: &str, status: &str| json!({ "id": id, "title": title, "status": status, "count": "14", "new": "2" });
		[
			form(FORM, "Workshop survey", "ENABLED"),
			form(OTHER, "Another", "DISABLED"),
			form("251234567890125", "Gone", "DELETED"),
		]
		.into_iter()
		.chain((0..JotformClient::PAGE).map(|index| {
			form(
				&format!("26{index:013}"),
				&format!("Form {index}"),
				"ENABLED",
			)
		}))
		.collect()
	}

	/// The page asked for, "20 by default, 1000 at most".
	fn page(all: Vec<Json>, params: &RequestParams) -> MockAnswer {
		let number = |name: &str, usual: usize| {
			params.get(name).map_or(usual, |text| text.parse().unwrap())
		};
		let (limit, offset) =
			(number("limit", 20).min(1_000), number("offset", 0));
		let page = all.into_iter().skip(offset).take(limit).collect::<Vec<_>>();
		let count = page.len();
		let (status, mut body) = ok(Json::Array(page));
		body["resultSet"] =
			json!({ "offset": offset, "limit": limit, "count": count });
		(status, body)
	}

	/// Those for which every condition of the filter holds, "use :gt, :lt or
	/// :ne for comparisons", a time never set meeting none.
	fn submissions(
		&self,
		form: Option<&str>,
		params: &RequestParams,
	) -> MockAnswer {
		let mut held = self.submissions.clone();
		held.retain(|held| form.is_none_or(|form| held["form_id"] == form));
		let filter = params
			.get("filter")
			.map(|filter| serde_json::from_str::<Json>(filter).unwrap())
			.unwrap_or_default();
		for (condition, wanted) in filter.as_object().into_iter().flatten() {
			held.retain(|held| match condition.as_str() {
				"formIDs" => {
					wanted.as_array().unwrap().contains(&held["form_id"])
				}
				condition => {
					let field = condition.strip_suffix(":gt").unwrap();
					held[field].as_str().is_some_and(|time| {
						read_time(time) > read_time(wanted.as_str().unwrap())
					})
				}
			});
		}
		Self::page(held, params)
	}

	fn webhooks(&self) -> Json {
		self.webhooks
			.iter()
			.enumerate()
			.map(|(place, url)| (place.to_string(), json!(url)))
			.collect::<serde_json::Map<_, _>>()
			.xmap(Json::Object)
	}

	fn answer(
		&mut self,
		method: HttpMethod,
		path: &[&str],
		params: &RequestParams,
		form: &RequestParams,
	) -> MockAnswer {
		match (method, path) {
			(HttpMethod::Get, ["user"]) => ok(json!({
				"username": "workshop_team", "name": "Workshop team",
				"email": "team@example.com", "website": "https://example.com",
			})),
			(HttpMethod::Get, ["user", "forms"]) => {
				Self::page(Self::forms(), params)
			}
			(HttpMethod::Get, ["user", "submissions"]) => {
				self.submissions(None, params)
			}
			(HttpMethod::Get, ["submission", id]) => self
				.submissions
				.iter()
				.find(|held| held["id"] == *id)
				.map_or_else(not_found, |held| ok(held.clone())),
			(_, ["form", form, ..])
				if !Self::forms().iter().any(|held| held["id"] == *form) =>
			{
				not_found()
			}
			(HttpMethod::Get, ["form", FORM, "properties"]) => ok(json!({
				"title": "Workshop survey", "formWidth": "650",
				"conditions": self.conditions,
			})),
			(HttpMethod::Get, ["form", _, "properties"]) => {
				ok(json!({ "title": "Another" }))
			}
			(HttpMethod::Get, ["form", FORM, "questions"]) => {
				ok(Self::questions())
			}
			(HttpMethod::Get, ["form", _, "questions"]) => ok(json!([])),
			(HttpMethod::Get, ["form", form, "submissions"]) => {
				self.submissions(Some(form), params)
			}
			(HttpMethod::Get, ["form", FORM, "webhooks"]) => {
				ok(self.webhooks())
			}
			(HttpMethod::Post, ["form", FORM, "webhooks"]) => {
				let url = form.get("webhookURL").unwrap();
				self.webhooks.push(format!("{url}/"));
				ok(self.webhooks())
			}
			(HttpMethod::Delete, ["form", FORM, "webhooks", place]) => {
				self.webhooks.remove(place.parse().unwrap());
				ok(json!({}))
			}
			_ => not_found(),
		}
	}
}

fn id_of_whole() -> String { id(WHOLE) }

impl MockJotform {
	fn account(&self) -> MutexGuard<'_, MockAccount> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	fn response((status, body): MockAnswer) -> Response {
		Response::from_status_body(status, body.to_string(), MediaType::Json)
	}

	/// Someone goes back to a submission, and changes it.
	fn edit(&self, index: usize) {
		self.account().submissions[index]["updated_at"] =
			json!(wire_time(Timestamp::now()));
	}
}

impl VendorMock for MockJotform {
	fn install(&self, app: &mut App) { app.add_plugins(JotformPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			let is_form = parts
				.headers
				.first_raw("content-type")
				.is_some_and(|kind| kind.contains("x-www-form-urlencoded"));
			let form = match is_form {
				true => String::from_utf8_lossy(&body).into_owned(),
				false => String::new(),
			};
			let form =
				Request::get("form").with_query_string(&form).into_parts().0;
			let path = parts
				.path()
				.iter()
				.map(SmolStr::as_str)
				.filter(|segment| !segment.is_empty())
				.collect::<Vec<_>>();
			let answer = this.account().answer(
				*parts.method(),
				&path,
				parts.url().params(),
				form.url().params(),
			);
			Self::response(answer).xok()
		})
	}

	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		// "check your key, permissions and account region"
		let answer = match refusal {
			MockRefusal::LapsedToken => refused(401, "You're not authorized"),
			MockRefusal::Forbidden => refused(403, "You're not authorized"),
			MockRefusal::NotFound => not_found(),
			MockRefusal::QuotaSpent => refused(429, "API-Limit exceeded"),
			// "pause requests and review your API limits"
			MockRefusal::Throttled { .. } => refused(429, "Too many requests"),
			MockRefusal::Unavailable => refused(503, "Service unavailable"),
			// a key that only reads is told nothing the documentation has, and
			// an offset never lapses
			MockRefusal::RefusedScope | MockRefusal::CursorExpired => {
				return None;
			}
		};
		Self::response(answer).xsome()
	}

	fn happen(&self, event: MockEvent) {
		match event {
			MockEvent::Arrives { .. } => {
				let mut account = self.account();
				let id = id(account.submissions.len() + MANY);
				account.submit(id, Timestamp::now());
			}
			MockEvent::Changes { .. } => self.edit(0),
			MockEvent::Vanishes { .. } => {
				self.account().submissions[0]["status"] = json!("DELETED");
			}
		}
	}
}

mod test {
	use super::*;

	/// The account, and what `product` says of it.
	fn scene(product: &str) -> String {
		format!(
			r#"<JotformAccount bx:ref="studio" name="studio" secret="jotform"/>
			<Jotform account=$entity:studio zone="{ZONE}" {product}/>"#
		)
	}

	fn form(id: &str) -> FormId { FormId::parse(id).unwrap() }
	fn response(id: &str) -> FormResponseId {
		FormResponseId::parse(id).unwrap()
	}

	/// What [`WHOLE`] answered, as the contract has it.
	fn whole(mock: &MockJotform) -> FormResponse {
		let submitted = mock.account().submissions[WHOLE]["created_at"].clone();
		let file = |name: &str| FormFile {
			source: FormFileSource::Url(
				Url::parse(format!(
					"https://www.jotform.com/uploads/example/{FORM}/{}/{name}",
					id_of_whole()
				))
				.unwrap(),
			),
			name: Some(name.into()),
			media_type: None,
		};
		let list = |labels: &[&str]| {
			Value::List(
				labels
					.iter()
					.map(|label| Value::Str((*label).into()))
					.collect(),
			)
		};
		let mut answers = Map::default();
		for (question, answer) in [
			("3:first", Value::from("Sarah")),
			("3:last", "Okafor".into()),
			("4", "sarah@example.com".into()),
			("5", "Sal".into()),
			("6", "Quiet.".into()),
			("7:addr_line1", "1 Example St".into()),
			("7:city", "Exampleton".into()),
			("7:postal", "06660".into()),
			("8", "(312) 5550106".into()),
			("9", "2026-10-31".into()),
			("10", "2026-10-31T14:10".into()),
			("11", "09:00/17:30".into()),
			("12", "1990-10-11".into()),
			("13", Value::Float(2.)),
			("14", Value::Float(4.)),
			("15", Value::Float(9.)),
			("16", "Glaze".into()),
			("17", "Raku".into()),
			("18", list(&["Bowl", "Mug"])),
			("19:Service Quality", "Satisfied".into()),
			("19:Cleanliness", "Not Satisfied".into()),
			("20:Weekdays", list(&["Evening"])),
			("20:Weekends", list(&["Morning", "Evening"])),
			(
				"21",
				FormFile::answer(&[file("bowl.png"), file("mug.png")]).unwrap(),
			),
			(
				"22",
				"https://www.jotform.com/uploads/example/signature.png".into(),
			),
			("23", "m-19".into()),
		] {
			answers.insert(question, answer);
		}
		FormResponse {
			id: response(&id_of_whole()),
			form: form(FORM),
			submitted: read_time(submitted.as_str().unwrap()),
			answers,
		}
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_forms() {
		let mock = MockJotform::default();
		let ids = FormMockIds {
			form: form(FORM),
			title: "Workshop survey".into(),
			questions: [
				("3:first", FormMockKind::Text),
				("3:middle", FormMockKind::Text),
				("3:last", FormMockKind::Text),
				("5", FormMockKind::Text),
				("6", FormMockKind::Text),
				("4", FormMockKind::Email),
				("7:addr_line1", FormMockKind::Text),
				("7:city", FormMockKind::Text),
				("7:postal", FormMockKind::Text),
				("8", FormMockKind::Text),
				("9", FormMockKind::Time),
				("10", FormMockKind::Time),
				("11", FormMockKind::Time),
				("12", FormMockKind::Time),
				("13", FormMockKind::Number),
				("14", FormMockKind::Number),
				("15", FormMockKind::Number),
				("16", FormMockKind::Choice),
				("17", FormMockKind::OpenChoice),
				("18", FormMockKind::Choices),
				("19:Service Quality", FormMockKind::Choice),
				("19:Cleanliness", FormMockKind::Choice),
				("20:Weekdays", FormMockKind::Choices),
				("20:Weekends", FormMockKind::Choices),
				("21", FormMockKind::Files),
				("22", FormMockKind::Other),
				("23", FormMockKind::Text),
			]
			.into_iter()
			.map(|(question, kind)| {
				(QuestionId::parse(question).unwrap(), kind)
			})
			.collect(),
			responses: (0..MANY).map(|index| response(&id(index))).collect(),
			whole: whole(&mock),
			files: Some(QuestionId::parse("21").unwrap()),
			other: form(OTHER),
			missing: form("999999999999999"),
			missing_response: response(&id(MANY * 2)),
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
		for forms in ["", r#"forms=["251234567890124", "251234567890123"]"#] {
			let tag = format!(r#"watch=["form-responses"] {forms}"#);
			MockTransport::new(MockJotform::default())
				.run(&scene(&tag), async move |scene| {
					let feed = scene.feed("form-responses").await?;
					ChangeChecks::new(&scene.mock).feed(&feed).await
				})
				.await
				.unwrap();
		}
	}

	/// One edited is answered for the time it was, by the forms and the feed.
	#[beet::test(timeout_ms = 60_000)]
	async fn sees_what_is_edited() {
		let mock = MockJotform::default();
		let tag = r#"verbs=["forms"] watch=["form-responses"]"#;
		MockTransport::new(mock.clone())
			.run(&scene(tag), async move |scene| {
				let forms = scene.handle::<Forms>().await?;
				let feed = scene.feed("form-responses").await?;
				let landed = feed.pass().await?.landed;
				let since = Timestamp::now() - Duration::from_secs(60);
				mock.edit(3);
				let mut found = Vec::new();
				let mut page = None;
				loop {
					let query = ResponseQuery {
						form: form(FORM),
						since: Some(since),
					};
					let answer = forms.responses(query, page).await?;
					found.extend(
						answer.items.into_iter().map(|response| response.id),
					);
					page = answer.next;
					if page.is_none() {
						break;
					}
				}
				found.xpect_eq(vec![response(&id(3))]);
				feed.pass().await?.landed.xpect_eq(landed + 1);
				OK
			})
			.await
			.unwrap();
	}

	/// Nothing is said to be always there once a condition may hide it.
	#[beet::test]
	async fn requires_what_is_always_asked() {
		let hides = json!([{
			"action": "[{\"field\":\"5\",\"visibility\":\"Hide\"}]",
			"index": "0", "type": "field",
		}]);
		// written either way
		for (conditions, is_hidden) in [
			(json!([]), false),
			(hides.clone(), true),
			(json!(hides.to_string()), true),
		] {
			let mock = MockJotform::default();
			mock.account().conditions = conditions;
			MockTransport::new(mock)
				.run(&scene(r#"verbs=["forms"]"#), async move |scene| {
					let forms = scene.handle::<Forms>().await?;
					let fields =
						forms.form(form(FORM)).await?.unwrap().schema.fields;
					let field = |id: &str| {
						fields.iter().find(|field| field.key == id).unwrap()
					};
					field("3:first").required.xpect_eq(!is_hidden);
					field("3:middle").required.xpect_false();
					field("6").required.xpect_false();
					field("3:last")
						.label
						.as_deref()
						.xpect_eq(Some("Full Name: Family Name"));
					field("15")
						.description
						.as_deref()
						.xpect_eq(Some("1 is `Never`. 10 is `Surely`."));
					OK
				})
				.await
				.unwrap();
		}
	}

	/// Each form has one webhook of ours, and what it posts only has the feed
	/// ask.
	#[beet::test(timeout_ms = 30_000)]
	async fn wakes_for_its_deliveries() {
		let mock = MockJotform::default();
		let tag = r#"watch=["form-responses"] forms=["251234567890123"]"#;
		MockTransport::new(mock.clone())
			.run(&scene(tag), async move |scene| {
				let feed = scene.feed("form-responses").await?;
				feed.pass().await?;
				// 1. added once, beside another's
				let hook = scene.hook().await?;
				let base = Url::parse("https://example.com")?;
				hook.register(base.clone()).await?;
				hook.register(base.clone()).await?;
				mock.account().webhooks.clone().xpect_eq(vec![
					"https://example.com/another/".to_string(),
					"https://example.com/changes/hook/jotform/".to_string(),
				]);
				// 2. a delivery lands nothing of itself, "the POST body" being
				// [form data](https://www.jotform.com/developers/integrations/webhooks/)
				// with JSON in `rawRequest`
				let body = Request::get("")
					.with_param("formID", FORM)
					.with_param("submissionID", &id(MANY * 3))
					.with_param("rawRequest", r#"{"q5_nickname":"Lian"}"#)
					.query_string();
				let good = Request::post(hook.url(base.clone()))
					.with_header_raw(
						"content-type",
						"application/x-www-form-urlencoded",
					)
					.with_body(body);
				ChangeChecks::new(&scene.mock)
					.hook(&hook, MockDeliveries { good, old: None })
					.await?;
				feed.state().await?.landed.xpect_eq(0);
				// 3. ended twice, another's being its own
				for _ in 0..2 {
					hook.hook.unregister(hook.url(base.clone())).await?;
				}
				mock.account()
					.webhooks
					.clone()
					.xpect_eq(vec!["https://example.com/another/".to_string()]);
				OK
			})
			.await
			.unwrap();
	}
}
