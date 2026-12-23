//! [`WordPress`], the posts of a site.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// The posts of a WordPress site through the `articles/` verbs, ie
/// `<WordPress account=$entity:blog verbs=["articles", "articles/save"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<WordPress>)]
pub struct WordPress {
	/// The [`WordPressAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `articles`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, five minutes by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl ProductTag for WordPress {
	const ID: &'static str = "wordpress";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	/// A password has none: it does whatever its user may.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }

	fn land(&self, mount: &mut ProductMount) -> Result {
		let account = mount.vendor::<WordPressAccount>()?;
		let site = WordPressSite {
			site: account.site_name()?,
			api: mount.api(
				account.base()?,
				Audience::Account,
				WordPressReader,
			)?,
		};
		mount.contract(ArticleSite::new(site.clone()))?;
		mount.feed(site.changed_articles());
		OK
	}
}

/// The REST API of one site as one of its users asks it.
#[derive(Debug, Clone)]
pub(crate) struct WordPressSite {
	/// Its address, ie `example.com/blog`.
	pub site: SmolStr,
	pub api: ApiClient,
}

impl ProductProvider for WordPressSite {
	fn id(&self) -> &'static str { WordPress::ID }
	fn describe(&self) -> String { format!("wordpress {}", self.site) }
}

impl WordPressSite {
	/// The most a page holds, by
	/// [its pagination](https://developer.wordpress.org/rest-api/using-the-rest-api/pagination/).
	const PAGE: &'static str = "100";

	/// An error of this product's own kind, for what was never sent or not
	/// answered as it should be.
	pub fn failure(
		action: &str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: WordPress::ID.into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}

	/// The posts of `status` its user may edit, ordered by `field`, the
	/// greatest first, and the number of the page after `page`.
	///
	/// One made as they are read is met twice and never missed. A page may
	/// hold nothing and not be the last, another user's posts being counted and
	/// left out.
	pub async fn posts(
		&self,
		action: &'static str,
		status: &'static str,
		field: &'static str,
		since: Option<Timestamp>,
		page: u32,
	) -> Result<(Vec<WirePost>, Option<u32>)> {
		let request = Request::get("posts")
			.with_param("context", "edit")
			.with_param("_fields", WirePost::FIELDS)
			.with_param("status", status)
			.with_param("orderby", field)
			.with_param("order", "desc")
			.with_param("per_page", Self::PAGE)
			.with_param("page", &page.to_string());
		// it answers those changed after a time, and not those at it
		let request = match since {
			None => request,
			Some(since) => request.with_param(
				"modified_after",
				&(since - Duration::from_secs(1)).format_iso8601_secs(),
			),
		};
		let response = match self.api.send(action, request, Resend::Safe).await
		{
			Err(err)
				if err.downcast_ref::<ApiError>().is_some_and(|err| {
					err.failure.code == WordPressReader::PAST_THE_END
				}) =>
			{
				return (Vec::new(), None).xok();
			}
			response => response?,
		};
		let posts = response.json()?;
		let pages = Self::count(action, &response, "x-wp-totalpages")?;
		(posts, (page < pages).then_some(page + 1)).xok()
	}

	/// The number a listing's header holds.
	pub fn count(
		action: &str,
		response: &ApiResponse,
		header: &str,
	) -> Result<u32> {
		response
			.headers
			.first_raw(header)
			.and_then(|count| count.trim().parse().ok())
			.ok_or_else(|| {
				Self::failure(
					action,
					ApiFailureKind::Invalid,
					format!("the answer has no `{header}`, a count"),
				)
			})
	}

	/// Shared with a feed, which answers as its product does.
	pub fn shared(&self) -> Arc<dyn ProductProvider> { Arc::new(self.clone()) }
}
