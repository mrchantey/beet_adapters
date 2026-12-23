//! [`ArticleSite`] over the items of a collection, by
//! [Publishing with the CMS API](https://developers.webflow.com/data/docs/working-with-the-cms/publishing).
use crate::blog::*;
use crate::client::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

impl WebflowClient {
	/// One that waits for the whole site to be published.
	const QUEUED: &'static str = "queued";
	/// One put away, which leaves the site as all of it is next published.
	const ARCHIVED: &'static str = "archived";

	/// An item as an article. One that was out and is a draft now is either
	/// taken from readers or has changes of its own held back, and only whether
	/// it is live tells which.
	async fn entry(&self, blog: &Blog, item: WireItem) -> Result<ArticleEntry> {
		let state = match (item.is_archived, item.last_published.is_some()) {
			(true, _) => ArticleState::Unknown(Self::ARCHIVED.into()),
			(_, true)
				if !item.is_draft || self.is_live(blog, &item).await? =>
			{
				ArticleState::Published
			}
			(_, false) if !item.is_draft => {
				ArticleState::Unknown(Self::QUEUED.into())
			}
			_ => ArticleState::Unpublished,
		};
		ArticleEntry {
			id: ArticleId::parse(&item.id)?,
			title: item.field_data.name,
			url: (state == ArticleState::Published)
				.then(|| blog.address(&item.field_data.slug)),
			slug: item.field_data.slug,
			state,
			updated: item.last_updated.0,
		}
		.xok()
	}

	async fn is_live(&self, blog: &Blog, item: &WireItem) -> Result<bool> {
		let request = Request::get(blog.path(&[&item.id, "live"]));
		let answer = self
			.api
			.send("read live article", request, Resend::Safe)
			.await;
		Self::found(answer)?.is_some().xok()
	}

	async fn held(
		&self,
		blog: &Blog,
		id: &ArticleId,
	) -> Result<Option<WireItem>> {
		let request = Request::get(blog.path(&[id.as_str()]));
		let answer = self.api.send("read article", request, Resend::Safe).await;
		Self::found(answer)?
			.map(|response| response.json::<WireItem>())
			.transpose()
	}

	/// [`Self::held`], an error for `action` where there is none.
	async fn there(
		&self,
		blog: &Blog,
		action: &str,
		id: &ArticleId,
	) -> Result<WireItem> {
		self.held(blog, id).await?.ok_or_else(|| {
			Self::failure(
				action,
				ApiFailureKind::NotFound,
				format!("there is no article `{id}`"),
			)
		})
	}

	/// What came after an act that went through, a failure of it being no word
	/// of the act's.
	fn went_through<T>(action: &str, answer: Result<T>) -> Result<T> {
		answer.map_err(|err| {
			Self::failure(
				action,
				ApiFailureKind::OutcomeUnknown,
				format!(
					"Webflow took it, and then how it stands could not be \
					 settled, so read the article: {err}"
				),
			)
		})
	}

	/// The article as it is now, an act of ours having gone through.
	async fn after(
		&self,
		blog: &Blog,
		action: &str,
		id: &ArticleId,
	) -> Result<ArticleEntry> {
		let answer = match self.there(blog, action, id).await {
			Ok(item) => self.entry(blog, item).await,
			Err(err) => Err(err),
		};
		Self::went_through(action, answer)
	}

	/// A write of `body` to `path`, to the same end however often it is asked.
	/// One naming an image that will not load is refused whole, which Webflow
	/// would leave out and say nothing.
	fn write(path: Url, body: &Json) -> Result<Request> {
		Request::patch(path)
			.with_param("skipInvalidFiles", "false")
			.with_json_body(body)
	}

	/// Refuse a slug another article has.
	async fn require_free(
		&self,
		blog: &Blog,
		action: &str,
		slug: &str,
	) -> Result {
		let request = Request::get(blog.path(&[]))
			.with_param("slug", slug)
			.with_param("limit", "1");
		let found = self
			.api
			.send(action, request, Resend::Safe)
			.await?
			.json::<WireItems>()?;
		// whatever the filter lets by
		match found.items.iter().any(|item| item.field_data.slug == slug) {
			false => OK,
			true => Err(Self::failure(
				action,
				ApiFailureKind::Conflict,
				format!("another article is already at `{slug}`"),
			)),
		}
	}

