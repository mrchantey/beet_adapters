//! [`ArticleSite`] over a site's posts, by its reference of
//! [posts](https://developer.wordpress.org/rest-api/reference/posts/) and what
//! its [controller](https://developer.wordpress.org/reference/classes/wp_rest_posts_controller/)
//! does with each.
use crate::product::*;
use crate::slug::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

impl WordPressSite {
	/// The post of this id its user may edit, `None` for one in the trash too.
	async fn held(&self, id: &ArticleId) -> Result<Option<WirePost>> {
		let request = Request::get(Self::address(id)?)
			.with_param("context", "edit")
			.with_param("_fields", WirePost::FIELDS);
		match self.api.send("read post", request, Resend::Safe).await {
			Err(err)
				if err.downcast_ref::<ApiError>().is_some_and(|err| {
					err.failure.kind == ApiFailureKind::NotFound
				}) =>
			{
				None.xok()
			}
			response => response?
				.json::<WirePost>()?
				.xsome()
				.filter(|post| post.status != WirePost::TRASHED)
				.xok(),
		}
	}

	/// [`Self::held`], an error for `action` where there is none.
	async fn there(&self, action: &str, id: &ArticleId) -> Result<WirePost> {
		self.held(id).await?.ok_or_else(|| {
			Self::failure(
				action,
				ApiFailureKind::NotFound,
				format!("there is no post `{id}`, or it is in the trash"),
			)
		})
	}

	fn address(id: &ArticleId) -> Result<Url> {
		if !id.as_str().chars().all(|char| char.is_ascii_digit()) {
			bevybail!("`{id}` is no post of WordPress's, ie `12`");
		}
		Url::parse("posts")?.push(id.as_str()).xok()
	}

	/// Write these fields of a post, to the same end however often it is
	/// asked.
	async fn write(
		&self,
		action: &'static str,
		id: &ArticleId,
		fields: &Json,
	) -> Result<WirePost> {
		let request = Request::post(Self::address(id)?)
			.with_param("_fields", WirePost::FIELDS)
			.with_json_body(fields)?;
		let response = self.api.send(action, request, Resend::Safe).await?;
		match response.json::<WirePost>() {
			Ok(post) => post.xok(),
			// it was written, so what it is now is read
			Err(_) => self.there(action, id).await,
		}
	}

	/// Refuse a reply holding another slug or cover than was sent, WordPress
	/// having saved the post all the same and said nothing: it clears the slug
	/// of a pending post saved by one who may not publish, by
	/// [`wp_insert_post`](https://developer.wordpress.org/reference/functions/wp_insert_post/),
	/// and passes over a cover it has not got, by
	/// [`update_item`](https://developer.wordpress.org/reference/classes/wp_rest_posts_controller/update_item/).
	fn require_kept(
		action: &str,
		article: &Article,
		post: &WirePost,
	) -> Result {
		let slug = PostSlug::read(&post.slug);
		let has_lost_cover = article.cover.as_ref().is_some_and(|cover| {
			cover.id.as_str() != post.featured_media.to_string()
		});
		let lost = if slug != article.slug {
			format!("at `{slug}`, not `{}`", article.slug)
		} else if has_lost_cover {
			"without its cover".to_string()
		} else {
			return OK;
		};
		Err(Self::failure(
			action,
			ApiFailureKind::Invalid,
			format!("post `{}` was saved {lost}", post.id),
		))
	}

	/// The fields of a post that are this article's, each sent whether or not
	/// there is one, so an update replaces them all.
	fn fields(article: &Article) -> Result<Json> {
		let cover = match &article.cover {
			None => 0,
			Some(cover) => cover.id.parse::<u64>().map_err(|_| {
				bevyhow!("`{}` is no image of this site's", cover.id)
			})?,
		};
		let text = |text: &Option<String>| {
			html_ext::escape_xml_text(text.as_deref().unwrap_or_default())
		};
		json!({
			"slug": PostSlug::parse(&article.slug)?.as_str(),
			"title": text(&article.meta.title),
			"excerpt": text(&article.meta.description),
			"content": Self::block(&article.body_html),
			"featured_media": cover,
		})
		.xok()
	}

