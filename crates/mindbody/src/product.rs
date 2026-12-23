//! [`Mindbody`], the bookings of one business.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

/// Who has booked at a studio, a salon or a gym, and the times it is open for,
/// ie `<Mindbody account=$entity:studio verbs=["bookings", "appointments"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Mindbody>)]
pub struct Mindbody {
	/// The [`MindbodyAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The time zone the business keeps, ie `Australia/Sydney`, where Mindbody
	/// names it no such way. Asked for by default.
	#[reflect(default)]
	pub zone: Option<SmolStr>,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `bookings`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, half an hour by default, a developer being given a
	/// thousand calls a day.
	#[reflect(default)]
	pub every: Option<Duration>,
}

/// One business's part of the API, which is each of its contracts.
#[derive(Clone)]
pub(crate) struct MindbodyDesk {
	pub api: ApiClient,
	/// For webhooks, elsewhere.
	pub webhooks: ApiClient,
	pub account: VendorAccount,
	pub site: i64,
	/// Asked for once, since a business stays where it is.
	zone: Arc<Mutex<Option<TimeZoneId>>>,
}

impl Mindbody {
	/// Mindbody publishes no limit but a day's, so a gentle one.
	const PACE: Pace = Pace {
		at_once: 4,
		per_minute: 300,
		..Pace::UNLIMITED
	};
}

impl ProductTag for Mindbody {
	const ID: &'static str = "mindbody";
	/// The [Developer Agreement](https://developers.mindbodyonline.com/Resources/DeveloperAgreement)
	/// lets nothing of Mindbody's be cached "in excess of 48 hours".
	const KEPT: Option<Duration> = Some(Duration::from_secs(48 * 60 * 60));
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	/// A login has none: it does whatever its staff member may.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }

	fn land(&self, mount: &mut ProductMount) -> Result {
		let zone = self.zone.as_deref().map(TimeZoneId::parse).transpose()?;
		let api = |base: &str| {
			mount
				.api(Url::parse(base)?, Audience::Account, MindbodyReader)?
				.xmap(MindbodyAccount::named)
				.xmap(|api| mount.paced(api, Self::PACE))
		};
		let desk = MindbodyDesk {
			api: api(MindbodyAccount::BASE)?,
			webhooks: api(MindbodyAccount::WEBHOOKS)?,
			account: mount.account()?.clone(),
			site: mount.vendor::<MindbodyAccount>()?.site,
			zone: Arc::new(Mutex::new(zone)),
		};
		mount.contract(Bookings::new(desk.clone()))?;
		mount.contract(Appointments::new(desk.clone()))?;
		mount.feed(desk.feed());
		mount.hook(desk.hook());
		OK
	}
}

impl ProductProvider for MindbodyDesk {
	fn id(&self) -> &'static str { Mindbody::ID }
	fn describe(&self) -> String {
		format!("mindbody {}, site {}", self.account.name(), self.site)
	}
}

impl MindbodyDesk {
	/// How many records a page holds, the most a page may being published
	/// nowhere and this being what one holds unless asked.
	pub const MOST: usize = 100;

	/// An error of Mindbody's own kind for what it was never asked, or answered
	/// with no error.
	pub fn failure(
		action: &str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: Mindbody::ID.into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}

	/// What Mindbody refused as, `None` where it was no refusal.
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

	/// The records of `T` that `request` lists from `offset` on, and where the
	/// next page of them begins.
	pub async fn page<T: WireListed>(
		&self,
		action: &'static str,
		request: Request,
		offset: usize,
		limit: usize,
	) -> Result<(Vec<T>, Option<usize>)> {
		let request = request
			.with_param("request.limit", &limit.to_string())
			.with_param("request.offset", &offset.to_string());
		let mut answer = self.read::<Json>(action, request).await?;
		let total = answer["PaginationResponse"]["TotalResults"].as_u64();
		let records = match answer.get_mut(T::RECORDS).map(Json::take) {
			// one of none may be answered as either
			Some(Json::Null) => Vec::new(),
			Some(records) => serde_json::from_value::<Vec<T>>(records)?,
			None => {
				return Err(Self::failure(
					action,
					ApiFailureKind::Invalid,
					format!("the answer holds no `{}`", T::RECORDS),
				));
			}
		};
		let end = offset + records.len();
		let total = total.map_or(end, |total| total as usize);
		// a page of none is the last, whatever the total says
		let next = (!records.is_empty() && end < total).then_some(end);
		(records, next).xok()
	}

	/// Every record of `T` that `request` lists.
	pub async fn all<T: WireListed>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<Vec<T>> {
		let mut all = Vec::new();
		let mut offset = Some(0);
		while let Some(from) = offset {
			let request = Self::again(&request);
			let (records, next) =
				self.page(action, request, from, Self::MOST).await?;
			all.extend(records);
			offset = next;
		}
		all.xok()
	}

	/// Shared with a feed, which answers as its product does.
	pub fn shared(&self) -> Arc<dyn ProductProvider> { Arc::new(self.clone()) }

	/// A read of the same.
	fn again(request: &Request) -> Request {
		Request::from_parts(request.request_parts().clone(), default())
	}

	/// The clock of the business.
	pub async fn zone(&self) -> Result<TimeZoneId> {
		let held = || {
			self.zone
				.lock()
				.unwrap_or_else(PoisonError::into_inner)
				.clone()
		};
		if let Some(zone) = held() {
			return zone.xok();
		}
		let zone = WireSite::read(&self.api, self.site).await?.zone()?;
		*self.zone.lock().unwrap_or_else(PoisonError::into_inner) =
			Some(zone.clone());
		zone.xok()
	}
}
