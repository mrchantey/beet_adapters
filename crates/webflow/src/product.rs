//! [`Webflow`], the articles and the forms of one site.
use crate::blog::*;
use crate::client::*;
use crate::hook::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// The articles and the forms of one site, ie
/// `<Webflow account=$entity:studio collection="Blog Posts" verbs=["articles"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Webflow>)]
pub struct Webflow {
	/// The [`WebflowAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The site by name or id, needed where the token reaches several.
	#[reflect(default)]
	pub tenant: Option<SmolStr>,
	/// The collection whose items are the articles, by name, slug or id, needed
	/// where the site has several.
	#[reflect(default)]
	pub collection: Option<SmolStr>,
	/// The rich text field an article's body goes in, by name or slug, needed
	/// where the collection has several.
	#[reflect(default)]
	pub body: Option<SmolStr>,
	/// The plain text field its description goes in, likewise.
	#[reflect(default)]
	pub summary: Option<SmolStr>,
	/// The image field its cover goes in, likewise.
	#[reflect(default)]
	pub cover: Option<SmolStr>,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `articles`, `form-responses` or both.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// The ids of the forms to watch, every form of the site's where this is
	/// left out.
	#[reflect(default)]
	pub forms: Vec<SmolStr>,
	/// How often to poll, five minutes by default for articles and fifteen for
	/// responses.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl Webflow {
	/// What the least of [its plans](https://developers.webflow.com/data/reference/rate-limits)
	/// allows a key.
	const PACE: Pace = Pace {
		at_once: 4,
		per_minute: 60,
		..Pace::UNLIMITED
	};
}

impl ProductTag for Webflow {
	const ID: &'static str = "webflow";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	fn tenant(&self) -> Option<&str> { self.tenant.as_deref() }

	/// By [its scopes](https://developers.webflow.com/data/reference/scopes),
	/// `sites:read` telling which site is meant and where its readers find it.
	fn scopes() -> Vec<ScopeNeed> {
		const READ: &str = "sites:read cms:read";
		const WRITE: &str = "sites:read cms:read cms:write";
		const FORMS: &str = "sites:read forms:read";
		[
			("articles/list", READ),
			("articles/get", READ),
			("articles/save", WRITE),
			("articles/save-live", WRITE),
			("articles/publish", WRITE),
			("articles/unpublish", WRITE),
			("articles/remove", WRITE),
			("forms/list", FORMS),
			("forms/get", "forms:read"),
			("forms/responses", "forms:read"),
			("forms/response", "forms:read"),
			("watch/articles", READ),
			("watch/form-responses", FORMS),
		]
		.into_iter()
		.map(|(used_by, scopes)| ScopeNeed {
			used_by,
			any_of: vec![ScopeSet::parse(scopes)],
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		let api = mount.api(
			Url::parse(WebflowAccount::BASE)?,
			Audience::Account,
			WebflowReader,
		)?;
		// each upload is at a bucket the site's own reply names
		let files = mount
			.open_api(Url::parse("https://s3.amazonaws.com")?, StatusReader)?
			.with_shaper(Arc::new(|mut shaped: ApiRequest| {
				Box::pin(async move {
					let url = shaped.request.url();
					let host = url
						.authority()
						.filter(|_| url.scheme().is_secure())
						.ok_or_else(|| {
							bevyhow!("an upload is at no secure address")
						})?;
					shaped.base = Url::parse(format!("https://{host}"))?;
					shaped.xok()
				})
			}));
		let client = WebflowClient {
			api: mount.paced(api, Self::PACE)?,
			files,
			account: mount.account()?.clone(),
			tenant: mount.tenant()?,
			names: BlogNames {
				collection: self.collection.clone(),
				body: self.body.clone(),
				summary: self.summary.clone(),
				cover: self.cover.clone(),
			},
			forms: self
				.forms
				.iter()
				.map(|form| FormId::parse(form))
				.collect::<Result<_, _>>()?,
			blog: default(),
		};
		mount.contract(ArticleSite::new(client.clone()))?;
		mount.contract(Forms::new(client.clone()))?;
		mount.feed(client.article_feed());
		mount.feed(client.response_feed());
		mount.hook(WebflowHook {
			client,
			watch: self.watch.clone(),
		});
		OK
	}
}
