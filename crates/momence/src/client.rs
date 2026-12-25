//! [`MomenceClient`], the requests more than one part of the adapter makes.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

/// One studio, as a member of its staff may ask of it.
#[derive(Clone, Component)]
pub struct MomenceClient {
	pub(crate) api: ApiClient,
	account: VendorAccount,
	/// The clock the studio keeps.
	pub(crate) zone: TimeZoneId,
	/// The classes a webhook told of since they were last looked at.
	told: Arc<Mutex<HashSet<i64>>>,
}

impl ProductProvider for MomenceClient {
	fn id(&self) -> &'static str { Momence::ID }
	fn describe(&self) -> String { format!("momence {}", self.account.name()) }
}

impl MomenceClient {
	/// How many of most things a page holds, within the most any of its listings
	/// answers.
	pub(crate) const MOST: usize = 100;

	pub(crate) fn new(
		api: ApiClient,
		account: VendorAccount,
		zone: TimeZoneId,
	) -> Self {
		Self {
			api,
			account,
			zone,
			told: default(),
		}
	}

	/// The classes a webhook told of.
	pub(crate) fn told(&self) -> MutexGuard<'_, HashSet<i64>> {
		self.told.lock().unwrap_or_else(PoisonError::into_inner)
	}

	/// Acts by token, their receipts kept beside `caller`.
	pub(crate) fn receipts(&self, caller: &AsyncEntity) -> CallReceipts {
		CallReceipts::nearest(caller.clone(), Momence::ID, self.account.name())
	}

	/// Shared with a feed, which answers as its product does.
	pub(crate) fn shared(&self) -> Arc<dyn ProductProvider> {
		Arc::new(self.clone())
	}

	/// An error of Momence's own kind for what it was never asked, or answered
	/// with no error.
	pub(crate) fn failure(
		action: &str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: Momence::ID.into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}

	/// What Momence refused as, `None` where it was no refusal.
	pub(crate) fn refusal(err: &BevyError) -> Option<ApiFailureKind> {
		err.downcast_ref::<ApiError>().map(|err| err.failure.kind)
	}

	/// Ask for `request`, a read.
	pub(crate) async fn read<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<T> {
		self.api.send(action, request, Resend::Safe).await?.json()
	}

	/// [`read`](Self::read), `None` where there is no such item.
	pub(crate) async fn find<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<Option<T>> {
		match self.read(action, request).await {
			Ok(found) => Some(found).xok(),
			Err(err)
				if Self::refusal(&err) == Some(ApiFailureKind::NotFound) =>
			{
				None.xok()
			}
			Err(err) => Err(err),
		}
	}

	/// `request` in the order of `field`, so that a page begins where the last
	/// ended.
	pub(crate) fn sorted(request: Request, field: &str) -> Request {
		request
			.with_param("sortBy", field)
			.with_param("sortOrder", "ASC")
	}

	/// The page `page` of what `request` lists, `size` to each, and the number
	/// of the next.
	pub(crate) async fn page<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
		page: usize,
		size: usize,
	) -> Result<(Vec<T>, Option<usize>)> {
		let request = request
			.with_param("page", &page.to_string())
			.with_param("pageSize", &size.to_string());
		let WirePage {
			pagination,
			payload,
		} = self.read::<WirePage<T>>(action, request).await?;
		// a page of none is the last, whatever the count says
		let has_more =
			!payload.is_empty() && (page + 1) * size < pagination.total_count;
		(payload, has_more.then_some(page + 1)).xok()
	}

	/// All that `request` lists.
	pub(crate) async fn all<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<Vec<T>> {
		let mut all = Vec::new();
		let mut next = Some(0);
		while let Some(page) = next {
			let request =
				Request::from_parts(request.request_parts().clone(), default());
			let (found, after) =
				self.page(action, request, page, Self::MOST).await?;
			all.extend(found);
			next = after;
		}
		all.xok()
	}

	/// `request` for what starts on the days from `first` through `last`, and
	/// may start a moment to either side: no page says whether a bound is
	/// itself within.
	pub(crate) fn within(
		&self,
		request: Request,
		first: Date,
		last: Date,
	) -> Result<Request> {
		let midnight = |day: Date| {
			ZonedTime::start_of_day(day, self.zone.clone()).map(|time| time.at)
		};
		let since = midnight(first)? - Duration::from_millis(1);
		let until = midnight(last.add_days(1))?;
		request
			.with_param("startAfter", &since.format_iso8601())
			.with_param("startBefore", &until.format_iso8601())
			.xok()
	}

	/// The day `time` is on at the studio.
	pub(crate) fn day(&self, time: Timestamp) -> Result<Date> {
		ZonedTime::new(time, self.zone.clone()).date()
	}

	pub(crate) fn span(
		&self,
		start: Timestamp,
		end: Timestamp,
	) -> Result<TimeSpan> {
		TimeSpan::new(
			ZonedTime::new(start, self.zone.clone()),
			ZonedTime::new(end, self.zone.clone()),
		)
	}
}
