//! Webflow as its [reference](https://developers.webflow.com/data/reference)
//! has it, with one site of two collections and three forms.
use crate::client::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Map as JsonMap;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

const TOKEN: &str = "mock-credential-webflow";
const SITE: &str = "580e63e98c9a982ac9b8b741";
const POSTS: &str = "580e63fc8c9a982ac9b8b745";
const TEAM: &str = "580e63fc8c9a982ac9b8b746";
const FORM: &str = "589a331aa51e760df7ccb89d";
const OTHER: &str = "589a331aa51e760df7ccb89e";
const HOOK_URL: &str = "https://example.com/changes/hook/webflow";
/// How many articles and responses make three pages.
const MANY: usize = 205;
/// The response that answers everything.
const WHOLE: usize = 7;

#[derive(Clone)]
struct MockWebflow(Arc<Mutex<MockSite>>);

struct MockSite {
	items: Vec<MockItem>,
	/// Of [`FORM`], the last submitted first.
	submissions: Vec<Json>,
	assets: Vec<MockAsset>,
	webhooks: Vec<Json>,
	/// Ids given out.
	made: usize,
	/// Whether one taken down keeps the time it went out, which the reference
	/// does not say.
	keeps_published: bool,
	/// Whether a webhook is given a key, as those of an app are not.
	gives_keys: bool,
	/// The total the site's listing of submissions still tells, which by
	/// [List Form Submissions by Site](https://developers.webflow.com/data/reference/forms/form-submissions/list-submissions-by-site)
	/// is kept for up to a day.
	cached_total: Option<usize>,
}

#[derive(Clone)]
struct MockItem {
	id: String,
	created: Timestamp,
	updated: Timestamp,
	published: Option<Timestamp>,
	is_archived: bool,
	is_draft: bool,
	fields: JsonMap<String, Json>,
	/// The fields its readers see, where it is out.
	live: Option<JsonMap<String, Json>>,
}

struct MockAsset {
	id: String,
	name: String,
	hash: String,
	alt_text: Option<String>,
	is_uploaded: bool,
}

struct WebflowRefusal(u16, Json);

type Answered<T = Json> = Result<T, WebflowRefusal>;

impl WebflowRefusal {
	/// By [errors](https://developers.webflow.com/data/reference/error-handling).
	fn new(status: u16, code: &str, message: &str, details: Json) -> Self {
		Self(
			status,
			json!({
				"code": code,
				"message": message,
				"externalReference": null,
				"details": details,
			}),
		)
	}
	fn not_found() -> Self {
		Self::new(
			404,
			"resource_not_found",
			"Requested resource not found",
			json!([]),
		)
	}
	fn invalid(param: &str, description: &str) -> Self {
		Self::new(
			400,
			"validation_error",
			"Validation Error",
			json!([{ "param": param, "description": description }]),
		)
	}
	fn respond(&self) -> Response {
		Response::with_json(&self.1)
			.unwrap()
			.with_status(StatusCode::new(self.0))
	}
}

impl MockItem {
	fn json(&self) -> Json { self.shown(&self.fields) }

	fn shown(&self, fields: &JsonMap<String, Json>) -> Json {
		json!({
			"id": self.id,
			"cmsLocaleId": "653ad57de882f528b32e810e",
			"lastPublished": self.published.map(|time| time.format_iso8601()),
			"lastUpdated": self.updated.format_iso8601(),
			"createdOn": self.created.format_iso8601(),
			"isArchived": self.is_archived,
			"isDraft": self.is_draft,
			"fieldData": fields,
		})
	}

	fn slug(&self) -> &str { self.fields["slug"].as_str().unwrap() }

	/// By [Publishing with the CMS API](https://developers.webflow.com/data/docs/working-with-the-cms/publishing).
	fn publish(&mut self) {
		self.is_draft = false;
		self.published = Some(Timestamp::now());
		self.live = Some(self.fields.clone());
	}

	fn entry(&self) -> ArticleEntry {
		let state = match (self.is_archived, &self.live) {
			(true, _) => ArticleState::Unknown("archived".into()),
			(_, Some(_)) => ArticleState::Published,
			(_, None) if self.is_draft => ArticleState::Unpublished,
			_ => ArticleState::Unknown("queued".into()),
		};
		ArticleEntry {
			id: ArticleId::parse(&self.id).unwrap(),
			title: self.fields["name"].as_str().unwrap().into(),
			slug: self.slug().into(),
			url: (state == ArticleState::Published).then(|| {
				Url::parse(format!(
					"https://garden.example.com/posts/{}",
					self.slug()
				))
				.unwrap()
			}),
			state,
			updated: Timestamp::from_millis(self.updated.millis()),
		}
	}
}

