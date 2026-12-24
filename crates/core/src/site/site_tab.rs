//! [`SiteTab`], which of a browser's tabs a product works.
use beet::prelude::*;
use std::sync::Arc;

/// The tab a product works, beside its [`Tab`], so that a site sending its user
/// on to another host, ie its own country's, is found there again.
#[derive(Debug, Clone, Component)]
pub(super) struct SiteTab {
	pub product: &'static str,
	/// The url last asked for.
	pub asked: Url,
	/// Where that led.
	pub landed: Url,
}

impl SiteTab {
	/// The tab of `browser` that `product` works, else one at the host of `url`
	/// that no other product does.
	pub async fn find(
		browser: &AsyncEntity,
		product: &'static str,
		url: &Url,
	) -> Result<Option<(AsyncEntity, Page, Option<Self>)>> {
		type Params<'w, 's> = (
			Query<'w, 's, &'static Children>,
			Query<
				'w,
				's,
				(
					Entity,
					&'static Tab,
					&'static Page,
					Option<&'static SiteTab>,
				),
			>,
		);
		let host = url.authority().map(SmolStr::new);
		let found = browser
			.with_state::<Params, _>(move |browser, (children, tabs)| {
				let tabs = || {
					children
						.get(browser)
						.into_iter()
						.flatten()
						.filter_map(|child| tabs.get(*child).ok())
				};
				let is_at = |tab: &Tab, url: &Url| {
					tab.url.authority() == url.authority()
				};
				tabs()
					.find(|(_, tab, _, held)| {
						held.is_some_and(|held| {
							held.product == product
								&& (is_at(tab, &held.landed)
									|| is_at(tab, &held.asked))
						})
					})
					.or_else(|| {
						tabs().find(|(_, tab, _, held)| {
							held.is_none_or(|held| held.product == product)
								&& host.is_some() && tab.url.authority()
								== host.as_deref()
						})
					})
					.map(|(entity, _, page, held)| {
						(entity, page.clone(), held.cloned())
					})
			})
			.await?;
		found
			.map(|(entity, page, held)| {
				(browser.world().entity(entity), page, held)
			})
			.xok()
	}

	/// The tab of `browser` its provider calls `id`, where it has landed.
	pub async fn opened(
		browser: &AsyncEntity,
		id: TabId,
	) -> Result<Option<(AsyncEntity, Page)>> {
		let found = browser
			.with_state::<(Query<&Children>, Query<(Entity, &Tab, &Page)>), _>(
				move |browser, (children, tabs)| {
					children
						.get(browser)
						.into_iter()
						.flatten()
						.filter_map(|child| tabs.get(*child).ok())
						.find(|(_, tab, _)| tab.id == id)
						.map(|(entity, _, page)| (entity, page.clone()))
				},
			)
			.await?;
		found
			.map(|(entity, page)| (browser.world().entity(entity), page))
			.xok()
	}
}

/// The queue of each product worked through a browser, on the browser's entity,
/// so that two tags of a product take turns and two products do not.
#[derive(Default, Component)]
pub(super) struct SiteQueues(HashMap<&'static str, Arc<async_lock::Mutex<()>>>);

impl SiteQueues {
	/// The queue of `product` in `browser`.
	pub async fn of(
		browser: &AsyncEntity,
		product: &'static str,
	) -> Result<Arc<async_lock::Mutex<()>>> {
		browser
			.with(move |mut browser| {
				browser
					.entry::<Self>()
					.or_default()
					.get_mut()
					.0
					.entry(product)
					.or_default()
					.clone()
			})
			.await
	}
}