	/// HTML as a block of its own, by the
	/// [markup of one](https://developer.wordpress.org/block-editor/getting-started/fundamentals/markup-representation-block/).
	/// Outside of one each line break would be shown as
	/// [`<br />`](https://developer.wordpress.org/reference/functions/wpautop/).
	fn block(html: &str) -> String {
		format!("<!-- wp:html -->\n{html}\n<!-- /wp:html -->")
	}

	/// Refuse a slug another post has, which WordPress would number, ie
	/// `open-day-2`, and say nothing. One its user may not edit is counted
	/// though never listed.
	async fn require_free(&self, action: &str, slug: &str) -> Result {
		let request = Request::get("posts")
			.with_param("slug", slug)
			.with_param("status", WirePost::ANY)
			.with_param("per_page", "1")
			.with_param("_fields", "id");
		let response = self.api.send(action, request, Resend::Safe).await?;
		response.json::<Vec<Json>>()?;
		match Self::count(action, &response, "x-wp-total")? {
			0 => OK,
			_ => Err(Self::failure(
				action,
				ApiFailureKind::Conflict,
				format!("another post is already at `{slug}`"),
			)),
		}
	}

	async fn create_post(&self, article: Article) -> Result<ArticleEntry> {
		const ACTION: &str = "create post";
		let mut fields = Self::fields(&article)?;
		fields["status"] = json!(WirePost::DRAFT);
		self.require_free(ACTION, &article.slug).await?;
		let request = Request::post("posts")
			.with_param("_fields", WirePost::FIELDS)
			.with_json_body(&fields)?;
		let post = self
			.api
			.send(ACTION, request, Resend::Once {
				look: "look among the site's drafts",
			})
			.await?
			.json::<WirePost>()?;
		Self::require_kept(ACTION, &article, &post)?;
		post.entry()
	}

	async fn update_post(
		&self,
		id: ArticleId,
		article: Article,
	) -> Result<ArticleEntry> {
		const ACTION: &str = "update post";
		let fields = Self::fields(&article)?;
		let held = self.there(ACTION, &id).await?;
		if PostSlug::read(&held.slug) != article.slug {
			self.require_free(ACTION, &article.slug).await?;
		}
		let post = self.write(ACTION, &id, &fields).await?;
		Self::require_kept(ACTION, &article, &post)?;
		post.entry()
	}

	/// The status asked for is not the last word: WordPress publishes a post by
	/// its date, a minute ahead of now being later, by
	/// [`wp_insert_post`](https://developer.wordpress.org/reference/functions/wp_insert_post/).
	async fn publish_post(
		&self,
		id: ArticleId,
		time: PublishTime,
	) -> Result<ArticleEntry> {
		const ACTION: &str = "publish post";
		let held = self.there(ACTION, &id).await?;
		let fields = match time {
			PublishTime::Now if held.status == WirePost::PUBLISHED => {
				return held.entry();
			}
			// one waiting for a day goes out now, and one that was out before
			// keeps the day it had
			PublishTime::Now => {
				let is_later = held.status == WirePost::SCHEDULED
					|| held
						.date_gmt
						.is_some_and(|date| date.0 > Timestamp::now());
				match is_later {
					true => json!({
						"status": WirePost::PUBLISHED,
						"date_gmt": null,
					}),
					false => json!({ "status": WirePost::PUBLISHED }),
				}
			}
			PublishTime::At(_) if held.is_out() => {
				return Err(Self::failure(
					ACTION,
					ApiFailureKind::Conflict,
					"it is already published, and giving it a time would take \
					 it from its readers until then: unpublish it first",
				));
			}
			PublishTime::At(time) => json!({
				"status": WirePost::SCHEDULED,
				"date_gmt": time.format_iso8601_secs(),
			}),
		};
		self.write(ACTION, &id, &fields).await?.entry()
	}