impl MockWebflow {
	fn new() -> Self {
		let start = Timestamp::now() - Duration::from_secs(60 * 60 * 24 * 30);
		let after =
			|index: usize| start + Duration::from_secs(60 * index as u64);
		let items = (0..MANY)
			.map(|index| {
				let fields = json!({
					"name": format!("Post & <{index}>"),
					"slug": format!("post-{index}"),
					"post-body": "<p>Words</p>",
					"featured": true,
				});
				let mut item = MockItem {
					id: format!("42b720ef280c7a7a3be8{index:04x}"),
					created: after(index),
					updated: after(index),
					published: None,
					is_archived: false,
					is_draft: false,
					fields: fields.as_object().unwrap().clone(),
					live: None,
				};
				if index % 7 != 1 {
					item.live = Some(item.fields.clone());
					item.published = Some(after(index));
				}
				match index % 7 {
					// waiting for the site
					1 if index % 2 == 0 => {}
					1 => item.is_draft = true,
					// changed since it went out
					2 => item.is_draft = true,
					// taken down since
					3 if index % 2 == 0 => {
						item.is_draft = true;
						item.live = None;
					}
					4 if index % 2 == 0 => item.is_archived = true,
					_ => {}
				}
				item
			})
			.collect();
		let mut site = MockSite {
			items,
			submissions: default(),
			assets: default(),
			webhooks: default(),
			made: 0,
			keeps_published: true,
			gives_keys: true,
			cached_total: None,
		};
		for index in 0..MANY {
			site.submit(
				format!("6321ca84df3949bfc675{index:04x}"),
				after(index),
			);
		}
		// the last is first
		site.submissions[MANY - 1 - WHOLE]["formResponse"] = json!({
			"Name": "Sarah",
			"Email Address": "sarah@example.com",
			"Phone": "+61 2 5550 0100",
			"Guests": "4",
			"Children": "a few",
			"Notes": "",
			"Plan": { "url": "https://example.com/plan.pdf" },
			"Old Question": "Yes",
		});
		Self(Arc::new(Mutex::new(site)))
	}

	fn site(&self) -> MutexGuard<'_, MockSite> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}
}

impl MockSite {
	fn id(&mut self) -> String {
		self.made += 1;
		format!("66f6e966c9e1dc700a85{:04x}", self.made)
	}

	fn submit(&mut self, id: String, submitted: Timestamp) {
		self.submissions.insert(
			0,
			json!({
				"id": id,
				"displayName": "Workshop enquiry",
				"siteId": SITE,
				"workspaceId": "62749158efef318abc8d5a0f",
				"dateSubmitted": submitted.format_iso8601(),
				"formResponse": { "Name": "Arthur", "Guests": 2 },
				"localeId": null,
				"formId": FORM,
			}),
		);
	}

	/// A page of a listing, by its `limit` and `offset`.
	fn page(name: &str, all: Vec<Json>, params: &RequestParams) -> Json {
		let number = |name: &str| {
			params.get(name).and_then(|text| text.parse::<usize>().ok())
		};
		let limit = number("limit").unwrap_or(100).min(100);
		let offset = number("offset").unwrap_or_default();
		json!({
			name: all.iter().skip(offset).take(limit).collect::<Vec<_>>(),
			"pagination": {
				"limit": limit, "offset": offset, "total": all.len(),
			},
		})
	}

	fn collections() -> [Json; 2] {
		let field = |slug: &str, name: &str, kind: &str| {
			json!({
				"id": format!("id-{slug}"),
				"isRequired": slug == "name" || slug == "slug",
				"isEditable": true,
				"type": kind,
				"slug": slug,
				"displayName": name,
				"helpText": null,
				"validations": null,
			})
		};
		let collection =
			|id: &str, name: &str, slug: &str, fields: Vec<Json>| {
				json!({
					"id": id,
					"displayName": name,
					"singularName": name,
					"slug": slug,
					"createdOn": "2016-10-24T19:41:48.349Z",
					"lastUpdated": "2016-10-24T19:42:38.929Z",
					"fields": fields,
				})
			};
		[
			collection(TEAM, "Team", "team", vec![
				field("name", "Name", "PlainText"),
				field("slug", "Slug", "PlainText"),
			]),
			collection(POSTS, "Blog Posts", "posts", vec![
				field("name", "Name", "PlainText"),
				field("slug", "Slug", "PlainText"),
				field("post-body", "Post Body", "RichText"),
				field("post-summary", "Post Summary", "PlainText"),
				field("main-image", "Main Image", "Image"),
				field("thumbnail-image", "Thumbnail Image", "Image"),
				field("featured", "Featured?", "Switch"),
			]),
		]
	}

	/// The fields of an item once `written` is, by the
	/// [values](https://developers.webflow.com/data/reference/field-types-item-values)
	/// each type takes.
	fn written(
		&self,
		id: &str,
		mut fields: JsonMap<String, Json>,
		written: &Json,
	) -> Answered<JsonMap<String, Json>> {
		let [_, posts] = Self::collections();
		for (name, value) in written.as_object().unwrap() {
			let field = posts["fields"]
				.as_array()
				.unwrap()
				.iter()
				.find(|field| field["slug"] == *name)
				.ok_or_else(|| {
					WebflowRefusal::invalid(
						name,
						"Field not described in schema",
					)
				})?;
			let value = match (field["type"].as_str().unwrap(), value) {
				(_, Json::Null) => {
					fields.remove(name);
					continue;
				}
				("Switch", Json::Bool(_)) => value.clone(),
				("PlainText" | "RichText", Json::String(_)) => value.clone(),
				("Image", Json::Object(image)) => {
					let asset = self
						.assets
						.iter()
						.find(|asset| image["url"] == asset.hosted_url())
						.filter(|asset| asset.is_uploaded)
						.ok_or_else(|| {
							WebflowRefusal::invalid(
								name,
								"Remote file not found",
							)
						})?;
					json!({
						"fileId": asset.id,
						"url": asset.hosted_url(),
						"alt": image["alt"],
					})
				}
				_ => {
					return Err(WebflowRefusal::invalid(
						name,
						"Not of the type of its field",
					));
				}
			};
			fields.insert(name.clone(), value);
		}
		// both always there, and no two of one slug
		if !fields.contains_key("name") {
			return Err(WebflowRefusal::invalid("name", "Value is required"));
		}
		let slug = fields.get("slug").cloned().unwrap_or_default();
		let is_slug = slug.as_str().is_some_and(|slug| {
			!slug.is_empty()
				&& slug.chars().all(|char| {
					char.is_ascii_alphanumeric() || "-_".contains(char)
				})
		});
		if !is_slug {
			return Err(WebflowRefusal::invalid("slug", "Value is not a slug"));
		}
		let is_taken = self
			.items
			.iter()
			.any(|item| item.id != id && item.fields["slug"] == slug);
		if is_taken {
			return Err(WebflowRefusal::invalid(
				"slug",
				"Value is already in use",
			));
		}
		fields.xok()
	}

