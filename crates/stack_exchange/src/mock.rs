//! [`MockStackExchange`], a site and an inbox as a user's token reaches them,
//! and the tests run over it.
//!
//! Written from <https://api.stackexchange.com/docs>, each method taking the
//! parameters its page lists and refusing any other.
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

const TOKEN: &str = "example-access-token";
const KEY: &str = "AppRequestKey((";
const SITE: &str = "stackoverflow";
/// The account's number on [`SITE`].
const USER: u64 = 1;
/// How many questions make three pages of a hundred.
const MANY: u64 = 205;
/// A question of the account's own, with answers, comments and a body.
const OWN: u64 = 1;
/// One somebody who is gone asked, which is closed.
const CLOSED: u64 = 2;
/// The answers to [`OWN`].
const ANSWERS: [u64; 2] = [5001, 5002];
/// The comments on [`OWN`] and on the first of [`ANSWERS`].
const COMMENTS: [u64; 2] = [7001, 7002];

/// A clone is the same account.
#[derive(Clone, Default)]
struct MockStackExchange(Arc<Mutex<MockAccount>>);

struct MockAccount {
	questions: Vec<Json>,
	answers: Vec<Json>,
	comments: Vec<Json>,
	inbox: Vec<Json>,
	/// Every `request_id` seen.
	requests: HashSet<SmolStr>,
	/// Every form sent, as it was read.
	forms: Vec<HashMap<SmolStr, SmolStr>>,
	/// The `backoff` the next answer says.
	backoff: Option<u64>,
	/// Whether a post that is made is answered with, as every page says.
	tells_made: bool,
	made: u64,
}

fn now() -> i64 { Timestamp::now().secs() }

/// By the examples of
/// [`shallow_user`](https://api.stackexchange.com/docs/types/shallow-user).
fn user(id: u64) -> Json {
	json!({
		"reputation": 9001,
		"user_id": id,
		"user_type": "registered",
		"accept_rate": 55,
		"profile_image": "https://example.com/picture.png",
		"display_name": format!("Example &amp; User {id}"),
		"link": format!("https://example.stackexchange.com/users/{id}/example-user"),
	})
}

/// By the "typical question" of
/// [`question`](https://api.stackexchange.com/docs/types/question).
fn question(id: u64, owner: Json, title: &str, body: &str) -> Json {
	json!({
		"tags": ["windows", "c#", ".net"],
		"owner": owner,
		"is_answered": false,
		"view_count": 31415,
		"answer_count": 0,
		"score": 1,
		"last_activity_date": 1_300_000_000 + id,
		"creation_date": 1_300_000_000,
		"question_id": id,
		"content_license": "CC BY-SA 4.0",
		"link": format!("https://example.stackexchange.com/questions/{id}/example-title"),
		"title": title,
		"body": body,
	})
}

fn answer(id: u64, question: u64, owner: Json, body: &str) -> Json {
	json!({
		"owner": owner,
		"is_accepted": false,
		"score": 1,
		"last_activity_date": 1_300_000_000 + id,
		"creation_date": 1_300_000_000,
		"answer_id": id,
		"question_id": question,
		"content_license": "CC BY-SA 4.0",
		"body": body,
	})
}

fn comment(id: u64, post: u64, owner: Json, body: &str) -> Json {
	json!({
		"owner": owner,
		"edited": false,
		"score": 0,
		"creation_date": 1_300_000_000 + id,
		"post_id": post,
		"comment_id": id,
		"content_license": "CC BY-SA 4.0",
		"body": body,
	})
}

/// By the "new answer" of
/// [`inbox_item`](https://api.stackexchange.com/docs/types/inbox-item).
fn inbox_item(id: u64, created: i64, is_unread: bool) -> Json {
	json!({
		"site": {
			"site_state": "normal",
			"site_url": "https://example.stackexchange.com",
			"api_site_parameter": "example",
			"name": "Example Site",
		},
		"title": "Example &quot;Title&quot;",
		"link": format!("https://example.stackexchange.com/a/{id}"),
		"item_type": "new_answer",
		"question_id": OWN,
		"answer_id": id,
		"creation_date": created,
		"is_unread": is_unread,
		"body": "an excerpt of the answer &hellip;",
	})
}

impl Default for MockAccount {
	fn default() -> Self {
		let mut questions = (1..=MANY)
			.map(|id| {
				question(id, user(2), &format!("Question {id}"), "<p>Why?</p>")
			})
			.collect::<Vec<_>>();
		let mut own = question(
			OWN,
			user(USER),
			"What does &quot;&amp;amp;&quot; do in C#?",
			"<p>Why is <code>a &lt; b</code>?</p>\n\n<pre><code>let a = 1;\n</code></pre>\n",
		);
		own["answer_count"] = json!(ANSWERS.len());
		questions[OWN as usize - 1] = own;
		// by the types' "non-existent" user and "closed question"
		let closed = &mut questions[CLOSED as usize - 1];
		closed["owner"] = json!({ "user_type": "does_not_exist" });
		closed["closed_date"] = json!(1_300_000_100);
		closed["closed_reason"] = json!("off topic");
		closed["tags"] = json!(["rust"]);
		Self {
			questions,
			answers: vec![
				answer(ANSWERS[0], OWN, user(3), "<p>Because.</p>"),
				answer(ANSWERS[1], OWN, user(4), "<p>It is not.</p>"),
			],
			comments: vec![
				comment(
					COMMENTS[0],
					OWN,
					user(3),
					"Which <a href=\"https://example.com/\" rel=\"nofollow\">version</a>?",
				),
				comment(COMMENTS[1], ANSWERS[0], user(USER), "Thank you"),
			],
			inbox: vec![
				inbox_item(ANSWERS[1], 1_300_005_002, true),
				inbox_item(ANSWERS[0], 1_300_005_001, false),
			],
			requests: default(),
			forms: default(),
			backoff: None,
			tells_made: true,
			made: 10_000,
		}
	}
}

