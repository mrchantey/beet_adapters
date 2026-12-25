//! What is asked of feeds.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The feeds of this scene, and what each says of itself.
#[action(route)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn FeedsList(cx: ActionContext<RequestParts>) -> Result<MediaBytes> {
	let feeds = ProductMount::own_of::<FeedReader>(&cx.caller)
		.await?
		.feeds()
		.await;
	MediaBytes::serialize(MediaType::Json, &feeds)
}

/// The items of a feed, most often the newest first, a page at a time.
#[action(route)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn FeedsItems(
	/// The feed by its name, ie `news`.
	#[param]
	feed: SmolStr,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let items = ProductMount::own_of::<FeedReader>(&cx.caller)
		.await?
		.items(&feed, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &items)
}

/// One item whole, `null` where its feed no longer holds it.
#[action(route)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn FeedsItem(
	/// The item by its id, ie `news:3jzfcijpj2z2a`.
	#[param]
	item: SmolStr,
	/// The page it was listed on, where that was not the first.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let item = ProductMount::own_of::<FeedReader>(&cx.caller)
		.await?
		.item(&item, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &item)
}