	/// The items of [`POSTS`].
	fn items(
		&mut self,
		method: HttpMethod,
		path: &[&str],
		params: &RequestParams,
		body: &Json,
	) -> Answered<Option<Json>> {
		let index = |site: &Self, id: &str| {
			site.items
				.iter()
				.position(|item| item.id == id)
				.ok_or_else(WebflowRefusal::not_found)
		};
		// "When false, the entire request fails if any file is invalid"
		if matches!((method, path), (_, ["insert"]) | (HttpMethod::Patch, _)) {
			params.get("skipInvalidFiles").xpect_eq(Some("false"));
		}
		match (method, path) {
			(HttpMethod::Get, []) => {
				let since = params
					.get("lastUpdated[gte]")
					.map(|time| Timestamp::parse_rfc3339(time).unwrap());
				let slug = params.get("slug");
				let mut found = self
					.items
					.iter()
					.filter(|item| {
						since.is_none_or(|since| item.updated >= since)
							&& slug.is_none_or(|slug| item.slug() == slug)
					})
					.collect::<Vec<_>>();
				if let Some(order) = params.get("sortBy") {
					found.sort_by_key(|item| match order {
						"createdOn" => item.created,
						"lastUpdated" => item.updated,
						order => panic!("no order `{order}`"),
					});
					params.get("sortOrder").xpect_eq(Some("desc"));
					found.reverse();
				}
				let found =
					found.into_iter().map(MockItem::json).collect::<Vec<_>>();
				Some(Self::page("items", found, params))
			}
			(HttpMethod::Post, ["insert"]) => {
				let mut made = Vec::new();
				for asked in body["items"].as_array().unwrap() {
					let fields =
						self.written("", default(), &asked["fieldData"])?;
					let (now, id) = (Timestamp::now(), self.id());
					self.items.push(MockItem {
						id,
						created: now,
						updated: now,
						published: None,
						is_archived: false,
						is_draft: asked["isDraft"].as_bool().unwrap_or(true),
						fields,
						live: None,
					});
					made.push(self.items.last().unwrap().json());
				}
				Some(json!({ "items": made }))
			}
			(HttpMethod::Post, ["publish"]) => {
				let (mut published, mut errors) = (Vec::new(), Vec::new());
				for id in body["itemIds"].as_array().unwrap() {
					let id = id.as_str().unwrap();
					let index = index(self, id)?;
					match self.items[index].is_archived {
						true => errors.push(format!("{id} is archived")),
						false => {
							self.items[index].publish();
							published.push(id);
						}
					}
				}
				Some(json!({
					"publishedItemIds": published, "errors": errors,
				}))
			}
			(HttpMethod::Get, [id]) => {
				Some(self.items[index(self, id)?].json())
			}
			(HttpMethod::Patch, [id]) => {
				let index = index(self, id)?;
				let held = self.items[index].fields.clone();
				let fields = match &body["fieldData"] {
					Json::Null => held,
					written => self.written(id, held, written)?,
				};
				let item = &mut self.items[index];
				item.fields = fields;
				item.updated = Timestamp::now();
				if let Some(is_draft) = body["isDraft"].as_bool() {
					item.is_draft = is_draft;
				}
				if let Some(is_archived) = body["isArchived"].as_bool() {
					item.is_archived = is_archived;
				}
				Some(item.json())
			}
			(HttpMethod::Delete, [id]) => {
				let index = index(self, id)?;
				let removed = self.items.remove(index);
				assert!(removed.live.is_none(), "it is still on the site");
				None
			}
			(method, [id, "live"]) => {
				let index = index(self, id)?;
				if self.items[index].live.is_none() {
					return Err(WebflowRefusal::not_found());
				}
				match method {
					HttpMethod::Get => {
						let item = &self.items[index];
						Some(item.shown(item.live.as_ref().unwrap()))
					}
					HttpMethod::Patch => {
						let held = self.items[index].fields.clone();
						let fields =
							self.written(id, held, &body["fieldData"])?;
						let item = &mut self.items[index];
						item.fields = fields;
						item.updated = Timestamp::now();
						item.publish();
						Some(item.json())
					}
					HttpMethod::Delete => {
						let keeps_published = self.keeps_published;
						let item = &mut self.items[index];
						item.live = None;
						item.is_draft = true;
						item.published =
							item.published.filter(|_| keeps_published);
						None
					}
					_ => return Err(WebflowRefusal::not_found()),
				}
			}
			_ => return Err(WebflowRefusal::not_found()),
		}
		.xok()
	}

