//! [`Cliniko`], the bookings of one practice.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use std::sync::Arc;

/// Who has an appointment at a practice, and the times it is open for, ie
/// `<Cliniko account=$entity:clinic verbs=["bookings", "appointments"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Cliniko>)]
pub struct Cliniko {
	/// The [`ClinikoAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `bookings`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, five minutes by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

/// One practice's part of the API, which is each of its contracts.
#[derive(Clone)]
pub(crate) struct ClinikoDesk {
	pub api: ApiClient,
	pub account: VendorAccount,
}

impl Cliniko {
	/// What each user is [allowed](https://docs.api.cliniko.com/).
	const PACE: Pace = Pace {
		at_once: 4,
		per_minute: 200,
		..Pace::UNLIMITED
	};
}

impl ProductTag for Cliniko {
	const ID: &'static str = "cliniko";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	/// A key has none: it does whatever its user may.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }

	fn land(&self, mount: &mut ProductMount) -> Result {
		let account = mount.vendor::<ClinikoAccount>()?;
		let api =
			mount.api(account.base()?, Audience::Account, ClinikoReader)?;
		let desk = ClinikoDesk {
			api: mount.paced(account.named(api)?, Self::PACE)?,
			account: mount.account()?.clone(),
		};
		mount.contract(Bookings::new(desk.clone()))?;
		mount.contract(Appointments::new(desk.clone()))?;
		mount.feed(desk.feed());
		OK
	}
}

impl ProductProvider for ClinikoDesk {
	fn id(&self) -> &'static str { Cliniko::ID }
	fn describe(&self) -> String { format!("cliniko {}", self.account.name()) }
}

/// A list of one kind of record, only those every filter holds for.
#[derive(Debug, Clone)]
pub(crate) struct Listing {
	path: SmolStr,
	/// What the answer calls them.
	records: &'static str,
	filters: Vec<SmolStr>,
	/// The first and last day asked for, where a list takes them.
	days: Option<(Date, Date)>,
}

impl Listing {
	/// The most a page may hold.
	pub const MOST: usize = 100;
	/// Those canceled, which are left out unless asked for.
	pub const CANCELED: &'static str = "cancelled_at:*";
	/// Those put away, the same.
	pub const ARCHIVED: &'static str = "archived_at:*";

	/// Those of a path that ends in what they are called.
	pub fn new(records: &'static str) -> Self { Self::at(records, records) }

	/// Those at `path`.
	pub fn at(path: impl Into<SmolStr>, records: &'static str) -> Self {
		Self {
			path: path.into(),
			records,
			filters: Vec::new(),
			days: None,
		}
	}

	/// By [a filter](https://docs.api.cliniko.com/), a field, an operator and a
	/// value.
	pub fn with(mut self, filter: impl Into<SmolStr>) -> Self {
		self.filters.push(filter.into());
		self
	}

	/// Those from `from` through `to`.
	pub fn between(mut self, from: Date, to: Date) -> Self {
		self.days = Some((from, to));
		self
	}

	/// Those whose `field` is one of `ids`.
	pub fn any(self, field: &str, ids: &[SmolStr]) -> Self {
		self.with(format!("{field}:={}", ids.join(",")))
	}
}

impl ClinikoDesk {
	/// An error of Cliniko's own kind for what it was never asked, or answered
	/// with no error.
	pub fn failure(
		action: &str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: Cliniko::ID.into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}

	/// What Cliniko refused as, `None` where it was no refusal.
	pub fn refusal(err: &BevyError) -> Option<ApiFailureKind> {
		err.downcast_ref::<ApiError>().map(|err| err.failure.kind)
	}

	/// Ask for `request`, a read.
	pub async fn read<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<T> {
		self.api.send(action, request, Resend::Safe).await?.json()
	}

	/// As [`Self::read`], `None` for what is not there.
	pub async fn find<T: DeserializeOwned>(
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

	/// The records of `listing` on the page `page` numbers.
	pub async fn page<T: DeserializeOwned>(
		&self,
		action: &'static str,
		listing: &Listing,
		page: Option<&PageCursor>,
	) -> Result<Paged<T>> {
		let number = match page {
			Some(page) => page.as_str().parse::<usize>()?,
			None => 1,
		};
		let request = Request::get(listing.path.as_str())
			.with_param("page", &number.to_string())
			.with_param("per_page", &Listing::MOST.to_string());
		let request = match listing.days {
			Some((from, to)) => request
				.with_param("from", &from.to_string())
				.with_param("to", &to.to_string()),
			None => request,
		};
		let request = listing
			.filters
			.iter()
			.fold(request, |request, filter| request.with_param("q[]", filter));
		let mut answer = self.read::<Json>(action, request).await?;
		let Some(records) = answer.get_mut(listing.records) else {
			return Err(Self::failure(
				action,
				ApiFailureKind::Invalid,
				format!("the answer holds no `{}`", listing.records),
			));
		};
		Paged {
			items: serde_json::from_value(records.take())?,
			next: answer["links"]["next"]
				.is_string()
				.then(|| PageCursor::new((number + 1).to_string())),
		}
		.xok()
	}

	/// Every record of `listing`.
	pub async fn all<T: DeserializeOwned>(
		&self,
		action: &'static str,
		listing: Listing,
	) -> Result<Vec<T>> {
		let mut records = Vec::new();
		let mut page = None;
		loop {
			let answer = self.page(action, &listing, page.as_ref()).await?;
			records.extend(answer.items);
			page = answer.next;
			if page.is_none() {
				return records.xok();
			}
		}
	}

	/// Every record whose `field` is one of `ids`, asked for a hundred at a
	/// time.
	pub async fn all_of<T: DeserializeOwned>(
		&self,
		action: &'static str,
		listing: Listing,
		field: &str,
		mut ids: Vec<SmolStr>,
	) -> Result<Vec<T>> {
		ids.sort();
		ids.dedup();
		let mut records = Vec::new();
		for ids in ids.chunks(Listing::MOST) {
			let listing = listing.clone().any(field, ids);
			records.extend(self.all::<T>(action, listing).await?);
		}
		records.xok()
	}

	/// Every clinic, those closed since too, and the time zone of each.
	pub async fn places(&self) -> Result<Places> {
		let user = self
			.read::<WireUser>("read whose key it is", Request::get("user"))
			.await?;
		let businesses = self
			.all::<WireBusiness>(
				"list clinics",
				Listing::new("businesses").with(Listing::ARCHIVED),
			)
			.await?;
		Places::new(user, businesses)
	}

	/// Shared with a feed, which answers as its product does.
	pub fn shared(&self) -> Arc<dyn ProductProvider> { Arc::new(self.clone()) }
}
