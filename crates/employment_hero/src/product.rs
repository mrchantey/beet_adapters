//! [`EmploymentHero`], the roster of one organization.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

/// Who works at one organization, when they are due and when they worked, ie
/// `<EmploymentHero account=$entity:cafe verbs=["staff"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<EmploymentHero>)]
pub struct EmploymentHero {
	/// The [`EmploymentHeroAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The organization by name or id, needed where the account reaches
	/// several.
	#[reflect(default)]
	pub tenant: Option<SmolStr>,
	/// The time zone rosters are written in, ie `Australia/Sydney`. The
	/// organization's own by default.
	#[reflect(default)]
	pub zone: Option<SmolStr>,
	/// The zone of each workplace that keeps another, since Employment Hero
	/// writes a shift in the time of the place it is at and names no zone.
	#[reflect(default)]
	pub zones: Vec<WorkplaceZone>,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `shifts`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, five minutes by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

/// The time zone one workplace keeps.
#[derive(Debug, Default, Clone, PartialEq, Reflect)]
#[reflect(Default)]
pub struct WorkplaceZone {
	/// A work site, or a cost centre where the organization rosters by those,
	/// by name or id.
	pub workplace: SmolStr,
	/// Its zone, ie `Australia/Perth`.
	pub zone: SmolStr,
}

impl EmploymentHero {
	/// By [its limits](https://developer.employmenthero.com/api-references/introduction#errors),
	/// of 20 a second and 100 a minute.
	const PACE: Pace = Pace {
		at_once: 10,
		per_second: 20,
		per_minute: 100,
	};
}

/// One organization's part of the API, which is its contract.
#[derive(Clone)]
pub(crate) struct EmploymentHeroRoster {
	pub api: ApiClient,
	pub organization: TenantRef,
	/// The zone of every place `zones` does not name, asked for once.
	zone: Arc<Mutex<Option<TimeZoneId>>>,
	zones: Arc<Vec<(SmolStr, TimeZoneId)>>,
	/// Held while a shift is made, which is told from the others by listing
	/// them before and after.
	pub making: Arc<async_lock::Mutex<()>>,
}

impl ProductTag for EmploymentHero {
	const ID: &'static str = "employment_hero";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	fn tenant(&self) -> Option<&str> { self.tenant.as_deref() }
	/// They are the application's own, and their names are published nowhere.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }

	fn land(&self, mount: &mut ProductMount) -> Result {
		let zone = self.zone.as_deref().map(TimeZoneId::parse).transpose()?;
		let zones = self
			.zones
			.iter()
			.map(|held| {
				(held.workplace.clone(), TimeZoneId::parse(&held.zone)?).xok()
			})
			.collect::<Result<Vec<_>>>()?;
		let api = mount.api(
			Url::parse(EmploymentHeroAccount::BASE)?,
			Audience::Account,
			EmploymentHeroReader,
		)?;
		let roster = EmploymentHeroRoster {
			api: mount.paced(api, Self::PACE)?,
			organization: mount.tenant()?,
			zone: Arc::new(Mutex::new(zone)),
			zones: Arc::new(zones),
			making: default(),
		};
		mount.contract(StaffClient::new(roster.clone()))?;
		mount.feed(roster.feed());
		OK
	}
}

impl ProductProvider for EmploymentHeroRoster {
	fn id(&self) -> &'static str { EmploymentHero::ID }
	fn describe(&self) -> String {
		format!("employment_hero {:?}", self.organization)
	}
}

impl EmploymentHeroRoster {
	/// An error of Employment Hero's own kind for what it was never asked, or
	/// answered with no error.
	pub fn failure(
		action: &str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: EmploymentHero::ID.into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}

	/// What Employment Hero refused as, `None` where it was no refusal.
	pub fn refusal(err: &BevyError) -> Option<ApiFailureKind> {
		err.downcast_ref::<ApiError>().map(|err| err.failure.kind)
	}

	/// The address of `rest` beneath the organization.
	pub async fn path(&self, rest: &str) -> Result<String> {
		let id = self.organization.get().await?.id;
		let id = WireId::path("organization", &id)?;
		match rest {
			"" => format!("organisations/{id}"),
			rest => format!("organisations/{id}/{rest}"),
		}
		.xok()
	}

	/// Ask for the one record at `rest`.
	pub async fn read<T: DeserializeOwned>(
		&self,
		action: &'static str,
		rest: &str,
	) -> Result<T> {
		let request = Request::get(self.path(rest).await?);
		self.api
			.send(action, request, Resend::Safe)
			.await?
			.json::<WireData<T>>()?
			.data
			.xok()
	}

	/// The page of `rest` that `page` names, narrowed by `params`.
	pub async fn page<T: DeserializeOwned>(
		&self,
		action: &'static str,
		rest: &str,
		params: &[(&str, String)],
		page: Option<PageCursor>,
	) -> Result<Paged<T>> {
		let path = self.path(rest).await?;
		WirePage::<T>::read(&self.api, action, &path, params, page).await
	}

	/// Every record of `rest`, narrowed by `params`.
	pub async fn all<T: DeserializeOwned>(
		&self,
		action: &'static str,
		rest: &str,
		params: &[(&str, String)],
	) -> Result<Vec<T>> {
		let path = self.path(rest).await?;
		WirePage::<T>::all(&self.api, action, &path, params).await
	}

	/// The zone of whatever is nowhere in particular.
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
		let zone = self
			.read::<WireOrganizationZone>("read the organization", "")
			.await?
			.time_zone
			.unwrap_or_default();
		let zone = TimeZoneId::parse(&zone).map_err(|_| {
			bevyhow!(
				"Employment Hero gives this organization's time zone as \
				 `{zone}`, which names none: say which on its tag, ie \
				 `zone=\"Australia/Sydney\"`"
			)
		})?;
		*self.zone.lock().unwrap_or_else(PoisonError::into_inner) =
			Some(zone.clone());
		zone.xok()
	}

	/// The zone of the workplace any of `names` is the name or id of.
	pub async fn zone_of(
		&self,
		names: &[&Option<SmolStr>],
	) -> Result<TimeZoneId> {
		let named = self.zones.iter().find(|(workplace, _)| {
			names.iter().any(|name| name.as_ref() == Some(workplace))
		});
		match named {
			Some((_, zone)) => zone.clone().xok(),
			None => self.zone().await,
		}
	}

	/// Shared with a feed, which answers as its product does.
	pub fn shared(&self) -> Arc<dyn ProductProvider> { Arc::new(self.clone()) }
}

#[cfg(test)]
mod test {
	use super::*;

	/// Both published limits are kept, by the second and by the minute.
	#[beet::test]
	fn paces_by_both_limits() {
		EmploymentHero::PACE.per_second.xpect_eq(20);
		EmploymentHero::PACE.per_minute.xpect_eq(100);
	}
}
