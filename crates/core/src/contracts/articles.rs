//! Articles: a Beet page as another site holds it.
//!
//! The page stays the source, with its [`DocMeta`]. A site takes its title,
//! its description and its image, and the rest stays with the page, tags and
//! authors being the vendor's own lists.
//!
//! The verbs save a document given whole, ie one an agent wrote
//! ([`Article::from_document`]). A page of the scene is saved from code, its
//! caller building the [`Article`] for [`ArticleSite::save`].
use crate::prelude::*;
use beet::prelude::*;

vendor_ids! {
	pub struct ArticleId;
}

/// One blog or collection of articles.
pub trait ArticleProvider: ProductProvider {
	/// What was tried for an ability the product has not got.
	fn lacks(&self, ability: ArticleAbility) -> Option<&'static str>;

	/// Published or not.
	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<ArticleEntry>>;
	fn get(&self, id: ArticleId) -> Reply<Option<ArticleEntry>>;
	/// Unpublished, whatever the vendor's default.
	fn create(&self, article: Article, token: CallToken)
	-> Reply<ArticleEntry>;
	/// Replace every field of [`Article`], keeping its state.
	fn update(&self, id: ArticleId, article: Article) -> Reply<ArticleEntry>;
	/// At a time needs [`ArticleAbility::Schedule`].
	fn publish(&self, id: ArticleId, time: PublishTime) -> Reply<ArticleEntry>;
	/// Take it from readers and keep it.
	fn unpublish(&self, id: ArticleId) -> Reply<ArticleEntry>;
	fn remove(&self, id: ArticleId) -> Reply;
	/// Anyone holding its address can see it.
	fn upload_image(
		&self,
		image: MediaBytes,
		alt_text: String,
	) -> Reply<ArticleImage>;
}

#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Reflect,
)]
pub enum ArticleAbility {
	Schedule,
	/// [`Article::meta`]'s `description` is kept.
	Summary,
	Cover,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct Article {
	/// The last segment of its address, the key it is found again by: the
	/// page's own, and from its title only for a document that is no page.
	pub slug: SmolStr,
	/// The page's. Its `title` is required.
	pub meta: DocMeta,
	/// An HTML fragment, the page's content alone.
	pub body_html: String,
	/// `meta`'s image once uploaded, a vendor wanting its id.
	pub cover: Option<ArticleImage>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ArticleImage {
	pub id: SmolStr,
	pub url: Url,
	pub alt_text: String,
}

/// An image already at the site, a row of the package's tables by site and
/// content id, so a page saved again uploads only what is new.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct UploadedImage {
	pub cid: Cid,
	pub image: ArticleImage,
}

/// The body is not read back, no vendor answering the HTML it was given.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ArticleEntry {
	pub id: ArticleId,
	pub title: SmolStr,
	pub slug: SmolStr,
	pub state: ArticleState,
	pub url: Option<Url>,
	pub updated: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum ArticleState {
	Unpublished,
	Scheduled(Timestamp),
	Published,
	Unknown(SmolStr),
}

contract_handle! {
	/// The blog of the product it was landed by.
	pub struct ArticleSite(ArticleProvider, ArticleAbility);
	fn list(page: Option<PageCursor>) -> Paged<ArticleEntry>;
	fn get(id: ArticleId) -> Option<ArticleEntry>;
	fn unpublish(id: ArticleId) -> ArticleEntry;
	fn remove(id: ArticleId) -> ();
	fn upload_image(image: MediaBytes, alt_text: String) -> ArticleImage;
}

impl ArticleSite {
	/// The article at this slug, published or not.
	pub async fn find(&self, slug: &str) -> Result<Option<ArticleEntry>> {
		let mut page = None;
		loop {
			let listed = self.list(page).await?;
			let found =
				listed.items.into_iter().find(|entry| entry.slug == slug);
			if found.is_some() || listed.next.is_none() {
				return Ok(found);
			}
			page = listed.next;
		}
	}

	/// Update the article at this slug, else create it unpublished. One already
	/// published is refused unless `live`.
	pub async fn save(
		&self,
		article: Article,
		live: bool,
	) -> Result<ArticleEntry> {
		self.require_fields(&article)?;
		let Some(found) = self.find(&article.slug).await? else {
			return self.create(article, CallToken::mint()).await;
		};
		let may_be_read = match &found.state {
			ArticleState::Published | ArticleState::Unknown(_) => true,
			ArticleState::Unpublished | ArticleState::Scheduled(_) => false,
		};
		if may_be_read && !live {
			bevybail!(
				"article `{}` is already published, so saving it changes what \
				 its readers see: save it live to do so",
				found.slug
			);
		}
		self.update(found.id, article).await
	}