	fn forms() -> [Json; 2] {
		let field = |id: &str, name: &str, kind: &str| {
			json!({ id: {
				"displayName": name,
				"type": kind,
				"placeholder": "",
				"userVisible": true,
			}})
		};
		let form = |id: &str, name: &str, fields: Vec<Json>| {
			json!({
				"id": id,
				"displayName": name,
				"siteId": SITE,
				"siteDomainId": "589a331aa51e760df7ccb89d",
				"pageId": "7050389-0",
				"pageName": "Contact",
				"formElementId": "4e038d2c-6a1e-4953-7be9-a59a2b453177",
				"workspaceId": "62749158efef318abc8d5a0f",
				"createdOn": "2016-10-24T19:41:48.349Z",
				"lastUpdated": "2016-10-24T19:42:38.929Z",
				"fields": fields,
			})
		};
		[
			form(FORM, "Workshop enquiry", vec![
				field("660d5bcc9c0772150459dfb1", "Name", "Plain"),
				field("589a331aa51e760df7ccb89d", "Email Address", "Email"),
				field("589a331aa51e760df7ccb89e", "Phone", "Phone"),
				field("589a331aa51e760df7ccb89f", "Guests", "Number"),
				field("589a331aa51e760df7ccb8a0", "Children", "Number"),
				field("589a331aa51e760df7ccb8a1", "Notes", "Plain"),
				field("589a331aa51e760df7ccb8a2", "Plan", "FileUpload"),
			]),
			form(OTHER, "Newsletter", Vec::new()),
		]
	}

	fn webhook_key(trigger: &str) -> String { format!("mock-key-{trigger}") }

	/// `None` for an answer with no body.
	fn answer(
		&mut self,
		method: HttpMethod,
		path: &[&str],
		params: &RequestParams,
		body: &Json,
	) -> Answered<Option<Json>> {
		match (method, path) {
			(HttpMethod::Get, ["sites"]) => {
				Some(json!({ "sites": [Self::told()] }))
			}
			(HttpMethod::Get, ["sites", SITE]) => Some(Self::told()),
			(HttpMethod::Get, ["sites", SITE, "collections"]) => {
				let told = Self::collections().map(|mut collection| {
					collection.as_object_mut().unwrap().remove("fields");
					collection
				});
				Some(json!({ "collections": told }))
			}
			(HttpMethod::Get, ["collections", id]) => Self::collections()
				.into_iter()
				.find(|collection| collection["id"] == *id)
				.ok_or_else(WebflowRefusal::not_found)?
				.xsome(),
			(method, ["collections", POSTS, "items", rest @ ..]) => {
				return self.items(method, rest, params, body);
			}
			(HttpMethod::Post, ["sites", SITE, "assets"]) => {
				let id = self.id();
				let asset = MockAsset {
					name: body["fileName"].as_str().unwrap().into(),
					hash: body["fileHash"].as_str().unwrap().into(),
					alt_text: None,
					is_uploaded: false,
					id,
				};
				let answer = json!({
					"uploadDetails": {
						"acl": "public-read",
						"bucket": "webflow-bucket-name",
						"key": asset.key(),
						"Policy": "mock-policy",
						"X-Amz-Signature": "mock-signature",
						"success_action_status": "201",
						"content-type": "image/png",
					},
					"contentType": "image/png",
					"id": asset.id,
					"uploadUrl": "https://s3.amazonaws.com/webflow-dev-assets/",
					"hostedUrl": asset.hosted_url(),
					"originalFileName": asset.name,
				});
				self.assets.push(asset);
				Some(answer)
			}
			(HttpMethod::Patch, ["assets", id]) => {
				let asset = self
					.assets
					.iter_mut()
					.find(|asset| asset.id == *id)
					.ok_or_else(WebflowRefusal::not_found)?;
				asset.alt_text = body["altText"].as_str().map(Into::into);
				Some(json!({
					"id": asset.id,
					"contentType": "image/png",
					"hostedUrl": asset.hosted_url(),
					"displayName": asset.name,
					"altText": asset.alt_text,
				}))
			}
			(HttpMethod::Get, ["sites", SITE, "forms"]) => {
				Some(Self::page("forms", Self::forms().to_vec(), params))
			}
			(HttpMethod::Get, ["forms", id]) => Self::forms()
				.into_iter()
				.find(|form| form["id"] == *id)
				.ok_or_else(WebflowRefusal::not_found)?
				.xsome(),
			// by [List Form Submissions](https://developers.webflow.com/data/reference/forms/form-submissions/list-submissions)
			(HttpMethod::Get, ["sites", SITE, "forms", id, "submissions"]) => {
				Self::forms()
					.iter()
					.find(|form| form["id"] == *id)
					.ok_or_else(WebflowRefusal::not_found)?;
				let found = self
					.submissions
					.iter()
					.filter(|submission| submission["formId"] == *id)
					.cloned()
					.collect();
				Some(Self::page("formSubmissions", found, params))
			}
			(HttpMethod::Get, ["sites", SITE, "form_submissions"]) => {
				let found = self.submissions.clone();
				let mut page = Self::page("formSubmissions", found, params);
				if let Some(total) = self.cached_total {
					page["pagination"]["total"] = json!(total);
				}
				Some(page)
			}
			// by [Get Form Submission](https://developers.webflow.com/data/reference/forms/form-submissions/get-submission)
			(HttpMethod::Get, ["sites", SITE, "form_submissions", id]) => self
				.submissions
				.iter()
				.find(|submission| submission["id"] == *id)
				.cloned()
				.ok_or_else(WebflowRefusal::not_found)?
				.xsome(),
			(HttpMethod::Get, ["sites", SITE, "webhooks"]) => {
				Some(json!({ "webhooks": self.webhooks }))
			}
			(HttpMethod::Post, ["sites", SITE, "webhooks"]) => {
				let webhook = json!({
					"id": self.id(),
					"triggerType": body["triggerType"],
					"url": body["url"],
					"siteId": SITE,
					"lastTriggered": null,
					"createdOn": "2027-03-01T09:30:00.000Z",
				});
				self.webhooks.push(webhook.clone());
				let mut made = webhook;
				if self.gives_keys {
					let trigger = body["triggerType"].as_str().unwrap();
					made["secretKey"] = json!(Self::webhook_key(trigger));
				}
				Some(made)
			}
			(HttpMethod::Delete, ["webhooks", id]) => {
				let index = self
					.webhooks
					.iter()
					.position(|webhook| webhook["id"] == *id)
					.ok_or_else(WebflowRefusal::not_found)?;
				self.webhooks.remove(index);
				None
			}
			_ => return Err(WebflowRefusal::not_found()),
		}
		.xok()
	}

