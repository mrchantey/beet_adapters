//! [`MockSurveyMonkey`], an account at SurveyMonkey, and the suites run over
//! it.
//!
//! Written from [its reference](https://api.surveymonkey.com/v3/docs) and the
//! [source of it](https://github.com/SurveyMonkey/public_api_docs/tree/main/includes),
//! ie its responses, its question types and its webhooks, and the examples
//! beside each. What `/details` adds to a question as it is made, ie the ids
//! of its choices, is by the
//! [schemas of a published connector](https://pypi.org/project/tap-surveymonkey/).
use crate::client::*;
use crate::hook::*;
use crate::prelude::*;
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

const SURVEY: &str = "105724755";
const OTHER: &str = "105724756";
/// How many finished responses make three pages.
const MANY: usize = 2 * SurveyMonkeyClient::PAGE + 5;
/// The one that answered everything.
const WHOLE: usize = 7;
/// The app's client id and its secret.
const APP: &str = "mockClient&mockSecret";
/// When the mock is told that its day's calls start again.
const DAY_RESET: &str = "3600";

/// A clone is the same account.
#[derive(Clone)]
struct MockSurveyMonkey(Arc<Mutex<MockAccount>>);

struct MockAccount {
	/// The finished ones, the first submitted first, then the rest.
	responses: Vec<Json>,
	/// The questions of [`SURVEY`].
	questions: Vec<Json>,
	webhooks: Vec<Json>,
	/// The path of each call answered.
	asked: Vec<String>,
}

/// A status and a body.
type MockAnswer = (StatusCode, Option<Json>);

fn id(index: usize) -> String { (5_007_154_000 + index).to_string() }

/// "2015-12-28T21:57:14+00:00", to the second.
fn wire_time(time: Timestamp) -> String {
	time.format_iso8601_secs().replace('Z', "+00:00")
}

/// Written with no offset or with one.
fn read_time(text: &str) -> Timestamp {
	Timestamp::parse_rfc3339(text)
		.or_else(|| Timestamp::parse_iso8601(&format!("{text}Z")))
		.unwrap()
}

fn ok(body: Json) -> MockAnswer { (StatusCode::OK, Some(body)) }

/// By [its error codes](https://api.surveymonkey.com/v3/docs#error-codes).
fn refused(status: u16, code: &str, name: &str, message: &str) -> MockAnswer {
	let body = json!({ "error": {
		"docs": "https://developer.surveymonkey.com/api/v3/#error-codes",
		"message": message, "id": code, "name": name,
		"http_status_code": status,
	}});
	(StatusCode::new(status), Some(body))
}

fn not_found() -> MockAnswer {
	refused(
		404,
		"1020",
		"Not Found",
		"There was an error retrieving the requested resource.",
	)
}

impl Default for MockSurveyMonkey {
	fn default() -> Self {
		let mut account = MockAccount {
			responses: default(),
			questions: MockAccount::questions(),
			webhooks: vec![json!({
				"id": "9000", "name": "Another's",
				"subscription_url": "https://another.example.com/",
			})],
			asked: default(),
		};
		let first = Timestamp::from_secs(Timestamp::now().secs())
			- Duration::from_secs(60 * (MANY as u64 + 24 * 60));
		for index in 0..MANY {
			let submitted = first + Duration::from_secs(60 * index as u64);
			account.submit(id(index), submitted);
		}
		account.responses[WHOLE]["pages"] = MockAccount::answers();
		account.responses[WHOLE]["custom_variables"] =
			json!({ "member": "m-19" });
		// one begun and not finished, and one turned away
		for (index, status) in [(MANY, "partial"), (MANY + 1, "disqualified")] {
			account.submit(id(index), first + Duration::from_secs(30));
			account.responses[index]["response_status"] = json!(status);
		}
		Self(Arc::new(Mutex::new(account)))
	}
}

impl MockAccount {
	/// One that took 144 seconds, as the example of one did.
	fn submit(&mut self, id: String, submitted: Timestamp) {
		self.responses.push(json!({
			"total_time": 144,
			"href": format!("https://api.surveymonkey.com/v3/surveys/{SURVEY}/responses/{id}"),
			"ip_address": "203.0.113.7",
			"recipient_id": "",
			"id": id,
			"logic_path": {},
			"metadata": {},
			"date_modified": wire_time(submitted),
			"response_status": "completed",
			"custom_variables": {},
			"custom_value": "",
			"page_path": [],
			"pages": [
				{ "id": "1", "questions": [
					{ "id": "11", "answers": [{ "text": "Lian" }] },
				]},
				{ "id": "2", "questions": [] },
			],
			"collector_id": "50253690",
			"date_created": wire_time(submitted - Duration::from_secs(144)),
			"survey_id": SURVEY,
			"collection_mode": "default",
		}));
	}