	/// [`ArticleProvider::create`], once for each token.
	pub fn create(
		&self,
		article: Article,
		token: CallToken,
	) -> Reply<ArticleEntry> {
		if let Err(err) = self.require_fields(&article) {
			return Box::pin(async move { Err(err) });
		}
		let provider = self.provider.clone();
		let reader = self.provider.clone();
		CallReceipts::once(
			self.receipts.as_ref(),
			"articles/create",
			token,
			article.clone(),
			move |token| provider.create(article, token),
			|entry| vec![entry.id.clone().into()],
			move |ids| {
				Box::pin(async move {
					let [id] = ids.as_slice() else {
						bevybail!("the receipt names no article");
					};
					let id = ArticleId::parse(id)?;
					reader.get(id.clone()).await?.ok_or_else(|| {
						bevyhow!("article `{id}` was created and is now gone")
					})
				})
			},
		)
	}

	/// [`ArticleProvider::update`].
	pub fn update(
		&self,
		id: ArticleId,
		article: Article,
	) -> Reply<ArticleEntry> {
		if let Err(err) = self.require_fields(&article) {
			return Box::pin(async move { Err(err) });
		}
		self.provider.update(id, article)
	}

	/// [`ArticleProvider::publish`].
	pub fn publish(
		&self,
		id: ArticleId,
		time: PublishTime,
	) -> Reply<ArticleEntry> {
		if let Err(err) = self.require_time(time) {
			return Box::pin(async move { Err(err) });
		}
		self.provider.publish(id, time)
	}

	/// Refuse an article with no title, or with what the site would drop.
	fn require_fields(&self, article: &Article) -> Result {
		if article
			.meta
			.title
			.as_ref()
			.is_none_or(|title| title.trim().is_empty())
		{
			bevybail!("article `{}` has no title", article.slug);
		}
		if article.meta.description.is_some() {
			self.require(ArticleAbility::Summary)?;
		}
		if article.cover.is_some() {
			self.require(ArticleAbility::Cover)?;
		}
		Ok(())
	}

	/// Refuse a past time, or any where the site cannot schedule.
	fn require_time(&self, time: PublishTime) -> Result {
		if let PublishTime::At(at) = time {
			self.require(ArticleAbility::Schedule)?;
			if at <= Timestamp::now() {
				bevybail!("{} is past", at.format_iso8601());
			}
		}
		Ok(())
	}
}

impl Article {
	/// The article a document that is no page here writes: the [`DocMeta`] at
	/// its root, its content as HTML, and `slug`, from its title where `None`.
	///
	/// The document is built in `world` only for as long as it renders.
	///
	/// # Errors
	/// Errors where no parser reads it, where it has no title, or where it
	/// holds what a site could not show: anything but text and markup, an
	/// `image_url`, or an image by a relative path.
	pub fn from_document(
		world: &mut World,
		document: &MediaBytes,
		slug: Option<SmolStr>,
	) -> Result<Self> {
		// a text type nothing reads would pass as plain text, its frontmatter
		// and all
		let parsers = DocParsers::of(world);
		if !parsers.reads(document.media_type()) {
			bevybail!("nothing here reads {}", document.media_type());
		}
		let body = parsers.body(document)?;
		Self::require_markup(&body)?;

		// what it says of itself
		let types = world.resource::<AppTypeRegistry>().clone();
		let meta = match body.entities.first() {
			Some((_, root)) => {
				BodyComponents::get::<DocMeta>(root, &types.read())?
			}
			None => None,
		}
		.unwrap_or_default();
		let title = meta.title.as_deref().unwrap_or_default().trim();
		if title.is_empty() {
			bevybail!(
				"the document has no title: give it one as its frontmatter"
			);
		}
		if meta.image_url.is_some() {
			bevybail!(
				"a document's `image_url` is not uploaded: leave it out, and \
				 set the cover at the site"
			);
		}
		let slug = match slug {
			Some(slug) => slug,
			None => Self::slug_of(title),
		};
		if slug.is_empty() || slug.contains(['/', ' ']) {
			bevybail!("`{slug}` is no slug, ie `open-day`: give it one");
		}

		// its content, gone again whether or not it rendered
		let root = world.spawn_empty().id();
		let built = world.entity_mut(root).insert_template(body).map(|_| ());
		let rendered = built.and_then(|_| {
			HtmlRenderer::new()
				.render(&mut RenderContext::new(
					world,
					root,
					&RequestParts::default(),
				))?
				.as_utf8()?
				.to_string()
				.xok()
		});
		world.entity_mut(root).despawn();
		Self {
			slug,
			meta,
			body_html: rendered?,
			cover: None,
		}
		.xok()
	}

