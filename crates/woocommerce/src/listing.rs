//! How the listings of a [`WooCommerceShop`] are walked.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Which of its times a listing is walked by, the latest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ListTime {
	Created,
	Changed,
}

/// A row of a listing walked by time.
pub(crate) trait TimedRow: DeserializeOwned {
	fn id(&self) -> u64;
	fn time(&self, by: ListTime) -> Timestamp;
}

/// Where a walk by time goes on, written `1782896400:12,15`: at a second, past
/// the rows of it already told.
///
/// A page by its number, or past a count, shifts as rows change and leave it,
/// and one that was never listed is missed. These do not move.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct TimeCursor {
	second: i64,
	told: Vec<u64>,
}

impl TimeCursor {
	fn read(cursor: &PageCursor) -> Result<Self> {
		cursor
			.as_str()
			.split_once(':')
			.and_then(|(second, told)| {
				Self {
					second: second.parse().ok()?,
					told: told
						.split(',')
						.map(|id| id.parse().ok())
						.collect::<Option<_>>()?,
				}
				.xsome()
			})
			.ok_or_else(|| {
				bevyhow!("`{}` is no page of a shop's", cursor.as_str())
			})
	}

	fn write(self) -> PageCursor {
		PageCursor::new(format!("{}:{}", self.second, self.told()))
	}

	/// The rows told, as a listing takes them to leave out.
	fn told(&self) -> String {
		self.told
			.iter()
			.map(u64::to_string)
			.collect::<Vec<_>>()
			.join(",")
	}

	/// Past a page of rows, each an id and its second, the latest first.
	fn onward(self, rows: &[(u64, i64)]) -> Option<Self> {
		let (_, second) = *rows.last()?;
		let told = rows
			.iter()
			.filter(|(_, other)| *other == second)
			.map(|(id, _)| *id);
		Self {
			second,
			told: match second == self.second {
				true => self.told.into_iter().chain(told).collect(),
				false => told.collect(),
			},
		}
		.xsome()
	}
}

impl WooCommerceShop {
	/// The most a page holds, by
	/// [its pagination](https://developer.wordpress.org/rest-api/using-the-rest-api/pagination/).
	pub const PAGE: usize = 100;

	/// The rows of `request` whose time is in a range, the latest first.
	///
	/// One that changes as they are read is met twice or, changed past the
	/// range, not again, and no other is missed for it.
	pub(crate) async fn by_time<T: TimedRow>(
		&self,
		action: &'static str,
		request: Request,
		by: ListTime,
		since: Option<Timestamp>,
		until: Option<Timestamp>,
		page: Option<&PageCursor>,
	) -> Result<Paged<T>> {
		let (order, after, before) = match by {
			ListTime::Created => ("date", "after", "before"),
			ListTime::Changed => {
				("modified", "modified_after", "modified_before")
			}
		};
		// 1. from the second it stopped at, or that the range ends in
		let cursor = match page {
			Some(page) => TimeCursor::read(page)?.xsome(),
			None => None,
		};
		let last = match &cursor {
			Some(cursor) => cursor.second.xsome(),
			None => until.map(|until| until.secs()),
		};
		let mut request = request
			.with_param("per_page", &Self::PAGE.to_string())
			.with_param("orderby", order)
			.with_param("order", "desc")
			.with_param("dates_are_gmt", "true");
		// neither end is of the range asked for
		if let Some(last) = last {
			let last = Timestamp::from_secs(last + 1);
			request = request.with_param(before, &WireTime::write(last));
		}
		if let Some(since) = since {
			let first = Timestamp::from_secs(since.secs() - 1);
			request = request.with_param(after, &WireTime::write(first));
		}
		if let Some(cursor) = &cursor {
			request = request.with_param("exclude", &cursor.told());
		}
		let response = self.api.send(action, request, Resend::Safe).await?;
		// 2. where to go on
		let rows = response.json::<Vec<T>>()?;
		let total = Self::count(action, &response, "x-wp-total")? as usize;
		if rows.is_empty() && total > 0 {
			// counted, and left out of the page, so what is after them is
			// not known
			return Err(Self::failure(
				action,
				ApiFailureKind::Forbidden,
				"the shop leaves out what the key's user may not read: make \
				 the key for one who may read everything",
			));
		}
		let told = cursor.iter().flat_map(|cursor| &cursor.told);
		if told
			.into_iter()
			.any(|id| rows.iter().any(|row| row.id() == *id))
		{
			// which would otherwise be told without end
			return Err(Self::failure(
				action,
				ApiFailureKind::Invalid,
				"the shop does not heed `exclude`, so what is after the rows \
				 it has told cannot be asked for",
			));
		}
		let seconds = rows
			.iter()
			.map(|row| (row.id(), row.time(by).secs()))
			.collect::<Vec<_>>();
		let next = (rows.len() < total)
			.then(|| cursor.unwrap_or_default().onward(&seconds))
			.flatten();
		// 3. those in the range, which has parts of a second
		Paged {
			items: rows
				.into_iter()
				.filter(|row| {
					let time = row.time(by);
					since.is_none_or(|since| time >= since)
						&& until.is_none_or(|until| time < until)
				})
				.collect(),
			next: next.map(TimeCursor::write),
		}
		.xok()
	}

	/// A page of `request` by its number, and that of the page after it, for a
	/// listing whose rows keep their places.
	pub async fn by_number<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
		page: u32,
	) -> Result<(Vec<T>, Option<u32>)> {
		let request = request
			.with_param("per_page", &Self::PAGE.to_string())
			.with_param("orderby", "id")
			.with_param("order", "asc")
			.with_param("page", &page.to_string());
		let response = self.api.send(action, request, Resend::Safe).await?;
		let rows = response.json()?;
		let pages = Self::count(action, &response, "x-wp-totalpages")?;
		(rows, (page < pages).then_some(page + 1)).xok()
	}

	/// Every row of the listing `request` makes, page by page.
	pub async fn every<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: impl Fn() -> Request,
	) -> Result<Vec<T>> {
		let mut rows = Vec::new();
		let mut page = Some(1);
		while let Some(number) = page {
			let (more, next) =
				self.by_number(action, request(), number).await?;
			rows.extend(more);
			page = next;
		}
		rows.xok()
	}

	/// The number a listing's header holds.
	fn count(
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
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn goes_on_from_a_second() {
		let next = TimeCursor::default()
			.onward(&[(1, 9), (2, 8), (3, 8)])
			.unwrap();
		next.clone().write().as_str().xpect_eq("8:2,3");
		TimeCursor::read(&next.clone().write())
			.unwrap()
			.xpect_eq(next.clone());
		// more of the same second than a page holds
		let more = next.clone().onward(&[(4, 8), (5, 8)]).unwrap();
		more.write().as_str().xpect_eq("8:2,3,4,5");
		let past = next.onward(&[(4, 8), (5, 7)]).unwrap();
		past.write().as_str().xpect_eq("7:5");
		TimeCursor::default().onward(&[]).xpect_none();
		for cursor in ["8", "8:", "8:a", ""] {
			TimeCursor::read(&PageCursor::new(cursor)).xpect_err();
		}
	}
}