	/// One of each question there is, by
	/// [their types](https://github.com/SurveyMonkey/public_api_docs/blob/main/includes/_questions.md).
	fn questions() -> Vec<Json> {
		let options = |from: usize, texts: &[&str]| {
			texts
				.iter()
				.enumerate()
				.map(|(index, text)| {
					json!({
						"id": (from + index).to_string(), "text": text,
						"visible": true, "position": index + 1,
					})
				})
				.collect::<Vec<_>>()
		};
		let weighed = |from: usize, texts: &[&str]| {
			let mut options = options(from, texts);
			for (index, option) in options.iter_mut().enumerate() {
				option["weight"] = json!(index + 1);
			}
			options
		};
		let other = |id: &str, is_answer_choice: bool| {
			json!({
				"id": id, "text": "Other (please specify)", "visible": true,
				"position": 0, "num_chars": 100, "num_lines": 3,
				"is_answer_choice": is_answer_choice, "apply_all_rows": false,
				"error_text": "",
			})
		};
		let contact = |id: &str, kind: &str, is_visible: bool| {
			json!({
				"id": id, "type": kind, "text": "", "position": 1,
				"visible": is_visible, "required": true,
			})
		};
		let not_applicable = |id: &str| {
			json!({
				"id": id, "text": "N/A", "visible": true, "position": 9,
				"is_na": true, "weight": 0,
			})
		};
		let mut stars = weighed(2411, &["", "", "", "", ""]);
		stars.push(not_applicable("2419"));
		let mut places = options(2511, &["1", "2", "3"]);
		places.push(not_applicable("2519"));
		[
			("10", "presentation", "descriptive_text", "Hello", json!({})),
			("11", "open_ended", "single", "What do we call you?", json!({})),
			("12", "open_ended", "essay", "Anything else?", json!({})),
			("13", "open_ended", "single", "Where do we write?", json!({
				"validation": { "type": "email", "text": "No.", "min": null, "max": null, "sum": null, "sum_text": "" },
			})),
			("14", "open_ended", "single", "How much do you like it?", json!({
				"display_options": {
					"display_type": "slider", "left_label": "Not", "right_label": "Much",
					"custom_options": { "starting_position": 0, "step_size": 1 },
				},
				"validation": { "type": "integer", "text": "No.", "min": 0, "max": 100, "sum_text": "" },
			})),
			("15", "open_ended", "single", "Your sketches", json!({
				"display_options": { "display_type": "file_upload" },
			})),
			("16", "open_ended", "multi", "Two favorites", json!({
				"answers": { "rows": options(1601, &["First", "Second"]) },
			})),
			("17", "open_ended", "numerical", "Hours a week", json!({
				"answers": { "rows": options(1701, &["At home", "At the studio"]) },
				"validation": { "type": "integer", "text": "No.", "min": null, "max": null, "sum": 10, "sum_text": "" },
			})),
			// its parts are choices, by
			// https://api.surveymonkey.com/v3/docs#api-endpoints--formatting-question-types
			("18", "demographic", "international", "Your address", json!({
				"answers": { "choices": [
					contact("1801", "name", true), contact("1802", "company", false),
					contact("1803", "city", true), contact("1804", "email", true),
				]},
			})),
			("19", "datetime", "both", "When did you start?", json!({
				"answers": { "rows": options(1901, &["At:"]) },
				"validation": { "type": "date_us", "text": "No.", "min": null, "max": null },
			})),
			("20", "datetime", "date_only", "When were you born?", json!({
				"answers": { "rows": options(2001, &[""]) },
				"validation": { "type": "date_intl", "text": "No.", "min": null, "max": null },
			})),
			("21", "single_choice", "menu", "Which class?", json!({
				"answers": { "choices": options(2101, &["Glaze", "Wheel"]) },
			})),
			("22", "single_choice", "vertical", "Which firing?", json!({
				"answers": { "choices": options(2201, &["Gas", "Wood"]), "other": other("2209", true) },
			})),
			("23", "multiple_choice", "vertical", "What have you made?", json!({
				"answers": { "choices": options(2301, &["Bowl", "Mug", "Plate"]), "other": other("2309", false) },
			})),
			("24", "matrix", "rating", "How was it?", json!({
				"display_options": { "display_type": "emoji", "display_subtype": "star" },
				"answers": { "rows": options(2401, &[""]), "choices": stars },
			})),
			("25", "matrix", "ranking", "Order these", json!({
				"answers": { "rows": options(2501, &["Vanilla", "Chocolate", "Strawberry"]), "choices": places },
			})),
			("26", "matrix", "rating", "How satisfied are you?", json!({
				"answers": {
					"rows": options(2601, &["Kilns", "Teaching"]),
					"choices": weighed(2611, &["Poor", "Fine", "Good"]),
				},
			})),
			("27", "matrix", "multi", "When are you free?", json!({
				"answers": {
					"rows": options(2701, &["Weekdays"]),
					"choices": options(2711, &["Morning", "Evening"]),
				},
			})),
			("28", "matrix", "menu", "How do you like it?", json!({
				"answers": {
					"rows": options(2801, &["Chocolate"]),
					"cols": [
						{ "id": "2821", "text": "Texture", "visible": true, "position": 1, "choices": options(2831, &["Smooth", "Chunky"]) },
						{ "id": "2822", "text": "Flavor", "visible": true, "position": 2, "choices": options(2841, &["Light", "Full"]) },
					],
				},
			})),
			("29", "click_map", "single", "Where is it?", json!({})),
			("30", "open_ended", "single", "Taken out", json!({ "visible": false })),
		]
		.into_iter()
		.enumerate()
		.map(|(index, (id, family, subtype, heading, more))| {
			let mut question = json!({
				"id": id, "position": index + 1, "visible": true,
				"family": family, "subtype": subtype,
				"headings": [{ "heading": heading }],
				"href": format!("https://api.surveymonkey.com/v3/surveys/{SURVEY}/pages/1/questions/{id}"),
				"sorting": null, "validation": null, "forced_ranking": false,
				"required": { "text": "Required.", "type": null, "amount": null },
			});
			for (name, value) in more.as_object().unwrap() {
				question[name] = value.clone();
			}
			question
		})
		.collect()
	}