	/// Refuse a document that declares more than text and markup, which
	/// building it would run here, or an image that is nowhere the site is.
	fn require_markup(body: &SceneBody) -> Result {
		let markup = [
			DefId::of::<ChildOf>(),
			DefId::of::<AttributeOf>(),
			DefId::of::<Element>(),
			DefId::of::<Attribute>(),
			DefId::of::<Value>(),
			DefId::of::<Comment>(),
		];
		let refuse = |name: &str| {
			bevyhow!(
				"an article is text and markup alone, and this document \
				 declares `{name}`"
			)
		};
		if let Some(name) = body.resources.keys().next() {
			return Err(refuse(name));
		}
		for (index, entity) in body.entities.values().enumerate() {
			let meta = match index {
				0 => entity.key_of::<DocMeta>(),
				_ => None,
			};
			if let Some(name) = entity.keys().find(|name| {
				Some(*name) != meta
					&& !markup.iter().any(|def| def.as_str() == name.as_str())
			}) {
				return Err(refuse(name));
			}
			if let Ok(attribute) = entity.get_typed::<Attribute>()
				&& attribute.as_str() == "src"
				&& let Ok(Value::Str(src)) = entity.get_typed::<Value>()
			{
				let url = Url::coerce(&src);
				if *url.scheme() == Scheme::None
					&& !url.is_external()
					&& !url.is_rooted()
				{
					bevybail!(
						"`{src}` is not at the site: give its whole address"
					);
				}
			}
		}
		OK
	}

	/// A title as the last segment of an address, ie `open-day`.
	fn slug_of(title: &str) -> SmolStr {
		title
			.to_lowercase()
			.replace(['\'', '\u{2019}'], "")
			.split(|ch: char| !ch.is_alphanumeric())
			.filter(|word| !word.is_empty())
			.collect::<Vec<_>>()
			.join("-")
			.into()
	}
}

impl Contract for ArticleSite {
	const PREFIX: &'static str = "articles";

	fn verbs() -> Vec<Verb> {
		vec![
			Verb::read::<ArticlesList>("articles/list"),
			Verb::read::<ArticlesGet>("articles/get/:article"),
			Verb::shared::<ArticlesSave>("articles/save"),
			Verb::shared::<ArticlesSaveLive>("articles/save-live")
				.and(VerbLabel::Permanent),
			Verb::shared::<ArticlesPublish>("articles/publish/:article")
				.shows(describe_article),
			Verb::shared::<ArticlesUnpublish>("articles/unpublish/:article")
				.shows(describe_article),
			Verb::shared::<ArticlesRemove>("articles/remove/:article")
				.shows(describe_article),
		]
	}
	fn provider(&self) -> &dyn ProductProvider { &*self.provider }
	fn with_receipts(mut self, receipts: CallReceipts) -> Self {
		self.receipts = Some(receipts);
		self
	}
}

/// The site's articles, published or not, a page at a time.
#[action(route)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn ArticlesList(
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let articles = ArticleSite::of(&cx.caller)
		.await?
		.list(page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &articles)
}

/// One article without its body, `null` where there is none.
#[action(route)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn ArticlesGet(
	/// The article's id.
	#[param]
	article: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let article = ArticleSite::of(&cx.caller)
		.await?
		.get(ArticleId::parse(&article)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &article)
}

/// What [`ArticlesSave`] and [`ArticlesSaveLive`] read as their JSON body.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArticlesSaveInput {
	/// The document whole, its [`DocMeta`] as its frontmatter, `title`
	/// required.
	pub document: String,
	/// What it is written in, Markdown where left out.
	#[serde(default)]
	pub media_type: Option<MediaType>,
	/// The last segment of its address, from its title where left out. The
	/// article already there is the one updated.
	#[serde(default)]
	pub slug: Option<SmolStr>,
}