	fn told() -> Json {
		json!({
			"id": SITE,
			"workspaceId": "580e63fc8c9a982ac9b8b740",
			"displayName": "Garden",
			"shortName": "garden",
			"customDomains": [{
				"id": "589a331aa51e760df7ccb89d",
				"url": "garden.example.com",
				"lastPublished": "2027-03-01T09:30:00.000Z",
			}],
		})
	}

	/// The bytes of an asset, by
	/// [Working with Assets](https://developers.webflow.com/data/docs/working-with-assets).
	fn upload(&mut self, form: Multipart) {
		let field = |name: &str| {
			form.parts()
				.iter()
				.find(|part| part.name() == Some(name))
				.map(|part| part.media().as_utf8().unwrap().to_string())
		};
		let key = field("key").unwrap();
		field("Policy").unwrap().xpect_eq("mock-policy");
		// S3 reads nothing after the file
		let file = form.parts().last().unwrap();
		file.name().xpect_eq(Some("file"));
		let asset = self
			.assets
			.iter_mut()
			.find(|asset| asset.key() == key)
			.unwrap();
		digest_ext::hex::<md5::Md5>(file.media().bytes())
			.xpect_eq(asset.hash.clone());
		asset.is_uploaded = true;
	}
}

impl MockAsset {
	fn key(&self) -> String { format!("{SITE}/{}_{}", self.id, self.name) }
	fn hosted_url(&self) -> String {
		format!("https://dev-assets.website-files.com/{}", self.key())
	}
}

impl VendorMock for MockWebflow {
	fn install(&self, app: &mut App) { app.add_plugins(WebflowPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let authorization = parts.headers.first_raw("authorization");
			if parts.url().authority().as_deref() == Some("s3.amazonaws.com") {
				authorization.xpect_none();
				let content = parts.headers.first_raw("content-type").unwrap();
				let body = body.into_bytes().await?;
				this.site().upload(Multipart::parse(content, &body)?);
				return Response::from_status(StatusCode::CREATED)
					.with_body("<PostResponse/>")
					.xok();
			}
			if authorization != Some(format!("Bearer {TOKEN}")).as_deref() {
				let request = Request::from_parts(parts, body);
				return this
					.refuse(&request, MockRefusal::LapsedToken)
					.unwrap()
					.xok();
			}
			let body = match body.into_bytes().await? {
				body if body.is_empty() => Json::Null,
				body => serde_json::from_slice(&body)?,
			};
			// after `v2`
			let path = parts
				.path()
				.iter()
				.skip(1)
				.map(SmolStr::as_str)
				.collect::<Vec<_>>();
			let answer = this.site().answer(
				*parts.method(),
				&path,
				parts.url().params(),
				&body,
			);
			match answer {
				Ok(Some(answer)) => Response::with_json(&answer),
				Ok(None) => Response::from_status(StatusCode::NO_CONTENT).xok(),
				Err(refusal) => refusal.respond().xok(),
			}
		})
	}

	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		let refused = |status, code, message| {
			WebflowRefusal::new(status, code, message, json!([])).respond()
		};
		match refusal {
			MockRefusal::LapsedToken => {
				refused(401, "not_authorized", "Request not authorized")
			}
			MockRefusal::RefusedScope => refused(
				403,
				"missing_scopes",
				"OAuthForbidden: You are missing the following scopes",
			),
			MockRefusal::Forbidden => {
				refused(403, "forbidden", "Forbidden access")
			}
			MockRefusal::NotFound => WebflowRefusal::not_found().respond(),
			MockRefusal::Unavailable => {
				refused(500, "internal_error", "An Internal Error Occurred")
			}
			MockRefusal::Throttled { wait } => {
				refused(429, "too_many_requests", "Too Many Requests")
					.with_header("retry-after", &wait.as_secs().to_string())
			}
			// it counts no quota, and a page is a number, which never lapses
			MockRefusal::QuotaSpent | MockRefusal::CursorExpired => {
				return None;
			}
		}
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut site = self.site();
		let now = Timestamp::now();
		match event {
			MockEvent::Arrives { resource } => {
				let id = site.id();
				match resource.as_str() {
					WebflowClient::RESPONSES => site.submit(id, now),
					_ => {
						let mut item = site.items[0].clone();
						item.fields["slug"] = json!(format!("news-{id}"));
						item.created = now;
						item.updated = now;
						item.id = id;
						site.items.push(item);
					}
				}
			}
			MockEvent::Changes { .. } => site.items[0].updated = now,
			MockEvent::Vanishes { .. } => {
				site.items.remove(5);
			}
		}
	}
}

