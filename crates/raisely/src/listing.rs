//! Donations by a time, of a list that takes no time to look for.
//!
//! Raisely [sorts and counts](https://developers.raisely.com/docs/pagination-sorting)
//! and filters by none, so where a time begins is found by halving, and each
//! page is checked to begin where the last ended. A count of rows alone would
//! pass one by as soon as an earlier one is changed or removed.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The time a list goes by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DonationTime {
	Created,
	Updated,
}

impl DonationTime {
	fn column(self) -> &'static str {
		match self {
			Self::Created => "createdAt",
			Self::Updated => "updatedAt",
		}
	}

	pub fn of(self, donation: &WireDonation) -> Timestamp {
		match self {
			Self::Created => donation.created_at.0,
			Self::Updated => donation.updated_at.0,
		}
	}
}

/// The row a page begins after, written `1700000000000.4.<uuid>`.
#[derive(Debug, Clone, PartialEq)]
struct RowPlace {
	/// Its time. Of the first page, what every row before is older than.
	time: Timestamp,
	/// How many rows are before it, `None` where a page begins with the first.
	index: Option<usize>,
	/// `None` until one has been told.
	told: Option<SmolStr>,
}

impl RowPlace {
	fn cursor(&self) -> PageCursor {
		PageCursor::new(format!(
			"{}.{}.{}",
			self.time.millis(),
			self.index.unwrap_or_default(),
			self.told.as_deref().unwrap_or_default()
		))
	}

	fn parse(cursor: &PageCursor) -> Result<Self> {
		let read = || {
			let mut parts = cursor.as_str().splitn(3, '.');
			Self {
				time: Timestamp::from_millis(parts.next()?.parse().ok()?),
				index: Some(parts.next()?.parse().ok()?),
				told: parts
					.next()
					.filter(|uuid| !uuid.is_empty())
					.map(SmolStr::new)?
					.xsome(),
			}
			.xsome()
		};
		read().ok_or_else(|| {
			bevyhow!("`{}` is no page of Raisely's", cursor.as_str())
		})
	}

	/// Whether nothing between it and `row`, the first of a page, is passed by.
	fn is_followed_by(&self, by: DonationTime, row: &WireDonation) -> bool {
		self.index.is_none()
			|| self.told.as_ref() == Some(&row.uuid)
			|| by.of(row) < self.time
	}
}

impl RaiselyClient {
	/// How many are asked for at once, which is
	/// [what Raisely answers](https://developers.raisely.com/docs/pagination-sorting)
	/// where nothing says.
	const PAGE: usize = 100;

	/// A page of the campaign's donations, the oldest first, from `since` or
	/// from where `page` ended.
	pub(crate) async fn donations(
		&self,
		action: &'static str,
		by: DonationTime,
		since: Option<Timestamp>,
		page: Option<&PageCursor>,
	) -> Result<Paged<WireDonation>> {
		let began = page.map(RowPlace::parse).transpose()?;
		let mut place = match (&began, since) {
			(Some(began), _) => began.clone(),
			(None, Some(since)) => self.first_since(action, by, since).await?,
			(None, None) => RowPlace {
				time: Timestamp::from_millis(0),
				index: None,
				told: None,
			},
		};
		for _ in 0..3 {
			let offset = place.index.unwrap_or_default();
			let WirePage { data, pagination } =
				self.rows(action, by, "asc", offset, Self::PAGE).await?;
			// 1. where rows moved, look for the place again
			if !data
				.first()
				.is_some_and(|row| place.is_followed_by(by, row))
				&& place.index.is_some()
			{
				let told = place.told.take();
				place = self.first_since(action, by, place.time).await?;
				place.told = told;
				continue;
			}
			// 2. where the next begins
			let end = offset + data.len();
			let next =
				data.last().filter(|_| end < pagination.total).map(|last| {
					RowPlace {
						time: by.of(last),
						index: Some(end - 1),
						told: Some(last.uuid.clone()),
					}
				});
			let gets_on = |next: &RowPlace| match &began {
				Some(began) => {
					(next.time, next.index) > (began.time, began.index)
				}
				None => next.index > Some(offset) || place.index.is_none(),
			};
			if next.as_ref().is_some_and(|next| !gets_on(next)) {
				bevybail!("Raisely's pages of donations never end");
			}
			return Paged {
				next: next.map(|next| next.cursor()),
				items: data
					.into_iter()
					.filter(|row| by.of(row) >= place.time)
					.filter(|row| Some(&row.uuid) != place.told.as_ref())
					.collect(),
			}
			.xok();
		}
		bevybail!(
			"donations are changing faster than they can be listed: ask again"
		)
	}

	/// The place of the first row not older than `since`: the newest page tells
	/// where little has happened, and halving the rest where much has.
	async fn first_since(
		&self,
		action: &'static str,
		by: DonationTime,
		since: Timestamp,
	) -> Result<RowPlace> {
		let place = |index| RowPlace {
			time: since,
			index,
			told: None,
		};
		let WirePage { data, pagination } =
			self.rows(action, by, "desc", 0, Self::PAGE).await?;
		if let Some(newer) = data.iter().position(|row| by.of(row) < since) {
			let older = pagination.total.saturating_sub(newer);
			return place(older.checked_sub(1)).xok();
		}
		// how many are older is between these
		let (mut least, mut most) =
			(0, pagination.total.saturating_sub(data.len()));
		while least < most {
			let middle = (least + most) / 2;
			let row = self.rows(action, by, "asc", middle, 1).await?.data;
			match row.first().is_some_and(|row| by.of(row) < since) {
				true => least = middle + 1,
				false => most = middle,
			}
		}
		place(least.checked_sub(1)).xok()
	}

	/// By [`GET /campaigns/{campaign}/donations`](https://developers.raisely.com/reference/getcampaignsdonations).
	async fn rows(
		&self,
		action: &'static str,
		by: DonationTime,
		order: &'static str,
		offset: usize,
		limit: usize,
	) -> Result<WirePage<WireDonation>> {
		let request =
			Request::get(format!("campaigns/{}/donations", self.campaign))
				.with_param("private", "true")
				.with_param("sort", by.column())
				.with_param("order", order)
				.with_param("offset", &offset.to_string())
				.with_param("limit", &limit.to_string());
		let page = self.read::<WirePage<WireDonation>>(action, request).await?;
		// a column it will not sort by would be passed over without a word
		let is_sorted = page.data.is_sorted_by(|row, next| match order {
			"asc" => by.of(row) <= by.of(next),
			_ => by.of(row) >= by.of(next),
		});
		if !is_sorted {
			bevybail!(
				"Raisely did not sort its donations by `{}`, so none can be \
				 found by it",
				by.column()
			);
		}
		page.xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn begins_where_it_ended() {
		let place = RowPlace {
			time: Timestamp::from_millis(1_700_000_000_123),
			index: Some(99),
			told: Some("aaaaaaaa-0000".into()),
		};
		RowPlace::parse(&place.cursor()).unwrap().xpect_eq(place);
		for cursor in ["", "12", "12.4", "12.4.", "then.4.aaaa"] {
			RowPlace::parse(&PageCursor::new(cursor)).xpect_err();
		}
	}
}
