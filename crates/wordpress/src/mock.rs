//! [`MockWordPress`], a site, and the suites run over it.
//!
//! Written from WordPress's
//! [reference](https://developer.wordpress.org/rest-api/reference/posts/) and
//! from its own source as that documents it, which says what the reference
//! leaves out:
//!
//! - the controller of its [posts](https://developer.wordpress.org/reference/classes/wp_rest_posts_controller/),
//!   named below by its methods
//! - [`wp_insert_post`](https://developer.wordpress.org/reference/functions/wp_insert_post/),
//!   which every write ends in
//! - the controller of its [media](https://developer.wordpress.org/reference/classes/wp_rest_attachments_controller/)
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

const DAY: i64 = 24 * 60 * 60;
/// How far the clock on the site's wall is ahead of UTC.
const OFFSET: i64 = 10 * 60 * 60;
/// How many posts there are, over four pages.
const MANY: u64 = 320;

/// A row of its posts, each time in seconds.
#[derive(Debug, Clone)]
struct MockPost {
	id: u64,
	title: String,
	content: String,
	excerpt: String,
	/// As it is stored, percent encoded.
	slug: String,
	status: String,
	date: i64,
	/// A draft given no date, whose date is whenever it goes out.
	is_floating: bool,
	modified: i64,
	media: u64,
	/// Another author's, which this user may read where it is published.
	is_anothers: bool,
}

impl MockPost {
	fn is_draft(&self) -> bool {
		matches!(self.status.as_str(), "draft" | "pending")
	}

	/// By `prepare_item_for_response`, asked for as one who may edit it.
	fn json(&self) -> Json {
		let link = match self.status.as_str() {
			"publish" | "private" => {
				format!("https://blog.example.com/{}/", self.slug)
			}
			_ => format!("https://blog.example.com/?p={}", self.id),
		};
		let text = |raw: &str| json!({ "raw": raw, "rendered": format!("<p>{raw}</p>") });
		json!({
			"id": self.id,
			"date": wire_time(self.date + OFFSET),
			"date_gmt": wire_time(self.date),
			"modified": wire_time(self.modified + OFFSET),
			"modified_gmt": wire_time(self.modified),
			"slug": self.slug,
			"generated_slug": sanitize_title(&self.title),
			"status": self.status,
			"type": "post",
			"link": link,
			"title": text(&self.title),
			"content": text(&self.content),
			"excerpt": text(&self.excerpt),
			"author": match self.is_anothers {
				true => 2,
				false => 1,
			},
			"featured_media": self.media,
		})
	}
}

#[derive(Clone)]
struct MockWordPress(Arc<Mutex<MockSite>>);

struct MockSite {
	posts: Vec<MockPost>,
	/// The bytes, type, name and alternative text of each upload.
	media: Vec<(u64, Vec<u8>, String, String, String)>,
	/// The last id given, posts and media counted together.
	last_id: u64,
	/// Whether a filter of the site's keeps no trash.
	keeps_no_trash: bool,
	/// Whether this user is one who may not publish, ie a contributor.
	may_not_publish: bool,
	/// Whether this user is one who may not upload.
	may_not_upload: bool,
}

