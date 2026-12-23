//! [`ArticleSite`] over a site's blog: its
//! [draft posts](https://dev.wix.com/docs/api-reference/business-solutions/blog/draft-posts/introduction),
//! which hold what is written, and its
//! [posts](https://dev.wix.com/docs/api-reference/business-solutions/blog/posts-stats/post-object),
//! which are what readers see. A post and its draft share an id.
use crate::product::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// What readers see.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WirePost {
	pub id: SmolStr,
	title: Option<SmolStr>,
	slug: Option<SmolStr>,
	pub last_published_date: WireTime,
	url: Option<WirePageUrl>,
}

/// What is written, whether or not it is out.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireDraft {
	pub id: SmolStr,
	title: Option<SmolStr>,
	status: SmolStr,
	pub edited_date: WireTime,
	scheduled_publish_date: Option<WireTime>,
	/// As it was asked for, `slugs` holding every one it has had.
	seo_slug: Option<SmolStr>,
	#[serde(default)]
	slugs: Vec<SmolStr>,
	/// Where it will be once it is out.
	url: Option<WirePageUrl>,
}

#[derive(Clone, Deserialize)]
struct WirePageUrl {
	base: Option<SmolStr>,
	path: Option<SmolStr>,
}

#[derive(Deserialize)]
struct WireOnePost {
	post: WirePost,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireOneDraft {
	draft_post: WireDraft,
}

/// An article as either tells of it, by the one readers see where there is one.
#[derive(Clone)]
enum HeldArticle {
	Out(WirePost),
	Draft(WireDraft),
}

impl WirePageUrl {
	fn read(self) -> Option<Url> {
		let address =
			format!("{}{}", self.base?.trim_end_matches('/'), self.path?);
		Url::parse(&address).ok().filter(Url::is_external)
	}
}

impl WirePost {
	fn entry(self) -> Result<ArticleEntry> {
		ArticleEntry {
			id: ArticleId::parse(&self.id)?,
			title: self.title.unwrap_or_default(),
			slug: self.slug.unwrap_or_default(),
			state: ArticleState::Published,
			url: self.url.and_then(WirePageUrl::read),
			updated: self.last_published_date.0,
		}
		.xok()
	}
}

impl WireDraft {
	/// `PUBLISHED` where its [`WirePost`] is not there yet.
	const PUBLISHED: &'static str = "PUBLISHED";

	/// Whether it is in the trash, or a post tells of it instead.
	fn is_elsewhere(&self) -> bool {
		["DELETED", Self::PUBLISHED].contains(&self.status.as_str())
	}

	fn entry(self) -> Result<ArticleEntry> {
		let state = match (self.status.as_str(), self.scheduled_publish_date) {
			("SCHEDULED", Some(time)) => ArticleState::Scheduled(time.0),
			// one a writer asks to have approved is no more out
			("UNPUBLISHED" | "IN_REVIEW", _) => ArticleState::Unpublished,
			(Self::PUBLISHED, _) => ArticleState::Published,
			_ => ArticleState::Unknown(self.status.clone()),
		};
		let is_out = state == ArticleState::Published;
		ArticleEntry {
			id: ArticleId::parse(&self.id)?,
			title: self.title.unwrap_or_default(),
			slug: WireText::read(self.seo_slug)
				.or_else(|| self.slugs.last().cloned())
				.unwrap_or_default(),
			state,
			url: self.url.filter(|_| is_out).and_then(WirePageUrl::read),
			updated: self.edited_date.0,
		}
		.xok()
	}
}

impl HeldArticle {
	fn entry(self) -> Result<ArticleEntry> {
		match self {
			Self::Out(post) => post.entry(),
			Self::Draft(draft) => draft.entry(),
		}
	}

	fn is_out(&self) -> bool {
		match self {
			Self::Out(_) => true,
			Self::Draft(draft) => draft.status == WireDraft::PUBLISHED,
		}
	}

	fn slug(&self) -> Option<&SmolStr> {
		match self {
			Self::Out(post) => post.slug.as_ref(),
			Self::Draft(draft) => draft.seo_slug.as_ref(),
		}
	}
}

/// What a [draft post](https://dev.wix.com/docs/api-reference/business-solutions/blog/draft-posts/create-draft-post)
/// takes of an article, checked before anything is sent.
struct DraftFields {
	fields: Json,
	html: String,
}

impl DraftFields {
	const TITLE: usize = 200;
	const EXCERPT: usize = 500;
	const SLUG: usize = 100;
	const ALT_TEXT: usize = 1_000;
	/// The most HTML
	/// [one conversion](https://dev.wix.com/docs/api-reference/assets/rich-content/ricos-documents/convert-to-ricos-document)
	/// takes.
	const HTML: usize = 30_000;