/// An answer, or the id and the words of an error of
/// [error handling](https://api.stackexchange.com/docs/error-handling).
type MockAnswer = Result<Json, (u16, &'static str)>;
type MockParams = HashMap<SmolStr, SmolStr>;

const BAD: u16 = 400;
/// "The write operation was rejected, see error_message".
const REJECTED: u16 = 407;

impl MockAccount {
	fn id(&mut self) -> u64 {
		self.made += 1;
		self.made
	}

	fn number(params: &MockParams, key: &str) -> Option<i64> {
		params.get(key).map(|value| value.parse().unwrap())
	}

	/// A page of `items` as `params` ask, by
	/// [paging](https://api.stackexchange.com/docs/paging) and
	/// [filters](https://api.stackexchange.com/docs/filters).
	fn page(items: Vec<Json>, params: &MockParams) -> MockAnswer {
		let page = Self::number(params, "page").unwrap_or(1);
		let size = Self::number(params, "pagesize").unwrap_or(30);
		if page < 1 {
			return Err((BAD, "page"));
		}
		if !(0..=100).contains(&size) {
			return Err((BAD, "pagesize"));
		}
		let (skipped, size) =
			((page as usize - 1) * size as usize, size as usize);
		let has_more = items.len() > skipped + size;
		let has_body =
			params.get("filter").is_some_and(|name| name == "withbody");
		let items = items
			.into_iter()
			.skip(skipped)
			.take(size)
			.map(|mut item| {
				if !has_body {
					item.as_object_mut().unwrap().remove("body");
				}
				item
			})
			.collect::<Vec<_>>();
		Ok(json!({ "items": items, "has_more": has_more }))
	}

	/// `items` as `sort`, `order` and `min` have them, by
	/// [complex queries](https://api.stackexchange.com/docs/min-max).
	fn sorted(mut items: Vec<Json>, params: &MockParams) -> Vec<Json> {
		let field = match params.get("sort").map(SmolStr::as_str) {
			Some("votes") => "score",
			Some("creation") => "creation_date",
			_ => "last_activity_date",
		};
		if let Some(min) = Self::number(params, "min") {
			items.retain(|item| item[field].as_i64().unwrap() >= min);
		}
		items.sort_by_key(|item| item[field].as_i64());
		if params.get("order").is_none_or(|order| order == "desc") {
			items.reverse();
		}
		items
	}

	fn ids(ids: &str) -> Result<Vec<u64>, (u16, &'static str)> {
		let ids = ids
			.split(';')
			.map(str::parse::<u64>)
			.collect::<Result<Vec<_>, _>>()
			.map_err(|_| (BAD, "ids"))?;
		match ids.len() > 100 {
			true => Err((BAD, "ids")),
			false => Ok(ids),
		}
	}

	/// Those of `items` whose `key` is among `ids`.
	fn of(items: &[Json], key: &str, ids: &[u64]) -> Vec<Json> {
		items
			.iter()
			.filter(|item| ids.contains(&item[key].as_u64().unwrap()))
			.cloned()
			.collect()
	}

	/// Questions and answers as [`post`](https://api.stackexchange.com/docs/types/post).
	fn posts(&self) -> Vec<Json> {
		let post = |item: &Json, kind: &str, key: &str| {
			let id = &item[key];
			json!({
				"post_id": id,
				"post_type": kind,
				"link": format!("https://example.stackexchange.com/{}/{id}", &kind[..1]),
				"score": item["score"],
				"owner": item["owner"],
				"creation_date": item["creation_date"],
				"last_activity_date": item["last_activity_date"],
				"body": item["body"],
			})
		};
		self.questions
			.iter()
			.map(|item| post(item, "question", "question_id"))
			.chain(
				self.answers
					.iter()
					.map(|item| post(item, "answer", "answer_id")),
			)
			.collect()
	}

	/// The parameters each method's page lists beside those every method takes,
	/// `None` for a method there is not.
	fn allowed(
		method: HttpMethod,
		path: &[&str],
	) -> Option<&'static [&'static str]> {
		const SORTED: &[&str] = &["page", "pagesize", "order", "min", "sort"];
		let allowed: &'static [&'static str] = match (method, path) {
			(HttpMethod::Get, ["search", "advanced"]) => &[
				"page",
				"pagesize",
				"order",
				"min",
				"sort",
				"q",
				"accepted",
				"tagged",
				"nottagged",
			],
			(HttpMethod::Get, ["questions"]) => {
				&["page", "pagesize", "order", "min", "sort", "tagged"]
			}
			(
				HttpMethod::Get,
				["questions" | "answers" | "comments" | "posts", _]
				| ["questions", _, "answers"]
				| ["posts", _, "comments"]
				| ["me", "posts"],
			) => SORTED,
			(HttpMethod::Get, ["me", "associated"] | ["inbox"]) => {
				&["page", "pagesize"]
			}
			(HttpMethod::Get, ["inbox", "unread"]) => {
				&["page", "pagesize", "since"]
			}
			(HttpMethod::Post, ["questions", "add"]) => {
				&["title", "body", "tags", "preview"]
			}
			(
				HttpMethod::Post,
				["questions", _, "answers", "add"]
				| ["posts", _, "comments", "add"],
			) => &["body", "preview"],
			(
				HttpMethod::Post,
				["answers", _, "accept"]
				| ["questions" | "answers" | "comments", _, "delete"],
			) => &["preview"],
			_ => return None,
		};
		allowed.xsome()
	}

	fn answer(
		&mut self,
		method: HttpMethod,
		path: &[&str],
		params: &MockParams,
	) -> MockAnswer {
		// 1. what every request has to say
		let allowed = Self::allowed(method, path).ok_or((404, "no method"))?;
		let is_network = matches!(path, ["inbox", ..] | ["me", "associated"]);
		if params.get("key").is_none_or(|key| key != KEY) {
			return Err((405, "`key` is required"));
		}
		match params.get("site") {
			Some(site) if !is_network && site == SITE => {}
			None if is_network => {}
			_ => return Err((BAD, "site")),
		}
		if params.keys().any(|name| {
			!["key", "site", "filter", "request_id"].contains(&name.as_str())
				&& !allowed.contains(&name.as_str())
		}) {
			return Err((BAD, "a parameter no page lists"));
		}
		// "at least five minutes"
		if let Some(id) = params.get("request_id")
			&& !self.requests.insert(id.clone())
		{
			return Err((409, "duplicate request"));
		}
		if method == HttpMethod::Post {
			// what a method that writes does unasked is said nowhere
			if params
				.get("preview")
				.is_none_or(|preview| preview != "false")
			{
				return Err((BAD, "preview"));
			}
			return self.write(path, params);
		}

		// 2. what is read
		let has_tag = |question: &Json, tag: &str| {
			question["tags"]
				.as_array()
				.unwrap()
				.iter()
				.any(|held| held == tag)
		};
		let items = match path {
			["me", "associated"] => {
				vec![json!({ "account_id": 4242, "user_id": USER })]
			}
			["search", "advanced"] => {
				let sort = params.get("sort").map(SmolStr::as_str);
				// `relevance` is of words
				if sort == Some("relevance") && !params.contains_key("q") {
					return Err((BAD, "sort"));
				}
				let mut found = self.questions.clone();
				if let Some(words) = params.get("q") {
					found.retain(|item| {
						item["title"].as_str().unwrap().contains(words.as_str())
					});
				}
				// "at least one of which"
				if let Some(tags) = params.get("tagged") {
					found.retain(|item| {
						tags.split(';').any(|tag| has_tag(item, tag))
					});
				}
				if let Some(tags) = params.get("nottagged") {
					found.retain(|item| {
						!tags.split(';').any(|tag| has_tag(item, tag))
					});
				}
				match params.get("accepted").map(SmolStr::as_str) {
					None => {}
					Some("True") => found.retain(|item| {
						item.get("accepted_answer_id").is_some()
					}),
					Some("False") => found.retain(|item| {
						item.get("accepted_answer_id").is_none()
					}),
					Some(_) => return Err((BAD, "accepted")),
				}
				Self::sorted(found, params)
			}
			["questions"] => {
				let mut found = self.questions.clone();
				// "a question must have all of them"
				if let Some(tags) = params.get("tagged") {
					if tags.split(';').count() > 5 {
						// "will always return zero results"
						return Self::page(Vec::new(), params);
					}
					found.retain(|item| {
						tags.split(';').all(|tag| has_tag(item, tag))
					});
				}
				Self::sorted(found, params)
			}
			["questions", ids] => {
				Self::of(&self.questions, "question_id", &Self::ids(ids)?)
			}
			["answers", ids] => {
				Self::of(&self.answers, "answer_id", &Self::ids(ids)?)
			}
			["comments", ids] => {
				Self::of(&self.comments, "comment_id", &Self::ids(ids)?)
			}
			["posts", ids] => {
				Self::of(&self.posts(), "post_id", &Self::ids(ids)?)
			}
			["questions", ids, "answers"] => Self::sorted(
				Self::of(&self.answers, "question_id", &Self::ids(ids)?),
				params,
			),
			["posts", ids, "comments"] => Self::sorted(
				Self::of(&self.comments, "post_id", &Self::ids(ids)?),
				params,
			),
			["me", "posts"] => {
				let mut own = self.posts();
				own.retain(|post| post["owner"]["user_id"] == USER);
				Self::sorted(own, params)
			}
			["inbox"] => self.inbox.clone(),
			["inbox", "unread"] => {
				let since = Self::number(params, "since").unwrap_or_default();
				let mut items = self.inbox.clone();
				items.retain(|item| {
					item["is_unread"] == true
						&& item["creation_date"].as_i64().unwrap() >= since
				});
				items
			}
			_ => return Err((404, "no method")),
		};
		Self::page(items, params)
	}

	/// What a method made, or nothing where none is told.
	fn told(&self, item: Json, params: &MockParams) -> MockAnswer {
		match self.tells_made {
			true => Self::page(vec![item], params),
			false => Self::page(Vec::new(), params),
		}
	}

	fn write(&mut self, path: &[&str], params: &MockParams) -> MockAnswer {
		self.forms.push(params.clone());
		let body = params
			.get("body")
			.map(|body| format!("<p>{}</p>", PostHtml::escape(body)))
			.unwrap_or_default();
		let number = |id: &str| id.parse::<u64>().map_err(|_| (BAD, "id"));
		let time = now();
		match path {
			["questions", "add"] => {
				let title = params.get("title").ok_or((BAD, "title"))?;
				let tags = params
					.get("tags")
					.filter(|tags| !tags.is_empty())
					.ok_or((BAD, "tags"))?;
				if body.len() < 20 {
					// "any low quality checks that are triggered cause the
					// write request to fail"
					return Err((REJECTED, "Your post is mostly code"));
				}
				let id = self.id();
				let mut made =
					question(id, user(USER), &PostHtml::escape(title), &body);
				made["tags"] = tags.split(';').collect();
				made["creation_date"] = json!(time);
				made["last_activity_date"] = json!(time);
				self.questions.push(made.clone());
				self.told(made, params)
			}
			["questions", id, "answers", "add"] => {
				let question = number(id)?;
				let held = self
					.questions
					.iter_mut()
					.find(|held| held["question_id"] == question)
					.ok_or((REJECTED, "no question"))?;
				if held.get("closed_date").is_some() {
					return Err((REJECTED, "This question is closed"));
				}
				held["last_activity_date"] = json!(time);
				let id = self.id();
				let mut made = answer(id, question, user(USER), &body);
				made["creation_date"] = json!(time);
				made["last_activity_date"] = json!(time);
				self.answers.push(made.clone());
				self.told(made, params)
			}
			["posts", id, "comments", "add"] => {
				let post = number(id)?;
				if !self.posts().iter().any(|held| held["post_id"] == post) {
					return Err((REJECTED, "no post"));
				}
				let id = self.id();
				let mut made = comment(id, post, user(USER), &body);
				made["creation_date"] = json!(time);
				self.comments.push(made.clone());
				self.told(made, params)
			}
			["answers", id, "accept"] => {
				let id = number(id)?;
				let answer = self
					.answers
					.iter_mut()
					.find(|held| held["answer_id"] == id)
					.ok_or((REJECTED, "no answer"))?;
				let question = self
					.questions
					.iter_mut()
					.find(|held| held["question_id"] == answer["question_id"])
					.unwrap();
				// "only on answers to questions owned by the access_token's
				// user, and only if no other answer is accepted"
				if question["owner"]["user_id"] != USER {
					return Err((REJECTED, "not your question"));
				}
				if question.get("accepted_answer_id").is_some() {
					return Err((REJECTED, "an answer is accepted"));
				}
				question["accepted_answer_id"] = json!(id);
				answer["is_accepted"] = json!(true);
				let answer = answer.clone();
				self.told(answer, params)
			}
			[kind, id, "delete"] => {
				let id = number(id)?;
				let (items, key) = match *kind {
					"questions" => (&mut self.questions, "question_id"),
					"answers" => (&mut self.answers, "answer_id"),
					_ => (&mut self.comments, "comment_id"),
				};
				let index = items
					.iter()
					.position(|held| {
						held[key] == id && held["owner"]["user_id"] == USER
					})
					.ok_or((REJECTED, "You may not delete this"))?;
				items.remove(index);
				// "in practice, this method will never return an object"
				Self::page(Vec::new(), params)
			}
			_ => Err((404, "no method")),
		}
	}
}