impl ArticlesSaveInput {
	async fn save(
		self,
		caller: &AsyncEntity,
		live: bool,
	) -> Result<MediaBytes> {
		let site = ArticleSite::of(caller).await?;
		let document = MediaBytes::new_string(
			self.media_type.unwrap_or(MediaType::Markdown),
			self.document,
		);
		let slug = self.slug;
		let article = caller
			.world()
			.with(move |world: &mut World| {
				Article::from_document(world, &document, slug)
			})
			.await?;
		let saved = site.save(article, live).await?;
		MediaBytes::serialize(MediaType::Json, &saved)
	}
}

/// Save a document as an article no reader sees yet, refusing one already
/// published.
#[action(route)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn ArticlesSave(
	cx: ActionContext<ArticlesSaveInput>,
) -> Result<MediaBytes> {
	cx.input.save(&cx.caller, false).await
}

/// Save a document as an article, changing what its readers see where it is
/// already published.
#[action(route)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn ArticlesSaveLive(
	cx: ActionContext<ArticlesSaveInput>,
) -> Result<MediaBytes> {
	cx.input.save(&cx.caller, true).await
}

/// Show an article to readers, or schedule it.
#[action(route)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn ArticlesPublish(
	/// The article's id.
	#[param]
	article: SmolStr,
	/// When it goes out, ie `2026-07-01T09:00:00Z` (default now).
	#[param]
	at: Option<PrecisionDate>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let article = ArticleSite::of(&cx.caller)
		.await?
		.publish(ArticleId::parse(&article)?, PublishTime::from_input(at)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &article)
}

/// Take an article from readers and keep it.
#[action(route)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn ArticlesUnpublish(
	/// The article's id.
	#[param]
	article: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let article = ArticleSite::of(&cx.caller)
		.await?
		.unpublish(ArticleId::parse(&article)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &article)
}

/// Remove an article.
#[action(route)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn ArticlesRemove(
	/// The article's id.
	#[param]
	article: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	ArticleSite::of(&cx.caller)
		.await?
		.remove(ArticleId::parse(&article)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &())
}

/// The title and address of the article a call names, for whoever is asked to
/// consent to it.
async fn describe_article(cx: ActionContext<Request>) -> Result<String> {
	let article = ArticleId::parse(&Verb::argument(&cx.input, "article")?)?;
	let found = ArticleSite::of(&cx.caller)
		.await?
		.get(article.clone())
		.await?
		.ok_or_else(|| bevyhow!("there is no article `{article}`"))?;
	match found.url {
		Some(url) => format!("`{}`, at {url}", found.title),
		None => format!("`{}`, its address `{}`", found.title, found.slug),
	}
	.xok()
}

#[cfg(test)]
mod test {
	use super::*;

	/// A blog of one published article, on its second page, which cannot
	/// schedule.
	struct Blog;

	impl Blog {
		fn entry(id: &str, slug: &str, state: ArticleState) -> ArticleEntry {
			ArticleEntry {
				id: ArticleId::parse(id).unwrap(),
				title: "Hello".into(),
				slug: slug.into(),
				state,
				url: None,
				updated: Timestamp::from_secs(0),
			}
		}
		fn reply(entry: ArticleEntry) -> Reply<ArticleEntry> {
			Box::pin(async move { Ok(entry) })
		}
	}

	impl ProductProvider for Blog {
		fn id(&self) -> &'static str { "blog" }
		fn describe(&self) -> String { "blog(test)".into() }
	}