	/// Each field is sent whether or not there is one, so an update replaces
	/// them all.
	fn read(action: &str, article: Article) -> Result<Self> {
		let refuse = |message: String| {
			WixClient::failure(action, ApiFailureKind::Invalid, message)
		};
		// 1. its slug, no page saying which others Wix would make its own
		let is_plain = !article.slug.is_empty()
			&& article.slug.len() <= Self::SLUG
			&& article.slug.split('-').all(|word| {
				!word.is_empty()
					&& word.chars().all(|char| {
						char.is_ascii_lowercase() || char.is_ascii_digit()
					})
			});
		if !is_plain {
			return Err(refuse(format!(
				"Wix may not keep `{}` as it is: give a slug of at most {} \
				 lowercase letters, digits and dashes between words, ie \
				 `open-day`",
				article.slug,
				Self::SLUG
			)));
		}
		// 2. what has a length of its own
		let title = article.meta.title.unwrap_or_default();
		let excerpt = article.meta.description.unwrap_or_default();
		for (field, text, most) in [
			("title", &title, Self::TITLE),
			("description", &excerpt, Self::EXCERPT),
			("body, as HTML", &article.body_html, Self::HTML),
		] {
			let length = text.chars().count();
			if length > most {
				return Err(refuse(format!(
					"the {field} is {length} characters, and Wix takes {most}"
				)));
			}
		}
		// 3. its cover, none being said or the first of its images would do
		let media = match article.cover {
			Some(cover) => {
				let mut media = json!({
					"wixMedia": { "image": {
						"id": cover.id, "url": cover.url.to_string(),
					} },
					"displayed": true,
					"custom": true,
				});
				if !cover.alt_text.trim().is_empty() {
					media["altText"] = cover
						.alt_text
						.chars()
						.take(Self::ALT_TEXT)
						.collect::<String>()
						.into();
				}
				media
			}
			None => json!({ "displayed": false, "custom": true }),
		};
		Self {
			fields: json!({
				"title": title,
				"excerpt": excerpt,
				"seoSlug": article.slug,
				"media": media,
			}),
			html: article.body_html,
		}
		.xok()
	}

	fn slug(&self) -> &str {
		self.fields["seoSlug"].as_str().unwrap_or_default()
	}

	/// With the body as the blog holds one.
	async fn with_body(mut self, client: &WixClient) -> Result<Json> {
		self.fields["richContent"] = client.to_ricos(&self.html).await?;
		self.fields.xok()
	}
}

/// What to do to a draft post as its fields are
/// [written](https://dev.wix.com/docs/api-reference/business-solutions/blog/draft-posts/update-draft-post).
#[derive(Clone, Copy)]
enum DraftAction {
	Update,
	Publish,
	Schedule(Timestamp),
	RevertToDraft,
	CancelSchedule,
}

impl WixClient {
	const POSTS: &'static str = "blog/v3/posts";
	const DRAFTS: &'static str = "blog/v3/draft-posts";
	const WITH_URL: &'static [(&'static str, &'static str)] =
		&[("fieldsets", "URL")];
	/// What of HTML is kept, each naming a
	/// [part of it](https://dev.wix.com/docs/api-reference/assets/rich-content/skills/ricos-converter-service)
	/// that is dropped where it is not named.
	const PLUGINS: &'static [&'static str] = &[
		"AUDIO",
		"CODE_BLOCK",
		"DIVIDER",
		"EMOJI",
		"FILE",
		"GALLERY",
		"HEADING",
		"HTML",
		"IMAGE",
		"INDENT",
		"LINE_SPACING",
		"LINK",
		"TABLE",
		"TEXT_COLOR",
		"TEXT_HIGHLIGHT",
		"VIDEO",
	];

	fn posts() -> Listing {
		Listing::new("list posts", "blog/v3/posts/query", "id")
			.with("fieldsets", json!(["URL"]))
	}

	fn drafts() -> Listing {
		Listing::new("list draft posts", "blog/v3/draft-posts/query", "id")
			.with("fieldsets", json!(["URL"]))
	}