/// A status, headers and body.
type Answer = (StatusCode, Vec<(&'static str, String)>, Json);

/// By [`mysql_to_rfc3339`](https://developer.wordpress.org/reference/functions/mysql_to_rfc3339/),
/// which writes no offset.
fn wire_time(secs: i64) -> String {
	Timestamp::from_secs(secs)
		.format_iso8601_secs()
		.trim_end_matches('Z')
		.into()
}

/// By [`rest_get_date_with_gmt`](https://developer.wordpress.org/reference/functions/rest_get_date_with_gmt/):
/// a time with no offset is the site's own, unless `is_utc`.
fn read_time(text: &str, is_utc: bool) -> i64 {
	match Timestamp::parse_rfc3339(text) {
		Some(time) => time.secs(),
		None => {
			let time = Timestamp::parse_iso8601(&format!("{text}Z"))
				.expect("rest_invalid_param")
				.secs();
			match is_utc {
				true => time,
				false => time - OFFSET,
			}
		}
	}
}

/// By [`sanitize_title_with_dashes`](https://developer.wordpress.org/reference/functions/sanitize_title_with_dashes/),
/// and the accents and the euro sign the tests write by
/// [`remove_accents`](https://developer.wordpress.org/reference/functions/remove_accents/).
fn sanitize_title(title: &str) -> String {
	let title = title
		.replace('\u{e9}', "e")
		.replace('\u{20ac}', "E")
		.to_lowercase();
	// octets are kept as they are, and letters beyond ASCII written as them
	let title = title
		.chars()
		.map(|char| match char.is_ascii() {
			true => char.to_string(),
			false => char
				.to_string()
				.bytes()
				.map(|byte| format!("%{byte:02x}"))
				.collect(),
		})
		.collect::<String>()
		.replace('.', "-")
		.split_whitespace()
		.collect::<Vec<_>>()
		.join("-");
	title
		.chars()
		.filter(|char| {
			char.is_ascii_alphanumeric() || matches!(char, '%' | '_' | '-')
		})
		.collect::<String>()
		.split('-')
		.filter(|word| !word.is_empty())
		.collect::<Vec<_>>()
		.join("-")
}

/// By [`sanitize_text_field`](https://developer.wordpress.org/reference/functions/sanitize_text_field/),
/// which strips tags.
fn sanitize_text(text: &str) -> String {
	let mut words = String::new();
	let mut is_tag = false;
	for char in text.chars() {
		match char {
			'<' => is_tag = true,
			'>' if is_tag => is_tag = false,
			char if !is_tag => words.push(char),
			_ => {}
		}
	}
	words.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// By [`WP_Error`](https://developer.wordpress.org/reference/classes/wp_error/)
/// as the API answers one.
fn error(status: u16, code: &str, message: &str) -> Answer {
	let body = json!({
		"code": code,
		"message": message,
		"data": { "status": status },
	});
	(StatusCode::new(status), Vec::new(), body)
}

fn invalid_id() -> Answer {
	error(404, "rest_post_invalid_id", "Invalid post ID.")
}

fn may_not_edit() -> Answer {
	error(
		403,
		"rest_forbidden_context",
		"Sorry, you are not allowed to edit this post.",
	)
}

/// Only the fields named, by
/// [`_fields`](https://developer.wordpress.org/rest-api/using-the-rest-api/global-parameters/#_fields).
fn only(value: &Json, fields: &[&str]) -> Json {
	if fields.contains(&"") {
		return value.clone();
	}
	match value {
		Json::Array(items) => {
			items.iter().map(|item| only(item, fields)).collect()
		}
		Json::Object(object) => object
			.iter()
			.filter_map(|(key, value)| {
				let beneath = fields
					.iter()
					.filter_map(|field| {
						let (first, rest) =
							field.split_once('.').unwrap_or((field, ""));
						(first == key).then_some(rest)
					})
					.collect::<Vec<_>>();
				(!beneath.is_empty())
					.then(|| (key.clone(), only(value, &beneath)))
			})
			.collect(),
		other => other.clone(),
	}
}

impl Default for MockWordPress {
	/// One post in each status among the first five, and a page's worth of
	/// another author's in the midst.
	fn default() -> Self {
		let now = Timestamp::now().secs();
		let posts = (1..=MANY)
			.map(|id| {
				let status = match id {
					1 => "draft",
					2 => "future",
					3 => "pending",
					4 => "private",
					_ => "publish",
				};
				let made = now - DAY - (MANY - id) as i64 * 60;
				MockPost {
					id,
					title: match id {
						5 => "Salt &amp; Vinegar".into(),
						_ => format!("Post {id}"),
					},
					content: "<p>Hello</p>".into(),
					excerpt: String::new(),
					slug: match id {
						// never given one
						1 => String::new(),
						6 => "%e5%ba%ad%e5%9c%92".into(),
						_ => format!("post-{id}"),
					},
					status: status.into(),
					date: match status {
						"future" => now + 7 * DAY,
						_ => made,
					},
					is_floating: id == 1,
					modified: made,
					media: 0,
					is_anothers: (121..=220).contains(&id),
				}
			})
			.collect();
		Self(Arc::new(Mutex::new(MockSite {
			posts,
			media: Vec::new(),
			last_id: 1000,
			keeps_no_trash: false,
			may_not_publish: false,
			may_not_upload: false,
		})))
	}
}

impl MockWordPress {
	fn site(&self) -> MutexGuard<'_, MockSite> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}
}

impl MockSite {
	fn next_id(&mut self) -> u64 {
		self.last_id += 1;
		self.last_id
	}

	fn find(&self, id: &str) -> Option<usize> {
		let id = id.parse::<u64>().ok()?;
		self.posts.iter().position(|post| post.id == id)
	}

	/// By [`wp_unique_post_slug`](https://developer.wordpress.org/reference/functions/wp_unique_post_slug/),
	/// which the controller asks as of a published post.
	fn unique_slug(&self, slug: String, id: u64) -> String {
		let is_taken = |slug: &str| {
			["feed", "rdf", "rss", "rss2", "atom", "embed"].contains(&slug)
				|| self
					.posts
					.iter()
					.any(|post| post.id != id && post.slug == slug)
		};
		if !is_taken(&slug) {
			return slug;
		}
		(2..)
			.map(|suffix| format!("{slug}-{suffix}"))
			.find(|slug| !is_taken(slug))
			.unwrap()
	}

	/// By `get_items`, its parameters by `get_collection_params`.
	fn list(&self, params: &RequestParams) -> Answer {
		let is_edit = params.get("context") == Some("edit");
		let number = |name: &str, default: usize| {
			params
				.get(name)
				.map(|text| text.parse().unwrap())
				.unwrap_or(default)
		};
		let per_page = number("per_page", 10);
		if !(1..=100).contains(&per_page) {
			return error(
				400,
				"rest_invalid_param",
				"Invalid parameter(s): per_page",
			);
		}
		// 1. those asked for, `any` leaving out the trash
		let statuses = params
			.get("status")
			.unwrap_or("publish")
			.split(',')
			.collect::<Vec<_>>();
		let since = params
			.get("modified_after")
			.map(|time| read_time(time, false));
		let mut posts = self
			.posts
			.iter()
			.filter(|post| match statuses.contains(&"any") {
				true => post.status != "trash",
				false => statuses.contains(&post.status.as_str()),
			})
			.filter(|post| {
				params
					.get("slug")
					.is_none_or(|slug| post.slug == sanitize_title(slug))
			})
			// after it, and not at it
			.filter(|post| since.is_none_or(|since| post.modified > since))
			.collect::<Vec<_>>();
		// 2. in order
		posts.sort_by_key(|post| match params.get("orderby") {
			Some("id") => post.id as i64,
			Some("modified") => post.modified,
			Some(other) => panic!("the mock sorts by no `{other}`"),
			None => post.date,
		});
		if params.get("order") != Some("asc") {
			posts.reverse();
		}
		// 3. a page of them, another's counted and left out
		let (total, page) = (posts.len(), number("page", 1));
		let pages = total.div_ceil(per_page);
		if page > pages && total > 0 {
			return error(
				400,
				"rest_post_invalid_page_number",
				"The page number requested is larger than the number of pages \
				 available.",
			);
		}
		let posts = posts
			.into_iter()
			.skip((page - 1) * per_page)
			.take(per_page)
			.filter(|post| {
				!post.is_anothers || (!is_edit && post.status == "publish")
			})
			.map(MockPost::json)
			.collect::<Json>();
		let headers = vec![
			("x-wp-total", total.to_string()),
			("x-wp-totalpages", pages.to_string()),
		];
		(StatusCode::OK, headers, posts)
	}

	/// By `prepare_item_for_database`, `wp_update_post` and `wp_insert_post`.
	fn write(&self, post: &mut MockPost, body: &Json) {
		let now = Timestamp::now().secs();
		// 1. what was given
		let text = |name: &str| body[name].as_str().map(String::from);
		post.title = text("title").unwrap_or(post.title.clone());
		post.content = text("content").unwrap_or(post.content.clone());
		post.excerpt = text("excerpt").unwrap_or(post.excerpt.clone());
		// one it has not got is passed over, by
		// [`set_post_thumbnail`](https://developer.wordpress.org/reference/functions/set_post_thumbnail/),
		// which `update_item` and `create_item` never ask the outcome of
		if let Some(cover) = body["featured_media"].as_u64()
			&& (cover == 0 || self.media.iter().any(|(id, ..)| *id == cover))
		{
			post.media = cover;
		}
		// 2. its date: a draft given none has whenever it is saved
		let is_dated = match (&body["date"], &body["date_gmt"]) {
			(Json::String(time), _) => {
				post.date = read_time(time, false);
				true
			}
			(_, Json::String(time)) => {
				post.date = read_time(time, true);
				true
			}
			_ => false,
		};
		let is_cleared = body.get("date_gmt").is_some_and(Json::is_null)
			|| body.get("date").is_some_and(Json::is_null);
		if is_cleared || (post.is_draft() && post.is_floating && !is_dated) {
			post.date = now;
			post.is_floating = true;
		}
		if is_dated {
			post.is_floating = false;
		}
		// 3. its status, which its date has the last word on
		post.status = text("status").unwrap_or(post.status.clone());
		if !post.is_draft() {
			post.is_floating = false;
		}
		post.status = match post.status.as_str() {
			"publish" if post.date - now >= 60 => "future".into(),
			"future" if post.date - now < 60 => "publish".into(),
			status => status.into(),
		};
		// 4. its slug, a draft's empty until it is given one
		let slug = text("slug")
			.map(|slug| sanitize_title(&slug))
			.unwrap_or(post.slug.clone());
		let slug = match slug.is_empty() && !post.is_draft() {
			true => sanitize_title(&post.title),
			false => slug,
		};
		post.slug = match slug.is_empty() {
			true => slug,
			false => self.unique_slug(slug, post.id),
		};
		// by `wp_insert_post`, one pending has none from such a user
		if post.status == "pending" && self.may_not_publish {
			post.slug = String::new();
		}
		post.modified = now;
	}

	/// By `create_item`.
	fn create(&mut self, body: &Json) -> Answer {
		let now = Timestamp::now().secs();
		let mut post = MockPost {
			id: self.next_id(),
			title: String::new(),
			content: String::new(),
			excerpt: String::new(),
			slug: String::new(),
			status: "draft".into(),
			date: now,
			is_floating: true,
			modified: now,
			media: 0,
			is_anothers: false,
		};
		self.write(&mut post, body);
		let answer = post.json();
		self.posts.push(post);
		(StatusCode::CREATED, Vec::new(), answer)
	}

	/// By `update_item`, which untrashes nothing it is not told to.
	fn update(&mut self, id: &str, body: &Json) -> Answer {
		let Some(index) = self.find(id) else {
			return invalid_id();
		};
		if self.posts[index].is_anothers {
			return may_not_edit();
		}
		let mut post = self.posts[index].clone();
		self.write(&mut post, body);
		let answer = post.json();
		self.posts[index] = post;
		(StatusCode::OK, Vec::new(), answer)
	}

	/// By `delete_item`, a post in the trash giving up its slug.
	fn delete(&mut self, id: &str, params: &RequestParams) -> Answer {
		let Some(index) = self.find(id) else {
			return invalid_id();
		};
		if params.get("force") == Some("true") {
			panic!("nothing here removes a post for good");
		}
		if self.keeps_no_trash {
			return error(
				501,
				"rest_trash_not_supported",
				"The post does not support trashing. Set 'force=true' to \
				 delete.",
			);
		}
		let post = &mut self.posts[index];
		if post.status == "trash" {
			return error(
				410,
				"rest_already_trashed",
				"The post has already been deleted.",
			);
		}
		post.status = "trash".into();
		post.slug = format!("{}__trashed", post.slug);
		post.modified = Timestamp::now().secs();
		(StatusCode::OK, Vec::new(), post.json())
	}

	/// By `upload_from_data` and the media controller's `create_item`.
	fn upload(
		&mut self,
		headers: &HeaderMap,
		params: &RequestParams,
		body: &[u8],
	) -> Answer {
		// by the media controller's `create_item_permissions_check`, which
		// answers this as a bad request
		if self.may_not_upload {
			return error(
				400,
				"rest_cannot_create",
				"Sorry, you are not allowed to upload media on this site.",
			);
		}
		let header = |name: &str| {
			headers
				.first_raw(name)
				.map(String::from)
				.unwrap_or_default()
		};
		let name = header("content-disposition")
			.split_once("filename=\"")
			.map(|(_, name)| name.trim_end_matches('"').to_string());
		let Some(name) = name.filter(|name| !name.is_empty()) else {
			return error(
				400,
				"rest_upload_invalid_disposition",
				"Invalid Content-Disposition supplied. Content-Disposition \
				 needs to be formatted as `attachment; filename=\"image.png\"` \
				 or similar.",
			);
		};
		if body.is_empty() {
			return error(400, "rest_upload_no_data", "No data supplied.");
		}
		// by [`wp_get_mime_types`](https://developer.wordpress.org/reference/functions/wp_get_mime_types/),
		// which has no svg
		let media_type = header("content-type");
		if ![
			"image/png",
			"image/jpeg",
			"image/gif",
			"image/webp",
			"image/avif",
		]
		.contains(&media_type.as_str())
		{
			return error(
				500,
				"rest_upload_sideload_error",
				"Sorry, you are not allowed to upload this file type.",
			);
		}
		let id = self.next_id();
		let alt_text =
			sanitize_text(params.get("alt_text").unwrap_or_default());
		let answer = json!({
			"id": id,
			"source_url": format!(
				"https://blog.example.com/wp-content/uploads/2026/07/{id}-{name}"
			),
			"alt_text": alt_text,
			"media_type": "image",
			"mime_type": media_type,
		});
		self.media
			.push((id, body.to_vec(), media_type, name, alt_text));
		(StatusCode::CREATED, Vec::new(), answer)
	}

	fn answer(&mut self, parts: &RequestParts, body: &[u8]) -> Answer {
		// `editor:` begins every pair this user signs in with, by the
		// [authentication](https://developer.wordpress.org/rest-api/using-the-rest-api/authentication/)
		let is_signed_in = parts
			.headers
			.first_raw("authorization")
			.is_some_and(|header| header.starts_with("Basic ZWRpdG9yO"));
		if !is_signed_in {
			return error(
				401,
				"rest_not_logged_in",
				"You are not currently logged in.",
			);
		}
		let path = parts.path().iter().map(SmolStr::as_str).collect::<Vec<_>>();
		let params = parts.url().params();
		let json = || serde_json::from_slice::<Json>(body).unwrap();
		match (*parts.method(), path.as_slice()) {
			(HttpMethod::Get, ["wp-json", "wp", "v2", "users", "me"]) => (
				StatusCode::OK,
				Vec::new(),
				json!({ "id": 1, "name": "The Editor", "slug": "editor" }),
			),
			(HttpMethod::Get, ["wp-json", "wp", "v2", "posts"]) => {
				self.list(params)
			}
			(HttpMethod::Post, ["wp-json", "wp", "v2", "posts"]) => {
				self.create(&json())
			}
			(HttpMethod::Get, ["wp-json", "wp", "v2", "posts", id]) => {
				match self.find(id).map(|index| &self.posts[index]) {
					None => invalid_id(),
					Some(post) if post.is_anothers => may_not_edit(),
					Some(post) => (StatusCode::OK, Vec::new(), post.json()),
				}
			}
			(HttpMethod::Post, ["wp-json", "wp", "v2", "posts", id]) => {
				self.update(id, &json())
			}
			(HttpMethod::Delete, ["wp-json", "wp", "v2", "posts", id]) => {
				self.delete(id, params)
			}
			(HttpMethod::Post, ["wp-json", "wp", "v2", "media"]) => {
				self.upload(&parts.headers, params, body)
			}
			_ => error(
				404,
				"rest_no_route",
				"No route was found matching the URL and request method.",
			),
		}
	}

	fn response((status, headers, body): Answer) -> Response {
		headers.into_iter().fold(
			Response::from_status(status)
				.with_header("content-type", "application/json; charset=UTF-8")
				.with_body(body.to_string()),
			|response, (name, value)| response.with_header(name, &value),
		)
	}
}

impl VendorMock for MockWordPress {
	fn install(&self, app: &mut App) { app.add_plugins(WordPressPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			let (status, headers, body) = this.site().answer(&parts, &body);
			let fields = parts.url().params().get("_fields");
			let body = match fields {
				Some(fields) if status.is_success() => {
					only(&body, &fields.split(',').collect::<Vec<_>>())
				}
				_ => body,
			};
			MockSite::response((status, headers, body)).xok()
		})
	}

	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		match refusal {
			// by [`wp_authenticate_application_password`](https://developer.wordpress.org/reference/functions/wp_authenticate_application_password/)
			MockRefusal::LapsedToken => error(
				401,
				"incorrect_password",
				"The provided password is an invalid application password.",
			),
			// a password has no scopes, and its user may not edit posts
			MockRefusal::RefusedScope | MockRefusal::Forbidden => {
				may_not_edit()
			}
			MockRefusal::NotFound => invalid_id(),
			// by [`_json_wp_die_handler`](https://developer.wordpress.org/reference/functions/_json_wp_die_handler/)
			MockRefusal::Unavailable => error(
				500,
				"internal_server_error",
				"<p>There has been a critical error on this website.</p>",
			),
			// it documents no limit, and a page is a number, which never
			// lapses
			MockRefusal::Throttled { .. }
			| MockRefusal::QuotaSpent
			| MockRefusal::CursorExpired => return None,
		}
		.xmap(MockSite::response)
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut site = self.site();
		let now = Timestamp::now().secs();
		match event {
			MockEvent::Arrives { .. } => {
				let body = json!({ "title": "News", "status": "publish" });
				site.create(&body);
			}
			MockEvent::Changes { .. } => {
				if let Some(post) = site.posts.first_mut() {
					post.modified = now;
				}
			}
			MockEvent::Vanishes { .. } => {
				site.delete("5", &default());
			}
		}
	}
}

mod test {
	use super::*;

	/// The account, and what `product` says of it.
	fn scene(product: &str) -> String {
		format!(
			r#"<WordPressAccount bx:ref="blog" name="blog" secret="wordpress" site="https://blog.example.com" user="editor"/>
			<WordPress account=$entity:blog {product}/>"#
		)
	}

	const VERBS: &str = r#"verbs=["articles"]"#;

	fn article(slug: &str) -> Article {
		Article {
			slug: slug.into(),
			meta: DocMeta {
				title: Some("Tom & <Jerry>".into()),
				description: Some("A cat < a mouse".into()),
				..default()
			},
			body_html: "<p>One\ntwo</p>".into(),
			cover: None,
		}
	}

	fn kind<T>(answer: Result<T>) -> Option<ApiFailureKind> {
		answer
			.err()?
			.downcast_ref::<ApiError>()
			.map(|err| err.failure.kind)
	}

	fn png() -> MediaBytes {
		MediaBytes::new(MediaType::Png, b"\x89PNG".to_vec())
	}

	/// What the site starts with, as this user finds it.
	fn articles(mock: &MockWordPress) -> Vec<ArticleEntry> {
		mock.site()
			.posts
			.iter()
			.filter(|post| !post.is_anothers)
			.map(|post| {
				let state = match post.status.as_str() {
					"publish" => ArticleState::Published,
					"future" => {
						ArticleState::Scheduled(Timestamp::from_secs(post.date))
					}
					"private" => ArticleState::Unknown("private".into()),
					_ => ArticleState::Unpublished,
				};
				let is_out = matches!(
					state,
					ArticleState::Published | ArticleState::Unknown(_)
				);
				let slug = match post.id {
					6 => "\u{5ead}\u{5712}",
					_ => &post.slug,
				};
				ArticleEntry {
					id: ArticleId::parse(&post.id.to_string()).unwrap(),
					title: match post.id {
						5 => "Salt & Vinegar",
						_ => &post.title,
					}
					.into(),
					slug: slug.into(),
					state,
					url: is_out.then(|| {
						Url::parse(format!(
							"https://blog.example.com/{}/",
							post.slug
						))
						.unwrap()
					}),
					updated: Timestamp::from_secs(post.modified),
				}
			})
			.collect()
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_articles() {
		let mock = MockWordPress::default();
		let ids = ArticleMockIds {
			articles: articles(&mock),
			missing: ArticleId::parse("999").unwrap(),
			image: png(),
			is_keyed: false,
		};
		MockTransport::new(mock)
			.run(&scene(VERBS), async move |scene| {
				let site = scene.handle::<ArticleSite>().await?;
				ArticleSite::run(site, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	/// What changed, one put in the trash being told of too.
	#[beet::test(timeout_ms = 60_000)]
	async fn feeds_its_changes() {
		MockTransport::new(MockWordPress::default())
			.run(&scene(r#"watch=["articles"]"#), async move |scene| {
				let feed = scene.feed("articles").await?;
				ChangeChecks::new(&scene.mock).feed(&feed).await?;
				let landed = feed.pass().await?.landed;
				scene.mock.happen(MockEvent::Vanishes {
					resource: "articles".into(),
				});
				feed.pass().await?.landed.xpect_eq(landed + 1);
				OK
			})
			.await
			.unwrap();
	}

	/// Each field is kept as the site shows it, and one left out is cleared.
	#[beet::test]
	async fn writes_every_field() {
		let mock = MockWordPress::default();
		let site = mock.clone();
		MockTransport::new(mock)
			.run(&scene(VERBS), async move |scene| {
				let articles = scene.handle::<ArticleSite>().await?;
				let cover = articles
					.upload_image(png(), "50 > 40".into())
					.await?
					.xtap(|image| {
						image.alt_text.as_str().xpect_eq("50 > 40");
					});
				let mut article = article("tom-and-jerry");
				article.cover = Some(cover.clone());
				let created = articles.save(article.clone(), false).await?;
				created.title.xpect_eq("Tom & <Jerry>");
				let held = site.site().posts.last().cloned().unwrap();
				held.title.xpect_eq("Tom &amp; &lt;Jerry&gt;");
				held.excerpt.xpect_eq("A cat &lt; a mouse");
				// in a block, so its line break is not shown as one
				held.content.xpect_eq(
					"<!-- wp:html -->\n<p>One\ntwo</p>\n<!-- /wp:html -->",
				);
				held.media.to_string().xpect_eq(cover.id.to_string());
				// the type and the name the file was sent under
				let (_, bytes, media_type, name, _) =
					site.site().media[0].clone();
				bytes.xpect_eq(b"\x89PNG".to_vec());
				media_type.xpect_eq("image/png");
				name.xpect_eq("image.png");
				// with neither a summary nor a cover
				article.cover = None;
				article.meta.description = None;
				articles.save(article, false).await?;
				let held = site.site().posts.last().cloned().unwrap();
				held.excerpt.xpect_eq("");
				held.media.xpect_eq(0);
				OK
			})
			.await
			.unwrap();
	}

	/// A slug whose post this user never sees listed is refused, where it
	/// would have been numbered, and made again at each save.
	#[beet::test]
	async fn refuses_a_slug_taken() {
		let mock = MockWordPress::default();
		let site = mock.clone();
		MockTransport::new(mock)
			.run(&scene(VERBS), async move |scene| {
				let articles = scene.handle::<ArticleSite>().await?;
				kind(articles.save(article("post-150"), false).await)
					.xpect_eq(Some(ApiFailureKind::Conflict));
				// nor is an article moved to one
				let id = ArticleId::parse("10")?;
				kind(articles.update(id, article("post-150")).await)
					.xpect_eq(Some(ApiFailureKind::Conflict));
				site.site().posts.len().xpect_eq(MANY as usize);
				OK
			})
			.await
			.unwrap();
	}

	/// One that was out keeps the day it went out, and one that waited does
	/// not keep the day it waited for.
	#[beet::test]
	async fn keeps_the_day_it_went_out() {
		let mock = MockWordPress::default();
		let site = mock.clone();
		MockTransport::new(mock)
			.run(&scene(VERBS), async move |scene| {
				let articles = scene.handle::<ArticleSite>().await?;
				let date = |index: usize| site.site().posts[index].date;
				// published, taken back and out again
				let (first, was) = (ArticleId::parse("10")?, date(9));
				articles.unpublish(first.clone()).await?;
				articles.publish(first, PublishTime::Now).await?;
				date(9).xpect_eq(was);
				// scheduled, and taken back: published by hand, it goes out
				let second = ArticleId::parse("2")?;
				articles.unpublish(second).await?;
				site.site().posts[1].is_floating.xpect_true();
				OK
			})
			.await
			.unwrap();
	}

	/// What a site refuses is said, and nothing done instead.
	#[beet::test]
	async fn says_what_is_refused() {
		let mock = MockWordPress::default();
		let site = mock.clone();
		MockTransport::new(mock)
			.run(&scene(VERBS), async move |scene| {
				let articles = scene.handle::<ArticleSite>().await?;
				// a file it takes from nobody, and one that is no image
				let svg = MediaBytes::new(MediaType::Svg, b"<svg/>".to_vec());
				let refused = articles.upload_image(svg, "".into()).await;
				kind(refused).xpect_eq(Some(ApiFailureKind::Invalid));
				let text = MediaBytes::new_text("hello");
				articles
					.upload_image(text, "".into())
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains("is no image");
				// an upload whose reply is lost is not made again
				scene.mock.fail_next(MockFault::LoseReply);
				let lost = articles.upload_image(png(), "".into()).await;
				kind(lost).xpect_eq(Some(ApiFailureKind::OutcomeUnknown));
				site.site().media.len().xpect_eq(1);
				// a post is never removed for good, where there is no trash
				site.site().keeps_no_trash = true;
				let id = ArticleId::parse("10")?;
				kind(articles.remove(id.clone()).await)
					.xpect_eq(Some(ApiFailureKind::Invalid));
				articles.get(id).await?.xpect_some();
				OK
			})
			.await
			.unwrap();
	}

	/// What a site drops without a word, a cover it no longer has and the
	/// slug of a contributor's pending post, is said, as is an upload its user
	/// may not make.
	#[beet::test]
	async fn says_what_was_not_kept() {
		let mock = MockWordPress::default();
		let site = mock.clone();
		MockTransport::new(mock)
			.run(&scene(VERBS), async move |scene| {
				let articles = scene.handle::<ArticleSite>().await?;
				let mut gone = article("post-10");
				gone.cover = Some(ArticleImage {
					id: "9999".into(),
					url: Url::parse("https://blog.example.com/gone.png")?,
					alt_text: String::new(),
				});
				let id = ArticleId::parse("10")?;
				articles
					.update(id, gone)
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains("without its cover");
				site.site().may_not_publish = true;
				let id = ArticleId::parse("3")?;
				kind(articles.update(id, article("post-3")).await)
					.xpect_eq(Some(ApiFailureKind::Invalid));
				site.site().may_not_upload = true;
				kind(articles.upload_image(png(), "".into()).await)
					.xpect_eq(Some(ApiFailureKind::Forbidden));
				OK
			})
			.await
			.unwrap();
	}

	/// The password's user, and the site they are of.
	#[beet::test]
	async fn says_whose_it_is() {
		MockTransport::new(MockWordPress::default())
			.run(&scene(VERBS), async move |scene| {
				let account = scene
					.world()
					.with_state::<Query<&VendorAccount>, _>(|query| {
						query.iter().next().cloned()
					})
					.await
					.unwrap();
				let identity = account.check().await?;
				identity.id.xpect_eq(Some("blog.example.com/1".into()));
				identity.name.xpect_eq(Some("The Editor".into()));
				OK
			})
			.await
			.unwrap();
	}
}