	impl ArticleProvider for Blog {
		fn lacks(&self, ability: ArticleAbility) -> Option<&'static str> {
			(ability == ArticleAbility::Schedule).then_some("a test blog")
		}
		fn list(&self, page: Option<PageCursor>) -> Reply<Paged<ArticleEntry>> {
			let page = match page {
				None => Paged {
					items: vec![],
					next: Some(PageCursor::new("2")),
				},
				Some(_) => Paged::whole(vec![Self::entry(
					"1",
					"hello",
					ArticleState::Published,
				)]),
			};
			Box::pin(async move { Ok(page) })
		}
		fn get(&self, _: ArticleId) -> Reply<Option<ArticleEntry>> {
			Box::pin(async { Ok(None) })
		}
		fn create(
			&self,
			article: Article,
			_: CallToken,
		) -> Reply<ArticleEntry> {
			Self::reply(Self::entry(
				"2",
				&article.slug,
				ArticleState::Unpublished,
			))
		}
		fn update(
			&self,
			id: ArticleId,
			article: Article,
		) -> Reply<ArticleEntry> {
			Self::reply(Self::entry(
				id.as_str(),
				&article.slug,
				ArticleState::Published,
			))
		}
		fn publish(
			&self,
			id: ArticleId,
			_: PublishTime,
		) -> Reply<ArticleEntry> {
			Self::reply(Self::entry(
				id.as_str(),
				"hello",
				ArticleState::Published,
			))
		}
		fn unpublish(&self, id: ArticleId) -> Reply<ArticleEntry> {
			Self::reply(Self::entry(
				id.as_str(),
				"hello",
				ArticleState::Unpublished,
			))
		}
		fn remove(&self, _: ArticleId) -> Reply { Box::pin(async { Ok(()) }) }
		fn upload_image(
			&self,
			_: MediaBytes,
			alt_text: String,
		) -> Reply<ArticleImage> {
			Box::pin(async move {
				ArticleImage {
					id: "1".into(),
					url: Url::parse("https://example.com/1.png")?,
					alt_text,
				}
				.xok()
			})
		}
	}

	fn article(slug: &str) -> Article {
		Article {
			slug: slug.into(),
			meta: DocMeta {
				title: Some("Hello".into()),
				..default()
			},
			body_html: "<p>Hello</p>".into(),
			cover: None,
		}
	}

	/// A slug is found past an empty page, and one with readers is edited only
	/// when that is asked for.
	#[beet::test]
	async fn saves_by_slug() {
		let site = ArticleSite::new(Blog);
		let created = site.save(article("new"), false).await.unwrap();
		created.id.as_str().xpect_eq("2");
		created.state.xpect_eq(ArticleState::Unpublished);
		site.save(article("hello"), false)
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("already published");
		site.save(article("hello"), true)
			.await
			.unwrap()
			.id
			.as_str()
			.xpect_eq("1");
	}

	#[beet::test]
	async fn refuses_what_a_site_cannot_do() {
		let site = ArticleSite::new(Blog);
		let mut untitled = article("new");
		untitled.meta.title = None;
		site.save(untitled, false).await.xpect_err();
		let id = ArticleId::parse("1").unwrap();
		site.publish(id, PublishTime::At(Timestamp::from_secs(0)))
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("Schedule");
	}

	/// `text` read as BSX, the format every build of this crate reads.
	fn read(text: &str, slug: Option<&str>) -> Result<Article> {
		let mut world = world_ext::ui_world();
		Article::from_document(
			&mut world,
			&MediaBytes::new_bsx(text),
			slug.map(SmolStr::from),
		)
	}

	#[beet::test]
	fn reads_a_document() {
		let text = r#"<article {DocMeta{title:"What's on: Open Day!"}}><p>Come <b>early</b></p></article>"#;
		let article = read(text, None).unwrap();
		article.slug.xpect_eq("whats-on-open-day");
		article
			.meta
			.title
			.as_deref()
			.xpect_eq(Some("What's on: Open Day!"));
		article
			.body_html
			.xpect_eq("<article><p>Come <b>early</b></p></article>");
		read(text, Some("open-day"))
			.unwrap()
			.slug
			.xpect_eq("open-day");
		read(text, Some("blog/open-day")).xpect_err();
	}

	/// A document declares nothing that would run here, and shows no image the
	/// site has not got.
	#[beet::test]
	fn refuses_more_than_markup() {
		let refusal = |content: &str| {
			let text = format!(
				r#"<article {{DocMeta{{title:"Open day"}}}}>{content}</article>"#
			);
			read(&text, None).unwrap_err().to_string()
		};
		refusal("<RouteMeta/>").xpect_contains("text and markup alone");
		refusal(r#"<img src="garden.jpg"/>"#)
			.xpect_contains("`garden.jpg` is not at the site");
		read("<p>Come early</p>", None)
			.unwrap_err()
			.to_string()
			.xpect_contains("no title");
	}

	/// Text whose format nothing reads is refused, never passed as plain text.
	#[beet::test]
	fn refuses_an_unread_format() {
		let mut world = world_ext::ui_world();
		let document = MediaBytes::new_str(
			MediaType::from_content_type("text/x-unread"),
			"title",
		);
		Article::from_document(&mut world, &document, None)
			.unwrap_err()
			.to_string()
			.xpect_contains("nothing here reads");
	}
}