	/// Every article changed since, drafts then posts, a cursor saying which
	/// it is of.
	pub(crate) async fn articles(
		&self,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Result<Paged<ArticleEntry>> {
		const POSTS: &str = "posts:";
		const DRAFTS: &str = "drafts:";
		let page = page.as_ref().map_or(DRAFTS, PageCursor::as_str);
		let cursor = |kind: &str| {
			let cursor = page.strip_prefix(kind)?;
			Some((!cursor.is_empty()).then(|| PageCursor::new(cursor)))
		};
		let next = |kind: &str, cursor: &str| {
			PageCursor::new(format!("{kind}{cursor}"))
		};
		if let Some(cursor) = cursor(DRAFTS) {
			let listing = Self::drafts().since("editedDate", since);
			let found =
				self.page::<WireDraft>(&listing, cursor.as_ref()).await?;
			return Paged {
				items: found
					.items
					.into_iter()
					.filter(|draft| !draft.is_elsewhere())
					.map(WireDraft::entry)
					.collect::<Result<_>>()?,
				next: match found.next {
					Some(cursor) => next(DRAFTS, cursor.as_str()),
					None => next(POSTS, ""),
				}
				.xsome(),
			}
			.xok();
		}
		let Some(cursor) = cursor(POSTS) else {
			bevybail!("`{page}` is no page of articles");
		};
		let listing = Self::posts().since("lastPublishedDate", since);
		let found = self.page::<WirePost>(&listing, cursor.as_ref()).await?;
		Paged {
			items: found
				.items
				.into_iter()
				.map(WirePost::entry)
				.collect::<Result<_>>()?,
			next: found.next.map(|cursor| next(POSTS, cursor.as_str())),
		}
		.xok()
	}

	/// The article as it now is, `None` for one in the trash too.
	async fn article(&self, id: &ArticleId) -> Result<Option<HeldArticle>> {
		let post = self
			.find::<WireOnePost>(
				"read post",
				Self::POSTS,
				id.as_str(),
				Self::WITH_URL,
			)
			.await?;
		if let Some(found) = post {
			return HeldArticle::Out(found.post).xsome().xok();
		}
		self.find::<WireOneDraft>(
			"read draft post",
			Self::DRAFTS,
			id.as_str(),
			Self::WITH_URL,
		)
		.await?
		.map(|found| found.draft_post)
		.filter(|draft| draft.status != "DELETED")
		.map(HeldArticle::Draft)
		.xok()
	}

	/// [`Self::article`], an error for `action` where there is none.
	async fn article_there(
		&self,
		action: &str,
		id: &ArticleId,
	) -> Result<HeldArticle> {
		self.article(id).await?.ok_or_else(|| {
			Self::failure(
				action,
				ApiFailureKind::NotFound,
				format!("there is no post `{id}`, or it is in the trash"),
			)
		})
	}

	/// The article as a write left it. Wix having taken that write, an error of
	/// the read says nothing of it.
	async fn written(
		&self,
		action: &str,
		id: &ArticleId,
	) -> Result<ArticleEntry> {
		self.article_there(action, id)
			.await
			.and_then(HeldArticle::entry)
			.map_err(|err| {
				Self::failure(
					action,
					ApiFailureKind::OutcomeUnknown,
					format!(
						"Wix took it, and `{id}` could not be read after: \
						 {err}"
					),
				)
			})
	}

	/// Write `fields` of a draft and act on it, to the same end however often
	/// it is asked.
	async fn write_draft(
		&self,
		action: &'static str,
		id: &ArticleId,
		fields: Json,
		act: DraftAction,
	) -> Result {
		let id = Self::checked_id(action, id.as_str())?;
		let mut body = json!({
			"draftPost": fields,
			"action": match act {
				DraftAction::Update => "UPDATE",
				DraftAction::Publish => "UPDATE_PUBLISH",
				DraftAction::Schedule(_) => "UPDATE_SCHEDULE",
				DraftAction::RevertToDraft => "UPDATE_REVERT_TO_DRAFT",
				DraftAction::CancelSchedule => "UPDATE_CANCEL_SCHEDULE",
			},
		});
		if let DraftAction::Schedule(time) = act {
			body["scheduledPublishDate"] = time.format_iso8601().into();
		}
		let request = Request::patch(format!("{}/{id}", Self::DRAFTS))
			.with_json_body(&body)?;
		self.api
			.send(action, request, Self::repeatable())
			.await
			.map(|_| ())
	}

	/// `html` as the blog holds it.
	async fn to_ricos(&self, html: &str) -> Result<Json> {
		#[derive(Deserialize)]
		struct WireConverted {
			document: Json,
		}
		if html.trim().is_empty() {
			return json!({ "nodes": [] }).xok();
		}
		let request = Request::post("ricos/v1/ricos-document/convert/to-ricos")
			.with_json_body(&json!({
				"html": html,
				"options": { "plugins": Self::PLUGINS },
			}))?;
		self.read::<WireConverted>("convert article", request)
			.await?
			.document
			.xok()
	}

	/// Refuse a slug another post is at, which Wix would make its own. That a
	/// draft has it cannot be asked.
	async fn require_free(&self, action: &str, slug: &str) -> Result {
		let listing = Self::posts().sized(1).matching("slug", slug);
		match self
			.page::<WirePost>(&listing, None)
			.await?
			.items
			.is_empty()
		{
			true => OK,
			false => Err(Self::failure(
				action,
				ApiFailureKind::Conflict,
				format!("another post is already at `{slug}`"),
			)),
		}
	}

	async fn create_article(&self, article: Article) -> Result<ArticleEntry> {
		const ACTION: &str = "create draft post";
		let fields = DraftFields::read(ACTION, article)?;
		self.require_free(ACTION, fields.slug()).await?;
		let mut fields = fields.with_body(self).await?;
		if let Some(author) = &self.author {
			fields["memberId"] = json!(author);
		}
		let request = Request::post(Self::DRAFTS).with_json_body(&json!({
			"draftPost": fields,
			"fieldsets": ["URL"],
			"publish": false,
		}))?;
		self.api
			.send(ACTION, request, Resend::Once {
				look: "look among the blog's drafts",
			})
			.await?
			.json::<WireOneDraft>()?
			.draft_post
			.entry()
	}

	async fn update_article(
		&self,
		id: ArticleId,
		article: Article,
	) -> Result<ArticleEntry> {
		const ACTION: &str = "update draft post";
		let fields = DraftFields::read(ACTION, article)?;
		let held = self.article_there(ACTION, &id).await?;
		if held.slug().is_none_or(|slug| slug != fields.slug()) {
			self.require_free(ACTION, fields.slug()).await?;
		}
		let fields = fields.with_body(self).await?;
		let act = match held.is_out() {
			// or readers would go on seeing what it was
			true => DraftAction::Publish,
			false => DraftAction::Update,
		};
		self.write_draft(ACTION, &id, fields, act).await?;
		self.written(ACTION, &id).await
	}

	async fn publish_article(
		&self,
		id: ArticleId,
		time: PublishTime,
	) -> Result<ArticleEntry> {
		const ACTION: &str = "publish draft post";
		let held = self.article_there(ACTION, &id).await?;
		match time {
			// what its writer has changed since is theirs to put out
			PublishTime::Now if held.is_out() => return held.entry(),
			PublishTime::Now => {
				let path = format!(
					"{}/{}/publish",
					Self::DRAFTS,
					Self::checked_id(ACTION, id.as_str())?
				);
				let request = Request::post(path).with_json_body(&json!({}))?;
				self.api.send(ACTION, request, Self::repeatable()).await?;
			}
			PublishTime::At(_) if held.is_out() => {
				return Err(Self::failure(
					ACTION,
					ApiFailureKind::Conflict,
					"it is already published, and giving it a time would take \
					 it from its readers until then: unpublish it first",
				));
			}
			PublishTime::At(time) => {
				let act = DraftAction::Schedule(time);
				self.write_draft(ACTION, &id, json!({}), act).await?;
			}
		}
		self.written(ACTION, &id).await
	}

	async fn unpublish_article(&self, id: ArticleId) -> Result<ArticleEntry> {
		const ACTION: &str = "unpublish post";
		let held = self.article_there(ACTION, &id).await?;
		let is_out = held.is_out();
		let entry = held.entry()?;
		let act = match &entry.state {
			_ if is_out => DraftAction::RevertToDraft,
			ArticleState::Scheduled(_) => DraftAction::CancelSchedule,
			_ => return entry.xok(),
		};
		self.write_draft(ACTION, &id, json!({}), act).await?;
		self.written(ACTION, &id).await
	}

	/// To the trash, never for good. One there already is done.
	async fn remove_article(&self, id: ArticleId) -> Result {
		const ACTION: &str = "remove post";
		let Some(held) = self.article(&id).await? else {
			return OK;
		};
		// 1. one that is out is not deleted, only what was changed of it since
		let is_out = held.is_out();
		if is_out {
			let act = DraftAction::RevertToDraft;
			self.write_draft(ACTION, &id, json!({}), act).await?;
		}
		// 2. its draft
		let path = format!(
			"{}/{}",
			Self::DRAFTS,
			Self::checked_id(ACTION, id.as_str())?
		);
		let answer = self
			.api
			.send(ACTION, Request::delete(path), Self::repeatable())
			.await;
		match Self::found(answer) {
			Ok(_) => OK,
			Err(err) if is_out => Err(Self::failure(
				ACTION,
				ApiFailureKind::OutcomeUnknown,
				format!("it was taken from its readers, and then: {err}"),
			)),
			Err(err) => Err(err),
		}
	}

	/// By an address
	/// [made for it](https://dev.wix.com/docs/api-reference/assets/media/media-manager/files/upload-api),
	/// which is sent no key.
	async fn upload(
		&self,
		image: MediaBytes,
		alt_text: String,
	) -> Result<ArticleImage> {
		const ACTION: &str = "upload image";
		#[derive(Deserialize)]
		#[serde(rename_all = "camelCase")]
		struct WireUpload {
			upload_url: SmolStr,
		}
		#[derive(Deserialize)]
		struct WireUploaded {
			file: WireFile,
		}
		#[derive(Deserialize)]
		struct WireFile {
			id: SmolStr,
			url: SmolStr,
		}
		let media_type = image.media_type();
		let extension = media_type
			.extension()
			.filter(|_| media_type.is_image())
			.ok_or_else(|| {
				Self::failure(
					ACTION,
					ApiFailureKind::Invalid,
					format!("{media_type} is no image"),
				)
			})?;
		// 1. where to send it
		let request = Request::post("site-media/v1/files/generate-upload-url")
			.with_json_body(&json!({
				"mimeType": media_type.as_str(),
				"fileName": format!("image.{extension}"),
				"sizeInBytes": image.bytes().len().to_string(),
				"private": false,
			}))?;
		let address = self.read::<WireUpload>(ACTION, request).await?;
		// 2. the file itself
		let request = Request::put(Url::parse(&address.upload_url)?)
			.with_header_raw("content-type", media_type.as_str())
			.with_body(image.bytes().to_vec());
		let file = self
			.uploads
			.send(ACTION, request, Resend::Once {
				look: "look in the site's media manager",
			})
			.await?
			.json::<WireUploaded>()?
			.file;
		ArticleImage {
			id: file.id,
			url: Url::parse(&file.url)?,
			alt_text,
		}
		.xok()
	}
}

impl ArticleProvider for WixClient {
	fn lacks(&self, _: ArticleAbility) -> Option<&'static str> { None }

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<ArticleEntry>> {
		let this = self.clone();
		Box::pin(async move { this.articles(None, page).await })
	}