	async fn create_article(&self, article: Article) -> Result<ArticleEntry> {
		const ACTION: &str = "create article";
		let blog = self.blog().await?;
		let fields = blog.fields(&article)?;
		self.require_free(&blog, ACTION, &article.slug).await?;
		let request = Request::post(blog.path(&["insert"]))
			.with_param("skipInvalidFiles", "false")
			.with_json_body(&json!({
				"items": [{
					"isArchived": false,
					"isDraft": true,
					"fieldData": fields,
				}],
			}))?;
		let created = self
			.api
			.send(ACTION, request, Resend::Once {
				look: "look among the collection's drafts",
			})
			.await?
			.json::<WireCreated>()?
			.items
			.into_iter()
			.next()
			.ok_or_else(|| {
				Self::failure(
					ACTION,
					ApiFailureKind::OutcomeUnknown,
					"Webflow took it and did not say what it made of it: look \
					 among the collection's drafts",
				)
			})?;
		Self::went_through(ACTION, self.entry(&blog, created).await)
	}

	/// One that is out is written where readers see it, and any other where
	/// they do not.
	async fn update_article(
		&self,
		id: ArticleId,
		article: Article,
	) -> Result<ArticleEntry> {
		const ACTION: &str = "update article";
		let blog = self.blog().await?;
		let fields = blog.fields(&article)?;
		let item = self.there(&blog, ACTION, &id).await?;
		if item.field_data.slug != article.slug {
			self.require_free(&blog, ACTION, &article.slug).await?;
		}
		let (is_archived, is_draft) = (item.is_archived, item.is_draft);
		let request = match self.entry(&blog, item).await?.state {
			ArticleState::Published => Self::write(
				blog.path(&[id.as_str(), "live"]),
				&json!({ "fieldData": fields }),
			)?,
			_ => Self::write(
				blog.path(&[id.as_str()]),
				&json!({
					"isArchived": is_archived,
					"isDraft": is_draft,
					"fieldData": fields,
				}),
			)?,
		};
		let response = self.api.send(ACTION, request, Resend::Safe).await?;
		match response.json::<WireItem>() {
			Ok(item) => {
				Self::went_through(ACTION, self.entry(&blog, item).await)
			}
			// it was written, so what it is now is read
			Err(_) => self.after(&blog, ACTION, &id).await,
		}
	}

	async fn publish_article(&self, id: ArticleId) -> Result<ArticleEntry> {
		const ACTION: &str = "publish article";
		let blog = self.blog().await?;
		let item = self.there(&blog, ACTION, &id).await?;
		let is_out = !item.is_draft
			&& !item.is_archived
			&& item
				.last_published
				.is_some_and(|published| published >= item.last_updated);
		if is_out {
			return self.entry(&blog, item).await;
		}
		if item.is_archived {
			let body = json!({ "isArchived": false });
			let request = Self::write(blog.path(&[id.as_str()]), &body)?;
			self.api.send(ACTION, request, Resend::Safe).await?;
		}
		let request = Request::post(blog.path(&["publish"]))
			.with_json_body(&json!({ "itemIds": [id.as_str()] }))?;
		let response = self.api.send(ACTION, request, Resend::Safe).await?;
		// one reply may be both a success and a refusal, and one that will not
		// read leaves the article to say
		let answer = response.json::<WirePublished>().unwrap_or_default();
		let is_published = answer
			.published_item_ids
			.iter()
			.any(|item| item == id.as_str());
		if !is_published && !answer.errors.is_empty() {
			let errors = answer
				.errors
				.iter()
				.map(|error| match error.as_str() {
					Some(text) => text.to_string(),
					None => error.to_string(),
				})
				.collect::<Vec<_>>()
				.join("; ");
			return Err(Self::failure(
				ACTION,
				ApiFailureKind::Invalid,
				format!("Webflow did not publish it: {errors}"),
			));
		}
		self.after(&blog, ACTION, &id).await
	}

	/// Take an item from the live site, done where it is not there.
	async fn take_down(
		&self,
		blog: &Blog,
		action: &str,
		item: &WireItem,
	) -> Result {
		if item.last_published.is_none() {
			return OK;
		}
		let request = Request::delete(blog.path(&[&item.id, "live"]));
		Self::found(self.api.send(action, request, Resend::Safe).await)?;
		OK
	}