impl MockStackExchange {
	fn account(&self) -> MutexGuard<'_, MockAccount> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	/// By the [wrapper](https://api.stackexchange.com/docs/wrapper), an error's
	/// status being `400` whatever it is.
	fn response(answer: MockAnswer, backoff: Option<u64>) -> Response {
		let (status, mut body) = match answer {
			Ok(body) => (StatusCode::OK, body),
			Err((id, message)) => (
				StatusCode::BAD_REQUEST,
				json!({
					"error_id": id,
					"error_message": message,
					"error_name": match id {
						400 => "bad_parameter",
						401 => "access_token_required",
						402 => "invalid_access_token",
						403 => "access_denied",
						404 => "no_method",
						405 => "key_required",
						407 => "write_failed",
						409 => "duplicate_request",
						502 => "throttle_violation",
						_ => "temporarily_unavailable",
					},
				}),
			),
		};
		body["quota_max"] = json!(10_000);
		body["quota_remaining"] = json!(match status {
			StatusCode::OK => 9_999,
			_ => 9_000,
		});
		if let Some(backoff) = backoff {
			body["backoff"] = json!(backoff);
		}
		Response::from_status_body(status, body.to_string(), MediaType::Json)
	}
}

impl VendorMock for MockStackExchange {
	fn install(&self, app: &mut App) { app.add_plugins(StackExchangePlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let header = |name: &str| parts.headers.first_raw(name);
			// 1. whose it is, by a header alone
			if header("authorization")
				!= Some(format!("Bearer {TOKEN}")).as_deref()
			{
				let refused = Err((401, "an access token is required"));
				return Self::response(refused, None).xok();
			}
			// 2. its parameters, as a form where it writes
			let method = *parts.method();
			let params = match method {
				HttpMethod::Post => {
					if header("content-type")
						!= Some("application/x-www-form-urlencoded")
					{
						bevybail!("a write that is no form");
					}
					let form = body.into_bytes().await?;
					let form = String::from_utf8(form.to_vec())?;
					Url::parse(format!("form?{form}"))?.params().clone()
				}
				_ => parts.url().params().clone(),
			};
			let params = params
				.iter()
				.map(|entry| {
					let value = params.last(&entry.key).unwrap();
					let ParamInput::Text(value) = value else {
						panic!("a parameter is a text");
					};
					(entry.key.clone(), value.clone())
				})
				.collect::<MockParams>();
			let path = parts
				.path()
				.iter()
				.map(SmolStr::as_str)
				.filter(|segment| !segment.is_empty())
				.collect::<Vec<_>>();
			let ["2.3", path @ ..] = path.as_slice() else {
				bevybail!("it names no version of the API");
			};
			let mut account = this.account();
			let answer = account.answer(method, path, &params);
			let backoff = account.backoff.take();
			Self::response(answer, backoff).xok()
		})
	}

	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		let (id, message, backoff) = match refusal {
			MockRefusal::LapsedToken => {
				(402, "`access_token` is expired", None)
			}
			MockRefusal::RefusedScope => {
				(403, "`read_inbox` scope is required", None)
			}
			MockRefusal::Forbidden => (REJECTED, "You may not", None),
			MockRefusal::Throttled { wait } => {
				(502, "too many requests", Some(wait.as_secs()))
			}
			MockRefusal::Unavailable => (503, "temporarily unavailable", None),
			// one of no such id is no error, a day's quota is a throttle, and
			// a listing by time has no cursor to lapse
			MockRefusal::NotFound
			| MockRefusal::QuotaSpent
			| MockRefusal::CursorExpired => return None,
		};
		Self::response(Err((id, message)), backoff).xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut account = self.account();
		let id = account.id();
		match event {
			MockEvent::Arrives { resource } if resource == "inbox" => {
				account.inbox.insert(0, inbox_item(id, now(), true));
			}
			MockEvent::Arrives { .. } => {
				let mut made =
					question(id, user(2), "Newcomer", "<p>What is this?</p>");
				made["last_activity_date"] = json!(now());
				account.questions.push(made);
			}
			MockEvent::Changes { .. } => {
				account.questions[2]["last_activity_date"] = json!(now());
			}
			MockEvent::Vanishes { .. } => {
				account.questions.remove(3);
			}
		}
	}
}

