//! What has changed among a [`DeputyBusiness`]'s shifts, asked for by modified
//! time.
use crate::product::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// What a tag watches.
pub(crate) const SHIFTS: &str = "shifts";

impl DeputyBusiness {
	/// The changes of its shifts. One removed is no longer in the table, so it
	/// is told by the hook, or by a resync.
	pub fn feed(&self) -> impl ChangeFeedProvider + use<> {
		let this = self.clone();
		ModifiedFeed {
			product: self.shared(),
			resource: SHIFTS.into(),
			// a person's id is told apart within a business alone
			scope: FeedScope::Known(self.install.clone()),
			interval: Duration::from_secs(5 * 60),
			overlap: ModifiedFeed::<()>::OVERLAP,
			ask: move |since, page| {
				let this = this.clone();
				Box::pin(async move { this.changed(since, page).await })
					as Reply<_>
			},
			lists_all: true,
		}
	}

	async fn changed(
		&self,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Result<Paged<ModifiedItem>> {
		/// More than any time zone is from UTC, nothing saying in which one a
		/// date is compared.
		const DAY: Duration = Duration::from_secs(24 * 60 * 60);
		let search = match since {
			Some(since) => WireSearch::default().and(
				"Modified",
				"ge",
				(since - DAY).format_iso8601()[..10].to_string(),
			),
			None => default(),
		};
		let found = self
			.search::<WireModified>(
				"list changed shifts",
				"Roster",
				&search,
				page.as_ref(),
			)
			.await?;
		Paged {
			next: found.next,
			items: found
				.items
				.into_iter()
				.map(WireModified::item)
				.collect::<Result<Vec<_>>>()?
				.into_iter()
				.filter(|item| since.is_none_or(|since| item.modified >= since))
				.collect(),
		}
		.xok()
	}
}