	/// An answer to each question, an id written either way.
	fn answers() -> Json {
		let questions = [
			("11", json!([{ "text": "Sal" }])),
			("12", json!([{ "text": "Quiet." }])),
			("13", json!([{ "text": "sarah@example.com" }])),
			("14", json!([{ "text": "80" }])),
			(
				"15",
				json!([{ "download_url": file("bowl"), "content_type": "image/png" }]),
			),
			(
				"16",
				json!([{ "row_id": "1601", "text": "Celadon" }, { "row_id": "1602", "text": "Shino" }]),
			),
			(
				"17",
				json!([{ "row_id": "1701", "text": "4" }, { "row_id": "1702", "text": "six" }]),
			),
			(
				"18",
				json!([
					{ "row_id": "1801", "text": "Sarah Okafor" },
					// nothing says whether a part is named as a row or a choice
					{ "choice_id": "1803", "text": "Exampleton" },
					{ "row_id": "1804", "text": "sarah@example.com" },
				]),
			),
			(
				"19",
				json!([{ "row_id": "1901", "text": "12/31/2015 11:59 PM" }]),
			),
			("20", json!([{ "row_id": "2001", "text": "11/10/1990" }])),
			("21", json!([{ "choice_id": 2101 }])),
			("22", json!([{ "other_id": "2209", "text": "Raku" }])),
			(
				"23",
				json!([
					{ "choice_id": "2301" }, { "choice_id": "2302" },
					{ "other_id": "2309", "text": "And a tile" },
				]),
			),
			("24", json!([{ "row_id": "2401", "choice_id": "2414" }])),
			(
				"25",
				json!([
					{ "row_id": "2501", "choice_id": "2512" },
					{ "row_id": "2502", "choice_id": "2511" },
					{ "row_id": "2503", "choice_id": "2519" },
				]),
			),
			(
				"26",
				json!([{ "row_id": "2601", "choice_id": "2613" }, { "row_id": "2602", "choice_id": "2611" }]),
			),
			(
				"27",
				json!([{ "row_id": "2701", "choice_id": "2711" }, { "row_id": "2701", "choice_id": "2712" }]),
			),
			(
				"28",
				json!([
					{ "row_id": "2801", "col_id": "2821", "choice_id": "2832" },
					{ "row_id": "2801", "col_id": "2822", "choice_id": "2841" },
				]),
			),
			("29", json!([{ "tag_data": [{ "x": 0.5 }] }])),
			("30", json!([{ "text": "Of a question since taken out" }])),
		]
		.into_iter()
		.map(|(id, answers)| json!({ "id": id, "answers": answers }))
		.collect::<Vec<_>>();
		json!([
			{ "id": "1", "questions": &questions[..5] },
			{ "id": "2", "questions": &questions[5..] },
		])
	}