	async fn unpublish_article(&self, id: ArticleId) -> Result<ArticleEntry> {
		const ACTION: &str = "unpublish article";
		let blog = self.blog().await?;
		let item = self.there(&blog, ACTION, &id).await?;
		self.take_down(&blog, ACTION, &item).await?;
		// what went with the site would come back with it
		let item =
			Self::went_through(ACTION, self.there(&blog, ACTION, &id).await)?;
		if !item.is_draft {
			let body = json!({ "isDraft": true });
			let request = Self::write(blog.path(&[id.as_str()]), &body)?;
			let answer = self.api.send(ACTION, request, Resend::Safe).await;
			Self::went_through(ACTION, answer)?;
			return self.after(&blog, ACTION, &id).await;
		}
		Self::went_through(ACTION, self.entry(&blog, item).await)
	}

	/// For good: Webflow keeps none removed. One gone already is as asked.
	async fn remove_article(&self, id: ArticleId) -> Result {
		const ACTION: &str = "remove article";
		let blog = self.blog().await?;
		let Some(item) = self.held(&blog, &id).await? else {
			return OK;
		};
		// or readers might keep what nobody could find to take down
		self.take_down(&blog, ACTION, &item).await?;
		let request = Request::delete(blog.path(&[id.as_str()]));
		let answer = self.api.send(ACTION, request, Resend::Safe).await;
		match item.last_published {
			None => Self::found(answer)?,
			Some(_) => Self::went_through(ACTION, Self::found(answer))?,
		};
		OK
	}

	/// In three steps, by
	/// [Working with Assets](https://developers.webflow.com/data/docs/working-with-assets):
	/// what it is, its bytes, then the words for it.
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
		// 1. what it is
		let hash = digest_ext::hex::<md5::Md5>(image.bytes());
		let name = format!("image-{}.{extension}", &hash[..12]);
		let request = Request::post(self.site_path(&["assets"]).await?)
			.with_json_body(&json!({ "fileName": name, "fileHash": hash }))?;
		let asset = self
			.api
			.send(ACTION, request, Resend::Once {
				look: "look in the site's assets",
			})
			.await?
			.json::<WireNewAsset>()?;
		// 2. its bytes, to where Webflow keeps them, the file after every field
		let form = asset
			.upload_details
			.iter()
			.fold(Multipart::default(), |form, (name, value)| {
				form.with_part(MultipartPart::field(name.as_str(), value))
			})
			.with_part(
				MultipartPart::new(image)
					.with_name("file")
					.with_filename(name),
			);
		let (content_type, body) = form.encode_form();
		let request = Request::post(Url::parse_absolute(&asset.upload_url)?)
			.with_header_raw("content-type", &content_type)
			.with_body(body);
		self.files.send(ACTION, request, Resend::Safe).await?;
		// 3. the words for it
		let request =
			Request::patch(Url::coerce("assets").push(asset.id.as_str()))
				.with_json_body(&json!({ "altText": alt_text }))?;
		let asset = self
			.api
			.send(ACTION, request, Resend::Safe)
			.await?
			.json::<WireAsset>()?;
		ArticleImage {
			id: asset.id,
			url: Url::parse_absolute(&asset.hosted_url)?,
			alt_text: asset.alt_text.unwrap_or_default(),
		}
		.xok()
	}
}

impl ArticleProvider for WebflowClient {
	fn lacks(&self, ability: ArticleAbility) -> Option<&'static str> {
		match ability {
			ArticleAbility::Schedule => {
				Some("webflow lets only its editor schedule an item")
			}
			ArticleAbility::Summary | ArticleAbility::Cover => None,
		}
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<ArticleEntry>> {
		let this = self.clone();
		Box::pin(async move {
			let blog = this.blog().await?;
			let offset = Self::offset(page.as_ref())?;
			let found = this.items("createdOn", None, offset).await?;
			let next = found.pagination.next(found.items.len());
			let mut items = Vec::with_capacity(found.items.len());
			for item in found.items {
				items.push(this.entry(&blog, item).await?);
			}
			Paged {
				items,
				next: next.map(|next| PageCursor::new(next.to_string())),
			}
			.xok()
		})
	}

	fn get(&self, id: ArticleId) -> Reply<Option<ArticleEntry>> {
		let this = self.clone();
		Box::pin(async move {
			let blog = this.blog().await?;
			match this.held(&blog, &id).await? {
				Some(item) => this.entry(&blog, item).await?.xsome(),
				None => None,
			}
			.xok()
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
		match time {
			PublishTime::Now => {
				Box::pin(async move { this.publish_article(id).await })
			}
			PublishTime::At(_) => {
				Unsupported::reply(self, ArticleAbility::Schedule)
			}
		}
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