	fn get(&self, id: ArticleId) -> Reply<Option<ArticleEntry>> {
		let this = self.clone();
		Box::pin(async move {
			this.article(&id).await?.map(HeldArticle::entry).transpose()
		})
	}

	fn create(&self, article: Article, _: CallToken) -> Reply<ArticleEntry> {
		let this = self.clone();
		Box::pin(async move { this.create_article(article).await })
	}

	fn update(&self, id: ArticleId, article: Article) -> Reply<ArticleEntry> {
		let this = self.clone();
		Box::pin(async move { this.update_article(id, article).await })
	}

	fn publish(&self, id: ArticleId, time: PublishTime) -> Reply<ArticleEntry> {
		let this = self.clone();
		Box::pin(async move { this.publish_article(id, time).await })
	}

	fn unpublish(&self, id: ArticleId) -> Reply<ArticleEntry> {
		let this = self.clone();
		Box::pin(async move { this.unpublish_article(id).await })
	}

	fn remove(&self, id: ArticleId) -> Reply {
		let this = self.clone();
		Box::pin(async move { this.remove_article(id).await })
	}

	fn upload_image(
		&self,
		image: MediaBytes,
		alt_text: String,
	) -> Reply<ArticleImage> {
		let this = self.clone();
		Box::pin(async move { this.upload(image, alt_text).await })
	}
}