mod test {
	use super::*;

	/// The account, and what `product` says of the site.
	fn scene(product: &str) -> String {
		format!(
			r#"<StackExchangeAccount bx:ref="stack" name="workshop" key="{KEY}" secret="stack"/>
			<StackExchange account=$entity:stack site="{SITE}" {product}/>"#
		)
	}

	async fn run<Fut>(
		mock: &MockStackExchange,
		product: &str,
		test: impl 'static + FnOnce(MockScene) -> Fut,
	) -> Result
	where
		Fut: 'static + Future<Output = Result>,
	{
		MockTransport::new(mock.clone())
			.with_secret("stack", TOKEN)
			.run(&scene(product), test)
			.await
	}

	const VERBS: &str = r#"verbs=["stack_exchange"]"#;

	fn failure(err: &BevyError) -> ApiFailure {
		err.downcast_ref::<ApiError>().unwrap().failure.clone()
	}

	async fn receipts(scene: &MockScene) -> Result<CallReceipts> {
		CallReceipts::new(scene.tables().await?, StackExchange::ID, "workshop")
			.xok()
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn reads() {
		run(&default(), VERBS, async move |scene| {
			let client = scene.own::<StackExchangeClient>().await?;
			let checks = ContractChecks::new(&scene.mock);
			let search = StackExchangeSearch {
				tags: vec!["c#".into(), "rust".into()],
				..default()
			};
			let ask = |page: Option<PageCursor>| -> Reply<Paged<_>> {
				let (client, search) = (client.clone(), search.clone());
				Box::pin(
					async move { client.search(&search, page.as_ref()).await },
				)
			};
			let found = checks.pages("search", &ask).await?;
			found.len().xpect_eq(MANY as usize);
			// the latest first, words being what relevance is of
			found[0].id.xpect_eq(MANY);
			found[0].body.xpect_none();
			checks.read("search", || ask(None)).await?;
			checks
				.read("question", || {
					let client = client.clone();
					Box::pin(async move { client.thread(OWN).await })
				})
				.await?;
			checks
				.read("posts", || {
					let client = client.clone();
					Box::pin(async move { client.posts(None).await })
				})
				.await?;
			checks
				.read("inbox", || {
					let client = client.clone();
					Box::pin(
						async move { client.inbox(false, None, None).await },
					)
				})
				.await
		})
		.await
		.unwrap();
	}

	#[beet::test]
	async fn searches_as_asked() {
		run(&default(), VERBS, async move |scene| {
			let client = scene.own::<StackExchangeClient>().await?;
			let search = async |search: StackExchangeSearch| {
				client
					.search(&search, None)
					.await?
					.items
					.iter()
					.map(|question| question.id)
					.collect::<Vec<_>>()
					.xok::<BevyError>()
			};
			search(StackExchangeSearch {
				text: Some("Question 17".into()),
				order: StackExchangeOrder::Creation,
				..default()
			})
			.await?
			.len()
			// it, and each from 170 to 179
			.xpect_eq(11);
			search(StackExchangeSearch {
				tags: vec!["rust".into()],
				is_accepted: Some(false),
				..default()
			})
			.await?
			.xpect_eq(vec![CLOSED]);
			search(StackExchangeSearch {
				tags: vec!["rust".into()],
				is_accepted: Some(true),
				..default()
			})
			.await?
			.xpect_empty();
			search(StackExchangeSearch {
				tags: vec!["rust".into(), "c#".into()],
				without: vec!["windows".into()],
				..default()
			})
			.await?
			.xpect_eq(vec![CLOSED]);
			// nothing to look for, and no page of a listing
			let calls = scene.mock.calls().len();
			search(default())
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("words or a tag");
			client
				.posts(Some(&PageCursor::new("next")))
				.await
				.xpect_err();
			scene.mock.calls().len().xpect_eq(calls);
			StackExchangeOrder::parse("newest")
				.unwrap_err()
				.to_string()
				.xpect_contains("`creation`");
			OK
		})
		.await
		.unwrap();
	}

	#[beet::test]
	async fn reads_a_question_whole() {
		let mock = MockStackExchange::default();
		let account = mock.clone();
		run(&mock, VERBS, async move |scene| {
			let client = scene.own::<StackExchangeClient>().await?;
			let thread = client.thread(OWN).await?;
			thread
				.question
				.title
				.as_str()
				.xpect_eq("What does \"&amp;\" do in C#?");
			thread
				.question
				.body
				.as_deref()
				.unwrap()
				.xpect_eq("Why is `a < b`?\n```\nlet a = 1;\n```");
			let author = thread.question.author.unwrap();
			author.id.xpect_eq(Some(USER));
			author.name.as_deref().xpect_eq(Some("Example & User 1"));
			// of the same score, in no order promised
			thread.answers.len().xpect_eq(2);
			let answer = thread
				.answers
				.iter()
				.find(|answer| answer.id == ANSWERS[0])
				.unwrap();
			answer.url.to_string().xpect_eq(
				"https://example.stackexchange.com/questions/1/example-title/5001#5001",
			);
			answer.body.as_deref().xpect_eq(Some("Because."));
			answer.license.as_deref().xpect_eq(Some("CC BY-SA 4.0"));
			// the oldest first, on the question and on an answer
			thread
				.comments
				.iter()
				.map(|comment| (comment.id, comment.post))
				.collect::<Vec<_>>()
				.xpect_eq(vec![(COMMENTS[0], OWN), (COMMENTS[1], ANSWERS[0])]);
			thread.comments[0]
				.body
				.as_deref()
				.xpect_eq(Some("Which [version](https://example.com/)?"));
			thread.is_partial.xpect_false();

			// whoever asked it is gone
			let closed = client.thread(CLOSED).await?.question;
			closed.closed.as_deref().xpect_eq(Some("off topic"));
			let author = closed.author.unwrap();
			(author.id, author.name).xpect_eq((None, None));

			// one nobody has is answered by nothing, which is no error of theirs
			client
				.thread(999)
				.await
				.unwrap_err()
				.xmap(|err| failure(&err).kind)
				.xpect_eq(ApiFailureKind::NotFound);

			// a page of answers and no more, the last of whose comments are not
			// asked for, and then more than a page
			for (more, is_whole) in [(97, true), (98, false), (150, false)] {
				{
					let mut account = account.account();
					account.answers.truncate(ANSWERS.len());
					account.answers.extend((0..more).map(|id| {
						super::answer(8_000 + id, OWN, user(3), "<p>x</p>")
					}));
				}
				let thread = client.thread(OWN).await?;
				let count = ANSWERS.len() + more as usize;
				thread.answers.len().xpect_eq(count.min(100));
				thread.is_partial.xpect_eq(!is_whole);
			}
			OK
		})
		.await
		.unwrap();
	}

	#[beet::test]
	async fn reads_the_accounts_own() {
		run(&default(), VERBS, async move |scene| {
			let client = scene.own::<StackExchangeClient>().await?;
			let posts = client.posts(None).await?;
			posts.next.xpect_none();
			posts.items.len().xpect_eq(1);
			posts.items[0].kind.as_str().xpect_eq("question");
			client
				.inbox(false, None, None)
				.await?
				.items
				.len()
				.xpect_eq(2);
			let items = client.inbox(true, None, None).await?.items;
			items.len().xpect_eq(1);
			let item = &items[0];
			item.site.as_deref().xpect_eq(Some("example"));
			item.title.as_str().xpect_eq("Example \"Title\"");
			item.excerpt
				.as_deref()
				.xpect_eq(Some("an excerpt of the answer …"));
			item.answer.xpect_eq(Some(ANSWERS[1]));
			item.is_unread.xpect_true();
			OK
		})
		.await
		.unwrap();
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn asks_once() {
		run(&default(), VERBS, async move |scene| {
			let client = scene.own::<StackExchangeClient>().await?;
			let receipts = receipts(&scene).await?;
			let title = |act: usize| format!("How does <act {act}> work?");
			ContractChecks::new(&scene.mock)
				.act(
					"ask",
					false,
					|act, token| {
						client.ask(
							&receipts,
							title(act),
							"With what **is** there & more".into(),
							vec!["rust".into(), "bevy".into()],
							token,
						)
					},
					|act| {
						let client = client.clone();
						Box::pin(async move {
							let search = StackExchangeSearch {
								tags: vec!["bevy".into()],
								..default()
							};
							client
								.search(&search, None)
								.await?
								.items
								.iter()
								.filter(|question| question.title == title(act))
								.count()
								.xok()
						})
					},
				)
				.await
		})
		.await
		.unwrap();
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn answers_once() {
		run(&default(), VERBS, async move |scene| {
			let client = scene.own::<StackExchangeClient>().await?;
			let receipts = receipts(&scene).await?;
			let text = |act: usize| format!("Answer {act}");
			ContractChecks::new(&scene.mock)
				.act(
					"answer",
					false,
					|act, token| client.reply(&receipts, 3, text(act), token),
					|act| {
						let client = client.clone();
						Box::pin(async move {
							client
								.thread(3)
								.await?
								.answers
								.iter()
								.filter(|answer| answer.body == Some(text(act)))
								.count()
								.xok()
						})
					},
				)
				.await?;
			// what a site refuses is said in its own words
			let err = client
				.reply(&receipts, CLOSED, "No".into(), CallToken::mint())
				.await
				.unwrap_err();
			failure(&err).kind.xpect_eq(ApiFailureKind::Forbidden);
			err.to_string().xpect_contains("This question is closed");
			OK
		})
		.await
		.unwrap();
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn comments_once() {
		run(&default(), VERBS, async move |scene| {
			let client = scene.own::<StackExchangeClient>().await?;
			let receipts = receipts(&scene).await?;
			let text = |act: usize| format!("Comment {act}");
			ContractChecks::new(&scene.mock)
				.act(
					"comment",
					false,
					|act, token| {
						client.comment_on(
							&receipts,
							ANSWERS[1],
							text(act),
							token,
						)
					},
					|act| {
						let client = client.clone();
						Box::pin(async move {
							client
								.thread(OWN)
								.await?
								.comments
								.iter()
								.filter(|comment| {
									comment.post == ANSWERS[1]
										&& comment.body == Some(text(act))
								})
								.count()
								.xok()
						})
					},
				)
				.await
		})
		.await
		.unwrap();
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn accepts() {
		let mock = MockStackExchange::default();
		let account = mock.clone();
		run(&mock, VERBS, async move |scene| {
			let client = scene.own::<StackExchangeClient>().await?;
			ContractChecks::new(&scene.mock)
				.settles(
					"accept",
					|_| {
						let account = account.clone();
						Box::pin(async move {
							// as if none ever was
							let mut account = account.account();
							account.questions[OWN as usize - 1]
								.as_object_mut()
								.unwrap()
								.remove("accepted_answer_id");
							account.answers[0]["is_accepted"] = json!(false);
							OK
						})
					},
					|_| {
						let client = client.clone();
						Box::pin(async move {
							let answer = client.accept(ANSWERS[0]).await?;
							answer.is_accepted.xpect_true();
							OK
						})
					},
					|_| {
						let client = client.clone();
						Box::pin(async move {
							client.answer(ANSWERS[0]).await?.1.is_accepted.xok()
						})
					},
				)
				.await?;
			// a reply lost after it was done is read back, not called unknown
			{
				let mut account = account.account();
				account.questions[OWN as usize - 1]
					.as_object_mut()
					.unwrap()
					.remove("accepted_answer_id");
				account.answers[0]["is_accepted"] = json!(false);
			}
			// after the answer and its question are read
			scene.mock.fail_after(2, MockFault::LoseReply);
			client.accept(ANSWERS[0]).await?.is_accepted.xpect_true();
			// what is so already is not asked for again
			let forms = account.account().forms.len();
			client.accept(ANSWERS[0]).await?;
			account.account().forms.len().xpect_eq(forms);
			// another is the site's to refuse
			client
				.accept(ANSWERS[1])
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("an answer is accepted");
			OK
		})
		.await
		.unwrap();
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn removes_its_own() {
		let mock = MockStackExchange::default();
		let account = mock.clone();
		run(&mock, VERBS, async move |scene| {
			let client = scene.own::<StackExchangeClient>().await?;
			for kind in [
				StackExchangeKind::Question,
				StackExchangeKind::Answer,
				StackExchangeKind::Comment,
			] {
				let id = |act: usize| 20_000 + act as u64;
				let account = account.clone();
				ContractChecks::new(&scene.mock)
					.settles(
						kind.as_str(),
						|act| {
							let account = account.clone();
							Box::pin(async move {
								let mut account = account.account();
								let own = user(USER);
								match kind {
									StackExchangeKind::Question => account
										.questions
										.push(question(id(act), own, "x", "x")),
									StackExchangeKind::Answer => account
										.answers
										.push(answer(id(act), OWN, own, "x")),
									StackExchangeKind::Comment => account
										.comments
										.push(comment(id(act), OWN, own, "x")),
								}
								OK
							})
						},
						|act| {
							let client = client.clone();
							Box::pin(async move {
								client.remove(kind, id(act)).await
							})
						},
						|act| {
							let client = client.clone();
							Box::pin(async move {
								match kind {
									StackExchangeKind::Question => {
										client.question(id(act)).await.map(drop)
									}
									StackExchangeKind::Answer => {
										client.answer(id(act)).await.map(drop)
									}
									StackExchangeKind::Comment => {
										client.comment(id(act)).await.map(drop)
									}
								}
								.is_err()
								.xok()
							})
						},
					)
					.await?;
			}
			scene.mock.fail_next(MockFault::LoseReply);
			client
				.remove(StackExchangeKind::Comment, COMMENTS[1])
				.await?;
			// somebody else's stays
			client
				.remove(StackExchangeKind::Answer, ANSWERS[0])
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("You may not delete this");
			StackExchangeKind::parse("post").xpect_err();
			OK
		})
		.await
		.unwrap();
	}

	/// What is sent, and what is said where nothing is told of what was made.
	#[beet::test]
	async fn sends_as_documented() {
		let mock = MockStackExchange::default();
		let account = mock.clone();
		run(&mock, VERBS, async move |scene| {
			let client = scene.own::<StackExchangeClient>().await?;
			let receipts = receipts(&scene).await?;
			let ask = |text: &str| {
				client.ask(
					&receipts,
					"A & B = C;".into(),
					text.into(),
					vec!["c#".into(), "f#".into()],
					CallToken::mint(),
				)
			};
			let made = ask("Is it + or 100% *so*?\n\n\tcode").await?;
			made.title.as_str().xpect_eq("A & B = C;");
			{
				let account = account.account();
				let form = &account.forms[0];
				form["title"].as_str().xpect_eq("A & B = C;");
				form["body"]
					.as_str()
					.xpect_eq("Is it + or 100% *so*?\n\n\tcode");
				form["tags"].as_str().xpect_eq("c#;f#");
			}
			// one the site was not up to take is sent again
			let unavailable = MockFault::Refuse(MockRefusal::Unavailable);
			scene.mock.fail_next(unavailable);
			ask("Is this one asked again, and once?").await?;
			account.account().forms.len().xpect_eq(2);
			ask("Short")
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("Your post is mostly code");
			account.account().tells_made = false;
			let err = ask("Is this one told of at all?").await.unwrap_err();
			failure(&err).kind.xpect_eq(ApiFailureKind::OutcomeUnknown);
			err.to_string().xpect_contains("stack_exchange/posts");
			OK
		})
		.await
		.unwrap();
	}

	/// "It must wait that many seconds before hitting the same method again".
	#[beet::test(timeout_ms = 30_000)]
	async fn waits_as_it_is_told() {
		let mock = MockStackExchange::default();
		let account = mock.clone();
		run(&mock, VERBS, async move |scene| {
			let client = scene.own::<StackExchangeClient>().await?;
			account.account().backoff = Some(1);
			client.posts(None).await?;
			let start = Instant::now();
			// another method may be asked at once
			client.question(OWN).await?;
			start.elapsed().xpect_less_than(Duration::from_millis(500));
			client.posts(None).await?;
			(start.elapsed() >= Duration::from_millis(800)).xpect_true();
			// longer than a caller is held is an error that says until when
			account.account().backoff = Some(600);
			client.posts(None).await?;
			let calls = scene.mock.calls().len();
			let failure = failure(&client.posts(None).await.unwrap_err());
			failure.kind.xpect_eq(ApiFailureKind::Throttled);
			(failure.retry_at.unwrap().secs() - now() > 590).xpect_true();
			scene.mock.calls().len().xpect_eq(calls);
			OK
		})
		.await
		.unwrap();
	}

	/// Whoever consents is told what, and to what.
	#[beet::test]
	async fn shows_what_it_would_do() {
		run(&default(), VERBS, async move |scene| {
			let tag = scene
				.world()
				.with_state::<Query<Entity, With<StackExchangeClient>>, _>(
					|query| query.iter().next(),
				)
				.await
				.unwrap();
			let tag = scene.world().entity(tag);
			let own = "`What does \"&amp;\" do in C#?`";
			let mut shown = Vec::new();
			shown.push(
				tag.call_detached(
					StackExchangeAsk::describe.into_action(),
					Request::post(
						"ask?title=Why&text=Because%3F&tag=rust&tag:=%5B%22bevy%22%5D",
					),
				)
				.await?,
			);
			shown.push(
				tag.call_detached(
					StackExchangeReply::describe.into_action(),
					Request::post("answer?question:=1&text:=%22So%22"),
				)
				.await?,
			);
			shown.push(
				tag.call_detached(
					StackExchangeCreateComment::describe.into_action(),
					Request::post("comment?post=5001&text=Hm"),
				)
				.await?,
			);
			shown.push(
				tag.call_detached(
					StackExchangeAccept::describe.into_action(),
					Request::post("accept?answer=5001"),
				)
				.await?,
			);
			for (kind, id) in
				[("question", 1), ("answer", 5001), ("comment", 7002)]
			{
				shown.push(
					tag.call_detached(
						StackExchangeRemove::describe.into_action(),
						Request::post(format!("remove?kind={kind}&id={id}")),
					)
					.await?,
				);
			}
			shown.xpect_eq(vec![
				"ask everybody on stackoverflow, tagged rust, bevy: `Why`\n\nBecause?"
					.into(),
				format!("answer {own} on stackoverflow\n\nSo"),
				"comment on the answer https://example.stackexchange.com/a/5001\n\nHm"
					.into(),
				format!(
					"accept the answer 5001 of Example & User 3 to {own} on stackoverflow"
				),
				format!("delete the question {own} on stackoverflow, for good"),
				format!("delete the answer 5001 to {own} on stackoverflow, for good"),
				"delete the comment `Thank you` on stackoverflow, for good".into(),
			]);
			OK
		})
		.await
		.unwrap();
	}

	const WATCHED: &str = r#"tags=["c#;.net"] watch=["questions", "inbox"]"#;

	#[beet::test(timeout_ms = 30_000)]
	async fn feeds_its_questions() {
		run(&default(), WATCHED, async move |scene| {
			let feed = scene.feed("questions").await?;
			ChangeChecks::new(&scene.mock).feed(&feed).await
		})
		.await
		.unwrap();
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn feeds_its_inbox() {
		run(&default(), WATCHED, async move |scene| {
			let feed = scene.feed("inbox").await?;
			ChangeChecks::new(&scene.mock).feed(&feed).await
		})
		.await
		.unwrap();
	}
}