	/// The one asked about, another, and enough for a second page.
	fn surveys() -> Vec<Json> {
		[
			(SURVEY.to_string(), "Workshop survey".to_string()),
			(OTHER.to_string(), "Another".to_string()),
		]
		.into_iter()
		.chain((0..1_000).map(|index| {
			((200_000_000 + index).to_string(), format!("Survey {index}"))
		}))
		.map(|(id, title)| {
			json!({
				"id": id, "title": title, "nickname": "",
				"href": format!("https://api.surveymonkey.com/v3/surveys/{id}"),
			})
		})
		.collect()
	}

	/// The page asked for, of at most `most`.
	fn page(all: Vec<Json>, params: &RequestParams, most: usize) -> MockAnswer {
		let number = |name: &str, usual: usize| {
			params.get(name).map_or(usual, |text| text.parse().unwrap())
		};
		let (page, per_page) = (number("page", 1), number("per_page", 50));
		if per_page > most {
			return refused(
				400,
				"1003",
				"Bad Request",
				"Invalid URL parameters.",
			);
		}
		let total = all.len();
		let mut links = json!({
			"self": format!("https://api.surveymonkey.com/v3/?page={page}&per_page={per_page}"),
		});
		if page * per_page < total {
			links["next"] = json!(format!(
				"https://api.surveymonkey.com/v3/?page={}&per_page={per_page}",
				page + 1
			));
		}
		ok(json!({
			"data": all.into_iter().skip((page - 1) * per_page).take(per_page).collect::<Vec<_>>(),
			"page": page, "per_page": per_page, "total": total, "links": links,
		}))
	}

	fn bulk(&self, survey: &str, params: &RequestParams) -> MockAnswer {
		let mut held = self.responses.clone();
		held.retain(|held| held["survey_id"] == survey);
		if let Some(status) = params.get("status") {
			held.retain(|held| held["response_status"] == *status);
		}
		let modified =
			|held: &Json| read_time(held["date_modified"].as_str().unwrap());
		if let Some(from) = params.get("start_modified_at") {
			held.retain(|held| modified(held) > read_time(from));
		}
		if params
			.get("sort_by")
			.is_some_and(|by| by == "date_modified")
		{
			held.sort_by_key(modified);
			if params.get("sort_order").is_some_and(|by| by == "DESC") {
				held.reverse();
			}
		}
		Self::page(held, params, 100)
	}

	fn response(&self, survey: &str, id: &str) -> MockAnswer {
		self.responses
			.iter()
			.find(|held| held["id"] == *id && held["survey_id"] == *survey)
			.cloned()
			.map_or_else(not_found, ok)
	}