fn transport(mock: &MockWebflow) -> MockTransport {
	MockTransport::new(mock.clone()).with_secret("STUDIO_WEBFLOW", TOKEN)
}

fn scene(product: &str) -> String {
	format!(
		r#"<WebflowAccount bx:ref="studio" name="studio" secret="STUDIO_WEBFLOW"/>
		<Webflow account=$entity:studio {product}/>"#
	)
}

const BLOG: &str = r#"collection="Blog Posts" cover="main-image""#;

fn png() -> MediaBytes { MediaBytes::new(MediaType::Png, b"\x89PNG".to_vec()) }

fn article(slug: &str) -> Article {
	Article {
		slug: slug.into(),
		meta: DocMeta {
			title: Some("Tom & <Jerry>".into()),
			description: Some("A cat < a mouse".into()),
			..default()
		},
		body_html: "<p>One</p>".into(),
		cover: None,
	}
}

/// Whether or not one taken down keeps the time it went out.
#[beet::test(timeout_ms = 120_000)]
async fn keeps_articles() {
	for keeps_published in [true, false] {
		let mock = MockWebflow::new();
		mock.site().keeps_published = keeps_published;
		let ids = ArticleMockIds {
			articles: mock.site().items.iter().map(MockItem::entry).collect(),
			missing: ArticleId::parse("42b720ef280c7a7a3be8ffff").unwrap(),
			image: png(),
			is_keyed: false,
		};
		transport(&mock)
			.run(&scene(BLOG), async move |scene| {
				let site = scene.handle::<ArticleSite>().await?;
				ArticleSite::run(site, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}
}

/// Every part in its field, a part left out cleared, and a field of the
/// collection's own let be.
#[beet::test(timeout_ms = 60_000)]
async fn writes_each_part() {
	let mock = MockWebflow::new();
	let site = mock.clone();
	transport(&mock)
		.run(&scene(BLOG), async move |scene| {
			let articles = scene.handle::<ArticleSite>().await?;
			let cover = articles.upload_image(png(), "A <gate>".into()).await?;
			let held = |id: &ArticleId| {
				site.site()
					.items
					.iter()
					.find(|item| item.id == id.as_str())
					.cloned()
					.unwrap()
			};
			// 1. one that is out, where its readers see it
			let id = ArticleId::parse("42b720ef280c7a7a3be80000")?;
			let written = Article {
				cover: Some(cover.clone()),
				..article("open-day")
			};
			articles.update(id.clone(), written).await?;
			Json::Object(held(&id).live.unwrap()).xpect_eq(json!({
				"name": "Tom & <Jerry>",
				"slug": "open-day",
				"post-body": "<p>One</p>",
				"post-summary": "A cat < a mouse",
				"main-image": {
					"fileId": cover.id, "url": cover.url, "alt": "A <gate>",
				},
				"featured": true,
			}));
			// 2. and with neither a description nor a cover
			let mut bare = article("open-day");
			bare.meta.description = None;
			articles.update(id.clone(), bare).await?;
			Json::Object(held(&id).fields).xpect_eq(json!({
				"name": "Tom & <Jerry>",
				"slug": "open-day",
				"post-body": "<p>One</p>",
				"featured": true,
			}));
			// 3. nor is one written over another
			for answer in [
				articles
					.create(article("open-day"), CallToken::mint())
					.await,
				articles.update(id, article("post-9")).await,
			] {
				answer.unwrap_err().to_string().xpect_contains("already at");
			}
			OK
		})
		.await
		.unwrap();
}

/// What only a person or the whole site had put there.
#[beet::test(timeout_ms = 60_000)]
async fn settles_what_it_did_not_make() {
	let mock = MockWebflow::new();
	let find = |state: &str| {
		mock.site()
			.items
			.iter()
			.map(MockItem::entry)
			.find(|entry| entry.state == ArticleState::Unknown(state.into()))
			.unwrap()
			.id
	};
	let (queued, archived) = (find("queued"), find("archived"));
	let site = mock.clone();
	transport(&mock)
		.run(&scene(BLOG), async move |scene| {
			let articles = scene.handle::<ArticleSite>().await?;
			// 1. one that would go out with the site waits no more
			articles
				.unpublish(queued)
				.await?
				.state
				.xpect_eq(ArticleState::Unpublished);
			// 2. one put away is taken down and stays away
			articles
				.unpublish(archived.clone())
				.await?
				.state
				.xpect_eq(ArticleState::Unknown("archived".into()));
			let is_live = || {
				site.site().items.iter().any(|item| {
					item.id == archived.as_str() && item.live.is_some()
				})
			};
			is_live().xpect_eq(false);
			// 3. until it is asked for
			articles
				.publish(archived.clone(), PublishTime::Now)
				.await?
				.state
				.xpect_eq(ArticleState::Published);
			is_live().xpect_eq(true);
			// 4. and one gone already is as asked
			articles.remove(archived.clone()).await?;
			articles.remove(archived.clone()).await
		})
		.await
		.unwrap();
}

/// A site of several collections is asked which.
#[beet::test(timeout_ms = 60_000)]
async fn asks_which_collection() {
	for (product, said) in [
		("", "`Team`, `Blog Posts`"),
		(r#"collection="News""#, "`News`"),
	] {
		transport(&MockWebflow::new())
			.run(&scene(product), async move |scene| {
				let articles = scene.handle::<ArticleSite>().await?;
				articles
					.list(None)
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains(said);
				OK
			})
			.await
			.unwrap();
	}
}

fn response_id(index: usize) -> FormResponseId {
	FormResponseId::parse(&format!("6321ca84df3949bfc675{index:04x}")).unwrap()
}

#[beet::test(timeout_ms = 60_000)]
async fn answers_forms() {
	let mock = MockWebflow::new();
	let submitted = {
		let site = mock.site();
		let whole = &site.submissions[MANY - 1 - WHOLE];
		Timestamp::parse_rfc3339(whole["dateSubmitted"].as_str().unwrap())
			.unwrap()
	};
	let ids = FormMockIds {
		form: FormId::parse(FORM).unwrap(),
		title: "Workshop enquiry".into(),
		questions: [
			("660d5bcc9c0772150459dfb1", FormMockKind::Text),
			("589a331aa51e760df7ccb89d", FormMockKind::Email),
			("589a331aa51e760df7ccb89e", FormMockKind::Text),
			("589a331aa51e760df7ccb89f", FormMockKind::Number),
			("589a331aa51e760df7ccb8a0", FormMockKind::Number),
			("589a331aa51e760df7ccb8a1", FormMockKind::Text),
			("589a331aa51e760df7ccb8a2", FormMockKind::Other),
		]
		.into_iter()
		.map(|(question, kind)| (QuestionId::parse(question).unwrap(), kind))
		.collect(),
		responses: (0..MANY).map(response_id).collect(),
		whole: FormResponse {
			id: response_id(WHOLE),
			form: FormId::parse(FORM).unwrap(),
			submitted,
			answers: Map::new([
				("660d5bcc9c0772150459dfb1", Value::from("Sarah")),
				("589a331aa51e760df7ccb89d", "sarah@example.com".into()),
				("589a331aa51e760df7ccb89e", "+61 2 5550 0100".into()),
				("589a331aa51e760df7ccb89f", Value::Float(4.)),
				("589a331aa51e760df7ccb8a0", "a few".into()),
				(
					"589a331aa51e760df7ccb8a2",
					Value::Map(Map::new([(
						"url",
						Value::from("https://example.com/plan.pdf"),
					)])),
				),
				("Old Question", "Yes".into()),
			]),
		},
		files: None,
		other: FormId::parse(OTHER).unwrap(),
		missing: FormId::parse("589a331aa51e760df7ccffff").unwrap(),
		missing_response: response_id(MANY),
	};
	transport(&mock)
		.run(&scene(""), async move |scene| {
			let forms = scene.handle::<Forms>().await?;
			// one of another form's is none of this one's
			forms
				.response(FormId::parse(OTHER)?, response_id(WHOLE))
				.await?
				.xpect_none();
			Forms::run(forms, scene.mock.clone(), ids).await
		})
		.await
		.unwrap();
}

#[beet::test(timeout_ms = 60_000)]
async fn feeds_its_changes() {
	let every = format!(r#"{BLOG} watch=["articles", "form-responses"]"#);
	let named = format!(r#"{every} forms=["{OTHER}", "{FORM}"]"#);
	for (product, resource) in [
		(&every, WebflowClient::ARTICLES),
		(&every, WebflowClient::RESPONSES),
		(&named, WebflowClient::RESPONSES),
	] {
		transport(&MockWebflow::new())
			.run(&scene(product), async move |scene| {
				let feed = scene.feed(resource).await?;
				ChangeChecks::new(&scene.mock).feed(&feed).await
			})
			.await
			.unwrap();
	}
}

/// The site's listing holds submissions of no form, and a total that lags.
#[beet::test(timeout_ms = 60_000)]
async fn hears_every_submission_of_the_site() {
	let mock = MockWebflow::new();
	let account = mock.clone();
	transport(&mock)
		.run(&scene(r#"watch=["form-responses"]"#), async move |scene| {
			let feed = scene.feed(WebflowClient::RESPONSES).await?;
			feed.pass().await?.landed.xpect_eq(0);
			{
				let mut site = account.site();
				site.cached_total = Some(100);
				// listed last, on the third page
				site.submit(
					"6321ca84df3949bfc675fff0".into(),
					Timestamp::now(),
				);
				let newest = site.submissions.remove(0);
				site.submissions.push(newest.clone());
				let mut formless = newest;
				formless["id"] = json!("6321ca84df3949bfc675fff1");
				formless.as_object_mut().unwrap().remove("formId");
				site.submissions.insert(0, formless);
			}
			feed.pass().await?.landed.xpect_eq(1);
			OK
		})
		.await
		.unwrap();
}

/// A delivery of `payload`, signed at `time` by the key of `signer`.
fn delivery(
	trigger: &str,
	payload: Json,
	signer: &str,
	time: Timestamp,
) -> Request {
	let body =
		json!({ "triggerType": trigger, "payload": payload }).to_string();
	let mac = HmacSha256::sign(
		MockSite::webhook_key(signer).as_bytes(),
		format!("{}:{body}", time.millis()).as_bytes(),
	);
	Request::post(HOOK_URL)
		.with_header_raw("x-webflow-timestamp", &time.millis().to_string())
		.with_header_raw("x-webflow-signature", &digest_ext::to_hex(&mac))
		.with_body(body)
}

/// By the [examples](https://developers.webflow.com/data/reference/webhooks/events/form-submission)
/// of each event.
fn told_submission(form: &str) -> Json {
	json!({
		"name": "Workshop enquiry",
		"siteId": SITE,
		"data": { "Name": "Arthur" },
		"submittedAt": "2027-03-01T09:30:00.000Z",
		"id": "6321ca84df3949bfc6752327",
		"formId": form,
		"formElementId": "4e038d2c-6a1e-4953-7be9-a59a2b453177",
	})
}

/// What is told of one taken from the live site or deleted, by the
/// [examples](https://developers.webflow.com/data/reference/all-events).
fn told_gone(collection: &str) -> Json {
	let item = told_item(collection);
	json!({
		"id": item["id"],
		"siteId": SITE,
		"workspaceId": "580e63fc8c9a982ac9b8b740",
		"collectionId": collection,
	})
}

/// A localized item as it is told when created, its locales by place and no id
/// beside them, by the same examples.
fn told_locales(collection: &str) -> Json {
	json!({
		"siteId": SITE,
		"workspaceId": "580e63fc8c9a982ac9b8b740",
		"collectionId": collection,
		"fieldData": { "0": {
			"_id": "42b720ef280c7a7a3be80000",
			"name": "New Item",
			"slug": "new-item",
		}},
	})
}

fn told_item(collection: &str) -> Json {
	let mut told = MockWebflow::new().site().items[0].json();
	for time in ["lastPublished", "lastUpdated", "createdOn"] {
		told[time] = json!("2027-03-01T09:30:00.000Z");
	}
	told["siteId"] = json!(SITE);
	told["collectionId"] = json!(collection);
	told
}

/// A webhook for each event, each believed by its own key.
#[beet::test(timeout_ms = 60_000)]
async fn hears_of_changes() {
	let mock = MockWebflow::new();
	mock.site().webhooks.push(json!({
		"id": "another",
		"triggerType": "form_submission",
		"url": "https://another.example.com/changes/hook/webflow",
	}));
	let account = mock.clone();
	let product = format!(
		r#"{BLOG} watch=["articles", "form-responses"] forms=["{FORM}"]"#
	);
	transport(&mock)
		.run(&scene(&product), async move |scene| {
			let hook = scene.hook().await?;
			let count = || account.site().webhooks.len();
			// 1. one of each, however often it is asked for
			for _ in 0..2 {
				hook.register(Url::parse("https://example.com")?).await?;
				count().xpect_eq(7);
			}
			// 2. believed by its own key alone, and not for long
			let now = Timestamp::now();
			let submission = || told_submission(FORM);
			const SUBMITTED: &str = "form_submission";
			ChangeChecks::new(&scene.mock)
				.hook(&hook, MockDeliveries {
					good: delivery(SUBMITTED, submission(), SUBMITTED, now),
					old: Some(delivery(
						SUBMITTED,
						submission(),
						SUBMITTED,
						now - Duration::from_secs(600),
					)),
				})
				.await?;
			let (parts, body) = delivery(
				SUBMITTED,
				submission(),
				"collection_item_changed",
				now,
			)
			.into_parts();
			hook.deliver(&parts, &body.into_bytes().await?, now)
				.await?
				.xpect_none();
			// 3. each a change of its own, and none that is not watched
			let landed = async |resource: &str| -> Result<u64> {
				scene.feed(resource).await?.pass().await?.landed.xok()
			};
			let before = landed(WebflowClient::RESPONSES).await?;
			let articles = landed(WebflowClient::ARTICLES).await?;
			for (trigger, payload) in [
				(SUBMITTED, told_submission(OTHER)),
				("collection_item_created", told_item(TEAM)),
				("collection_item_created", told_item(POSTS)),
				// the same change, told twice
				("collection_item_published", told_item(POSTS)),
				("collection_item_unpublished", told_gone(POSTS)),
				("collection_item_deleted", told_gone(POSTS)),
				// which only says to look
				("collection_item_created", told_locales(POSTS)),
			] {
				let (parts, body) =
					delivery(trigger, payload, trigger, now).into_parts();
				hook.deliver(&parts, &body.into_bytes().await?, now)
					.await?
					.is_some()
					.xpect_true();
			}
			landed(WebflowClient::RESPONSES).await?.xpect_eq(before);
			landed(WebflowClient::ARTICLES)
				.await?
				.xpect_eq(articles + 3);
			// 4. its own gone, and another's let be
			hook.unregister().await?;
			count().xpect_eq(1);
			// 5. and none kept that nothing could prove
			account.site().gives_keys = false;
			hook.register(Url::parse("https://example.com")?)
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("no key");
			count().xpect_eq(1);
			OK
		})
		.await
		.unwrap();
}