	async fn unpublish_post(&self, id: ArticleId) -> Result<ArticleEntry> {
		const ACTION: &str = "unpublish post";
		let held = self.there(ACTION, &id).await?;
		let fields = match held.status.as_str() {
			WirePost::DRAFT => return held.entry(),
			// or whoever publishes it by hand would find it waiting
			WirePost::SCHEDULED => json!({
				"status": WirePost::DRAFT,
				"date_gmt": null,
			}),
			_ => json!({ "status": WirePost::DRAFT }),
		};
		self.write(ACTION, &id, &fields).await?.entry()
	}

	/// To the trash, never for good. One there already is done.
	async fn remove_post(&self, id: ArticleId) -> Result {
		let request =
			Request::delete(Self::address(&id)?).with_param("_fields", "id");
		match self.api.send("trash post", request, Resend::Safe).await {
			Err(err)
				if err.downcast_ref::<ApiError>().is_some_and(|err| {
					err.failure.code == "rest_already_trashed"
				}) =>
			{
				OK
			}
			response => response.map(|_| ()),
		}
	}

	/// The file as the body, by
	/// [`upload_from_data`](https://developer.wordpress.org/reference/classes/wp_rest_attachments_controller/upload_from_data/).
	/// Its alternative text is sent as HTML, any markup in it being dropped.
	async fn upload(
		&self,
		image: MediaBytes,
		alt_text: String,
	) -> Result<ArticleImage> {
		const ACTION: &str = "upload image";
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
		let request = Request::post("media")
			.with_param("alt_text", &html_ext::escape_xml_text(&alt_text))
			.with_param("_fields", WireMedia::FIELDS)
			.with_header_raw("content-type", media_type.as_str())
			.with_header_raw(
				"content-disposition",
				&format!("attachment; filename=\"image.{extension}\""),
			)
			.with_body(image.bytes().to_vec());
		self.api
			.send(ACTION, request, Resend::Once {
				look: "look in the site's media library",
			})
			.await?
			.json::<WireMedia>()?
			.image()
	}
}

impl ArticleProvider for WordPressSite {
	fn lacks(&self, _: ArticleAbility) -> Option<&'static str> { None }

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<ArticleEntry>> {
		let this = self.clone();
		Box::pin(async move {
			let page = match &page {
				None => 1,
				Some(page) => page.as_str().parse::<u32>().map_err(|_| {
					bevyhow!("`{}` is no page of WordPress's", page.as_str())
				})?,
			};
			let (posts, next) = this
				.posts("list posts", WirePost::ANY, "id", None, page)
				.await?;
			Paged {
				items: posts
					.into_iter()
					.map(WirePost::entry)
					.collect::<Result<_>>()?,
				next: next.map(|page| PageCursor::new(page.to_string())),
			}
			.xok()
		})
	}

	fn get(&self, id: ArticleId) -> Reply<Option<ArticleEntry>> {
		let this = self.clone();
		Box::pin(async move {
			this.held(&id).await?.map(WirePost::entry).transpose()
		})
	}

	fn create(&self, article: Article, _: CallToken) -> Reply<ArticleEntry> {
		let this = self.clone();
		Box::pin(async move { this.create_post(article).await })
	}

	fn update(&self, id: ArticleId, article: Article) -> Reply<ArticleEntry> {
		let this = self.clone();
		Box::pin(async move { this.update_post(id, article).await })
	}

	fn publish(&self, id: ArticleId, time: PublishTime) -> Reply<ArticleEntry> {
		let this = self.clone();
		Box::pin(async move { this.publish_post(id, time).await })
	}

	fn unpublish(&self, id: ArticleId) -> Reply<ArticleEntry> {
		let this = self.clone();
		Box::pin(async move { this.unpublish_post(id).await })
	}

	fn remove(&self, id: ArticleId) -> Reply {
		let this = self.clone();
		Box::pin(async move { this.remove_post(id).await })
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