	fn answer(
		&mut self,
		method: HttpMethod,
		path: &[&str],
		params: &RequestParams,
		body: Json,
	) -> MockAnswer {
		self.asked.push(path[1..].join("/"));
		match (method, &path[1..]) {
			(HttpMethod::Get, ["users", "me"]) => ok(json!({
				"id": "1234", "username": "workshop_team", "first_name": "",
				"last_name": "", "email": "team@example.com",
				"email_verified": true, "language": "en",
			})),
			(HttpMethod::Get, ["surveys"]) => {
				Self::page(Self::surveys(), params, 1_000)
			}
			(_, ["surveys", survey, ..])
				if !Self::surveys()
					.iter()
					.any(|held| held["id"] == *survey) =>
			{
				not_found()
			}
			(HttpMethod::Get, ["surveys", SURVEY, "details"]) => ok(json!({
				"id": SURVEY, "title": "Workshop survey", "nickname": "",
				"language": "en", "custom_variables": { "member": "Member" },
				"pages": [
					{ "id": "1", "title": "", "position": 1, "questions": &self.questions[..6] },
					{ "id": "2", "title": "", "position": 2, "questions": &self.questions[6..] },
				],
			})),
			(HttpMethod::Get, ["surveys", survey, "details"]) => ok(json!({
				"id": survey, "title": "Another", "custom_variables": {},
				"pages": [{ "id": "3", "questions": [] }],
			})),
			(HttpMethod::Get, ["surveys", survey, "responses", "bulk"]) => {
				self.bulk(survey, params)
			}
			// without `details` it takes View Responses, which the app was not
			// given: https://api.surveymonkey.com/v3/docs#scopes
			(HttpMethod::Get, ["surveys", _, "responses", _]) => refused(
				403,
				"1014",
				"Permission Error",
				"Permission has not been granted by the user to make this request.",
			),
			(
				HttpMethod::Get,
				["surveys", survey, "responses", id, "details"],
			) => self.response(survey, id),
			(HttpMethod::Get, ["webhooks"]) => {
				let listed = self.webhooks.iter().map(
					|held| json!({ "id": held["id"], "name": held["name"], "href": "" }),
				);
				Self::page(listed.collect(), params, 1_000)
			}
			(HttpMethod::Post, ["webhooks"]) => {
				// "not allowed to be associated with any other webhooks"
				let url = &body["subscription_url"];
				if self
					.webhooks
					.iter()
					.any(|held| held["subscription_url"] == *url)
				{
					return refused(409, "1026", "Conflict", "Already exists.");
				}
				let mut webhook = body;
				webhook["id"] =
					json!((9_001 + self.webhooks.len()).to_string());
				self.webhooks.push(webhook.clone());
				(StatusCode::new(201), Some(webhook))
			}
			(HttpMethod::Patch, ["webhooks", id]) => {
				let held =
					self.webhooks.iter_mut().find(|held| held["id"] == *id);
				let Some(held) = held else {
					return not_found();
				};
				for (name, value) in body.as_object().unwrap() {
					held[name] = value.clone();
				}
				ok(held.clone())
			}
			(HttpMethod::Delete, ["webhooks", id]) => {
				let before = self.webhooks.len();
				self.webhooks.retain(|held| held["id"] != *id);
				match self.webhooks.len() < before {
					true => (StatusCode::new(204), None),
					false => not_found(),
				}
			}
			_ => not_found(),
		}
	}
}

fn file(name: &str) -> String {
	format!("https://api.surveymonkey.com/v3/files/{name}")
}

impl MockSurveyMonkey {
	fn account(&self) -> MutexGuard<'_, MockAccount> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	fn reply((status, body): MockAnswer) -> Response {
		let body = body.map(|body| body.to_string()).unwrap_or_default();
		Response::from_status_body(status, body, MediaType::Json)
	}

	/// Someone goes back to a response, and changes it.
	fn edit(&self, index: usize) {
		self.account().responses[index]["date_modified"] =
			json!(wire_time(Timestamp::now()));
	}
}

impl VendorMock for MockSurveyMonkey {
	fn install(&self, app: &mut App) { app.add_plugins(SurveyMonkeyPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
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
				serde_json::from_slice(&body).unwrap_or_default(),
			);
			Self::reply(answer).xok()
		})
	}

	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		// a day's calls left, and the seconds until the minute's start again
		let limited = |day: &str, reset: &str| {
			let mut response = Self::reply(refused(
				429,
				"1040",
				"Rate limit reached",
				"Too many requests were made, try again later.",
			));
			for (name, value) in [
				("X-Ratelimit-App-Global-Day-Remaining", day),
				("X-Ratelimit-App-Global-Day-Reset", DAY_RESET),
				("X-Ratelimit-App-Global-Minute-Remaining", "0"),
				("X-Ratelimit-App-Global-Minute-Reset", reset),
			] {
				response.parts.headers.set_raw(name, value);
			}
			response
		};
		match refusal {
			MockRefusal::LapsedToken => refused(
				401,
				"1011",
				"Authorization Error",
				"The authorization token was not valid.",
			),
			MockRefusal::RefusedScope => refused(
				403,
				"1014",
				"Permission Error",
				"Permission has not been granted by the user to make this request.",
			),
			MockRefusal::Forbidden => refused(
				403,
				"1016",
				"Permission Error",
				"The user does not have permission to access this resource.",
			),
			MockRefusal::NotFound => not_found(),
			MockRefusal::QuotaSpent => {
				return limited("0", "30").xsome();
			}
			MockRefusal::Throttled { .. } => {
				return limited("120", "0").xsome();
			}
			MockRefusal::Unavailable => refused(
				503,
				"1051",
				"Internal Server Error",
				"Service unreachable, try again later.",
			),
			// a page's number never lapses
			MockRefusal::CursorExpired => return None,
		}
		.xmap(Self::reply)
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		match event {
			MockEvent::Arrives { .. } => {
				let mut account = self.account();
				let id = id(account.responses.len() + MANY);
				account.submit(id, Timestamp::now());
			}
			MockEvent::Changes { .. } => self.edit(0),
			MockEvent::Vanishes { .. } => {
				self.account().responses.remove(0);
			}
		}
	}
}

