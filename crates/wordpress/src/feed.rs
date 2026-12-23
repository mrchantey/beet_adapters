//! What has changed in a [`WordPressSite`], asked for by modified time.
use crate::product::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Where a walk of the changed posts goes on, written `any:2`: those there
/// are, then those in the trash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ChangedPage {
	status: &'static str,
	page: u32,
}

impl ChangedPage {
	const FIRST: Self = Self {
		status: WirePost::ANY,
		page: 1,
	};

	fn read(cursor: &PageCursor) -> Result<Self> {
		cursor
			.as_str()
			.split_once(':')
			.and_then(|(status, page)| {
				Self {
					status: [WirePost::ANY, WirePost::TRASHED]
						.into_iter()
						.find(|known| *known == status)?,
					page: page.parse().ok()?,
				}
				.xsome()
			})
			.ok_or_else(|| {
				bevyhow!("`{}` is no page of WordPress's", cursor.as_str())
			})
	}

	/// Where to go on, `next` being the next page of this status.
	fn onward(self, next: Option<u32>, with_trash: bool) -> Option<Self> {
		match next {
			Some(page) => Self { page, ..self }.xsome(),
			None if with_trash && self.status == WirePost::ANY => Self {
				status: WirePost::TRASHED,
				page: 1,
			}
			.xsome(),
			None => None,
		}
	}

	fn cursor(self) -> PageCursor {
		PageCursor::new(format!("{}:{}", self.status, self.page))
	}
}

impl WordPressSite {
	/// The feed's word.
	pub(crate) const ARTICLES: &'static str = "articles";

	/// WordPress publishes no limit, and its host may have one.
	const INTERVAL: Duration = Duration::from_secs(5 * 60);

	/// It compares times by the clock on the site's wall, which goes back an
	/// hour once a year.
	const OVERLAP: Duration = Duration::from_secs(65 * 60);

	/// Every post its user may edit, one put in the trash being a change.
	pub(crate) fn changed_articles(&self) -> impl ChangeFeedProvider + use<> {
		let this = self.clone();
		ModifiedFeed {
			product: self.shared(),
			resource: Self::ARTICLES.into(),
			scope: FeedScope::Known(self.site.clone()),
			interval: Self::INTERVAL,
			overlap: Self::OVERLAP,
			ask: move |since, page| {
				let this = this.clone();
				Box::pin(async move { this.changed(since, page).await })
					as Reply<_>
			},
			lists_all: true,
		}
	}

	/// Those changed since a time and those trashed since, or every one there
	/// is, which the trash is no part of.
	async fn changed(
		&self,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Result<Paged<ModifiedItem>> {
		let page = match page {
			Some(page) => ChangedPage::read(&page)?,
			None => ChangedPage::FIRST,
		};
		let (posts, next) = self
			.posts(
				"list changed posts",
				page.status,
				"modified",
				since,
				page.page,
			)
			.await?;
		Paged {
			items: posts
				.into_iter()
				.map(|post| ModifiedItem {
					id: post.id.to_string().into(),
					modified: post.modified_gmt.0,
				})
				.collect(),
			next: page.onward(next, since.is_some()).map(ChangedPage::cursor),
		}
		.xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// The trash is read after the rest, and only for what changed.
	#[beet::test]
	fn walks_to_the_trash() {
		let page = ChangedPage::FIRST.onward(Some(2), true).unwrap();
		page.cursor().as_str().xpect_eq("any:2");
		let page = ChangedPage::read(&page.cursor()).unwrap();
		page.onward(None, false).xpect_none();
		let page = page.onward(None, true).unwrap();
		page.cursor().as_str().xpect_eq("trash:1");
		page.onward(None, true).xpect_none();
		ChangedPage::read(&PageCursor::new("draft:1")).xpect_err();
	}
}