mod test {
	use super::*;

	/// The account, and what `product` says of it.
	fn scene(product: &str) -> String {
		format!(
			r#"<SurveyMonkeyAccount bx:ref="studio" name="studio" secret="surveymonkey" hook_secret="surveymonkey_app"/>
			<SurveyMonkey account=$entity:studio {product}/>"#
		)
	}

	fn transport(mock: &MockSurveyMonkey) -> MockTransport {
		MockTransport::new(mock.clone()).with_secret("surveymonkey_app", APP)
	}

	fn form(id: &str) -> FormId { FormId::parse(id).unwrap() }
	fn response(id: &str) -> FormResponseId {
		FormResponseId::parse(id).unwrap()
	}

	/// What [`WHOLE`] answered, as the contract has it.
	fn whole(mock: &MockSurveyMonkey) -> FormResponse {
		let held = mock.account().responses[WHOLE].clone();
		let list = |labels: &[&str]| {
			Value::List(
				labels
					.iter()
					.map(|label| Value::Str((*label).into()))
					.collect(),
			)
		};
		let files = [FormFile {
			source: FormFileSource::Url(Url::parse(file("bowl")).unwrap()),
			name: None,
			media_type: Some(MediaType::Png),
		}];
		let mut answers = Map::default();
		for (question, answer) in [
			("11", Value::from("Sal")),
			("12", "Quiet.".into()),
			("13", "sarah@example.com".into()),
			("14", Value::Float(80.)),
			("15", FormFile::answer(&files).unwrap()),
			("16:1601", "Celadon".into()),
			("16:1602", "Shino".into()),
			("17:1701", Value::Float(4.)),
			// no number, so as it was typed
			("17:1702", "six".into()),
			("18:1801", "Sarah Okafor".into()),
			("18:1803", "Exampleton".into()),
			("18:1804", "sarah@example.com".into()),
			("19:1901", "2015-12-31T23:59".into()),
			("20:2001", "1990-10-11".into()),
			("21", "Glaze".into()),
			("22", "Raku".into()),
			("23", list(&["Bowl", "Mug"])),
			("23:2309", "And a tile".into()),
			("24:2401", Value::Float(4.)),
			("25", list(&["Chocolate", "Vanilla"])),
			("26:2601", "Good".into()),
			("26:2602", "Poor".into()),
			("27:2701", list(&["Morning", "Evening"])),
			("28:2801:2821", "Chunky".into()),
			("28:2801:2822", "Light".into()),
			(
				"29",
				Value::from_serde(&json!([{ "tag_data": [{ "x": 0.5 }] }]))
					.unwrap(),
			),
			("variable:member", "m-19".into()),
		] {
			answers.insert(question, answer);
		}
		FormResponse {
			id: response(&id(WHOLE)),
			form: form(SURVEY),
			submitted: read_time(held["date_modified"].as_str().unwrap()),
			answers,
		}
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_forms() {
		let mock = MockSurveyMonkey::default();
		let ids = FormMockIds {
			form: form(SURVEY),
			title: "Workshop survey".into(),
			questions: [
				("11", FormMockKind::Text),
				("12", FormMockKind::Text),
				("13", FormMockKind::Email),
				("14", FormMockKind::Number),
				("15", FormMockKind::Files),
				("16:1601", FormMockKind::Text),
				("16:1602", FormMockKind::Text),
				("17:1701", FormMockKind::Number),
				("17:1702", FormMockKind::Number),
				("18:1801", FormMockKind::Text),
				("18:1803", FormMockKind::Text),
				("18:1804", FormMockKind::Email),
				("19:1901", FormMockKind::Time),
				("20:2001", FormMockKind::Time),
				("21", FormMockKind::Choice),
				("22", FormMockKind::OpenChoice),
				("23", FormMockKind::Choices),
				("23:2309", FormMockKind::Text),
				("24:2401", FormMockKind::Number),
				("25", FormMockKind::Choices),
				("26:2601", FormMockKind::Choice),
				("26:2602", FormMockKind::Choice),
				("27:2701", FormMockKind::Choices),
				("28:2801:2821", FormMockKind::Choice),
				("28:2801:2822", FormMockKind::Choice),
				("29", FormMockKind::Other),
				("variable:member", FormMockKind::Text),
			]
			.into_iter()
			.map(|(question, kind)| {
				(QuestionId::parse(question).unwrap(), kind)
			})
			.collect(),
			responses: (0..MANY).map(|index| response(&id(index))).collect(),
			whole: whole(&mock),
			files: Some(QuestionId::parse("15").unwrap()),
			other: form(OTHER),
			missing: form("999999999"),
			missing_response: response(&id(MANY * 2)),
		};
		transport(&mock)
			.run(&scene(r#"verbs=["forms"]"#), async move |scene| {
				let forms = scene.handle::<Forms>().await?;
				Forms::run(forms, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn feeds_its_changes() {
		let tag =
			r#"watch=["form-responses"] forms=["105724756", "105724755"]"#;
		transport(&MockSurveyMonkey::default())
			.run(&scene(tag), async move |scene| {
				let feed = scene.feed("form-responses").await?;
				ChangeChecks::new(&scene.mock).feed(&feed).await
			})
			.await
			.unwrap();
	}

	/// What a survey asks is read once for several pages, and again for an
	/// answer to what it did not ask then.
	#[beet::test]
	async fn reads_a_survey_again_for_an_answer_it_does_not_know() {
		let mock = MockSurveyMonkey::default();
		transport(&mock)
			.run(&scene(r#"verbs=["forms"]"#), async move |scene| {
				let forms = scene.handle::<Forms>().await?;
				let reads = || {
					mock.account()
						.asked
						.iter()
						.filter(|path| path.ends_with("55/details"))
						.count()
				};
				let query = || ResponseQuery {
					form: form(SURVEY),
					since: None,
				};
				// 1. one for every page
				let first = forms.responses(query(), None).await?;
				forms.responses(query(), first.next).await?;
				reads().xpect_eq(1);
				// 2. a choice added since, picked by the last
				{
					let mut account = mock.account();
					let mut choice = json!({
						"id": "2103", "text": "Raku", "visible": true, "position": 3,
					});
					choice["quiz_options"] = json!({ "score": 0 });
					let class = account
						.questions
						.iter_mut()
						.find(|question| question["id"] == "21")
						.unwrap();
					class["answers"]["choices"]
						.as_array_mut()
						.unwrap()
						.push(choice);
					account.responses[3]["pages"][0]["questions"] = json!([
						{ "id": "21", "answers": [{ "choice_id": "2103" }] },
					]);
				}
				let found =
					forms.response(form(SURVEY), response(&id(3))).await?;
				found
					.unwrap()
					.answers
					.get("21")?
					.clone()
					.xpect_eq(Value::from("Raku"));
				reads().xpect_eq(2);
				OK
			})
			.await
			.unwrap();
	}

	/// One edited is answered for the time it was, and submitted when it first
	/// was.
	#[beet::test]
	async fn sees_what_is_edited() {
		let mock = MockSurveyMonkey::default();
		let tag =
			r#"verbs=["forms"] watch=["form-responses"] forms=["105724755"]"#;
		transport(&mock)
			.run(&scene(tag), async move |scene| {
				let forms = scene.handle::<Forms>().await?;
				let feed = scene.feed("form-responses").await?;
				let landed = feed.pass().await?.landed;
				let since = Timestamp::now() - Duration::from_secs(60);
				mock.edit(3);
				let query = ResponseQuery {
					form: form(SURVEY),
					since: Some(since),
				};
				let found = forms.responses(query, None).await?.items;
				found.len().xpect_eq(1);
				found[0].id.clone().xpect_eq(response(&id(3)));
				(found[0].submitted < since).xpect_true();
				feed.pass().await?.landed.xpect_eq(landed + 1);
				OK
			})
			.await
			.unwrap();
	}

	/// One partly filled in is no response, by its id either.
	#[beet::test]
	async fn answers_the_finished_alone() {
		transport(&MockSurveyMonkey::default())
			.run(&scene(r#"verbs=["forms"]"#), async move |scene| {
				let forms = scene.handle::<Forms>().await?;
				forms
					.response(form(SURVEY), response(&id(MANY)))
					.await?
					.xpect_none();
				OK
			})
			.await
			.unwrap();
	}

	/// What a question says of itself beyond its kind.
	#[beet::test]
	async fn says_what_is_asked() {
		transport(&MockSurveyMonkey::default())
			.run(&scene(r#"verbs=["forms"]"#), async move |scene| {
				let forms = scene.handle::<Forms>().await?;
				let fields =
					forms.form(form(SURVEY)).await?.unwrap().schema.fields;
				for (key, label, description) in [
					(
						"14",
						"How much do you like it?",
						Some("0 is `Not`. 100 is `Much`."),
					),
					("18:1803", "Your address: City", None),
					(
						"23:2309",
						"What have you made?: Other (please specify)",
						None,
					),
					("24:2401", "How was it?", None),
					(
						"26:2601",
						"How satisfied are you?: Kilns",
						Some("`Poor` is 1, `Fine` is 2, `Good` is 3."),
					),
					(
						"28:2801:2821",
						"How do you like it?: Chocolate: Texture",
						None,
					),
					(
						"29",
						"Where is it?",
						Some("SurveyMonkey's `click_map`, `single`."),
					),
				] {
					let field =
						fields.iter().find(|field| field.key == key).unwrap();
					field.label.as_deref().xpect_eq(Some(label));
					field.description.as_deref().xpect_eq(description);
				}
				OK
			})
			.await
			.unwrap();
	}

	/// What the app would post of a response, by
	/// [its callbacks](https://github.com/SurveyMonkey/public_api_docs/blob/main/includes/_webhooks.md).
	fn delivery(url: Url, id: &str) -> Request {
		let body = json!({
			"name": "beet", "filter_type": "survey", "filter_id": SURVEY,
			"event_type": "response_completed", "event_id": "123456789",
			"object_type": "response", "object_id": id,
			"event_datetime": "2016-01-01T21:56:31.182613+00:00",
			"resources": {
				"respondent_id": id, "recipient_id": "0",
				"collector_id": "50253690", "survey_id": SURVEY,
				"user_id": "1234",
			},
		})
		.to_string();
		let mac = HmacSha1::sign(APP.as_bytes(), body.as_bytes());
		Request::post(url)
			.with_header_raw("Sm-Apikey", "mockClient")
			.with_header_raw(
				SurveyMonkeyHook::HEADER,
				&BASE64_STANDARD.encode(mac),
			)
			.with_body(body)
	}

	/// What is posted lands under the id a poll would give it, so once.
	#[beet::test(timeout_ms = 30_000)]
	async fn takes_its_deliveries() {
		let mock = MockSurveyMonkey::default();
		let tag = r#"watch=["form-responses"] forms=["105724755"]"#;
		transport(&mock)
			.run(&scene(tag), async move |scene| {
				let feed = scene.feed("form-responses").await?;
				let hook = scene.hook().await?;
				hook.register(Url::parse("https://example.com")?).await?;
				let landed = feed.pass().await?.landed;
				mock.happen(MockEvent::Arrives {
					resource: "form-responses".into(),
				});
				let arrived = mock.account().responses.last().unwrap()["id"]
					.as_str()
					.unwrap()
					.to_string();
				let url = hook.url(Url::parse("https://example.com")?);
				ChangeChecks::new(&scene.mock)
					.hook(&hook, MockDeliveries {
						good: delivery(url.clone(), &arrived),
						old: None,
					})
					.await?;
				feed.state().await?.landed.xpect_eq(landed + 1);
				feed.pass().await?.landed.xpect_eq(landed + 1);
				// one gone by the time it is read lands nothing
				let (parts, body) = delivery(url, &id(MANY * 4)).into_parts();
				let body = body.into_bytes().await?;
				hook.deliver(&parts, &body, Timestamp::now()).await?;
				feed.state().await?.landed.xpect_eq(landed + 1);
				OK
			})
			.await
			.unwrap();
	}

	/// One webhook an address, over the surveys watched, another's left alone.
	#[beet::test]
	async fn keeps_one_webhook() {
		let mock = MockSurveyMonkey::default();
		let tag =
			r#"watch=["form-responses"] forms=["105724755", "105724756"]"#;
		transport(&mock)
			.run(&scene(tag), async move |scene| {
				let hook = scene.hook().await?;
				let base = Url::parse("https://example.com")?;
				hook.register(base.clone()).await?;
				mock.account().webhooks[1]["object_ids"] = json!([SURVEY]);
				hook.register(base.clone()).await?;
				let held = mock.account().webhooks.clone();
				held.len().xpect_eq(2);
				held[1]["object_ids"]
					.clone()
					.xpect_eq(json!([SURVEY, OTHER]));
				held[1]["subscription_url"].clone().xpect_eq(json!(
					"https://example.com/changes/hook/surveymonkey"
				));
				for _ in 0..2 {
					hook.hook.unregister(hook.url(base.clone())).await?;
				}
				let left = mock.account().webhooks.clone();
				left.len().xpect_eq(1);
				left[0]["id"].clone().xpect_eq(json!("9000"));
				OK
			})
			.await
			.unwrap();
	}
}
