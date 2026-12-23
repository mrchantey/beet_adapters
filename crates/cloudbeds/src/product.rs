//! [`Cloudbeds`], the reservations and nights of one property.
use crate::hook::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

/// The reservations and nights of one property an account reaches, ie
/// `<Cloudbeds account=$entity:inn verbs=["bookings", "stays"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Cloudbeds>)]
pub struct Cloudbeds {
	/// The [`CloudbedsAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The property by name or id, needed where the account reaches several.
	#[reflect(default)]
	pub tenant: Option<SmolStr>,
	/// The rate plan its nights are read, priced and booked at, by name or id.
	/// Absent for each room type's base rate.
	#[reflect(default)]
	pub rate: Option<SmolStr>,
	/// How a booking made here is to be paid, `cash` by default: that,
	/// `credit`, `ebanking` or `pay_pal`, as the property takes. No money moves
	/// by it.
	#[reflect(default)]
	pub payment_method: Option<SmolStr>,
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

/// One property's part of the API, which is each of its contracts.
#[derive(Clone)]
pub(crate) struct CloudbedsProperty {
	pub api: ApiClient,
	pub tenant: TenantRef,
	pub rate: Option<SmolStr>,
	pub payment_method: SmolStr,
	/// What it sells in, asked for once. Never held across the call.
	currency: Arc<Mutex<Option<Currency>>>,
}

impl Cloudbeds {
	/// A property is allowed
	/// [five requests a second](https://developers.cloudbeds.com/docs/faq),
	/// and one going past them often may lose its key, so one waits for
	/// another.
	const PACE: Pace = Pace {
		at_once: 1,
		per_second: 5,
		per_minute: 150,
		..Pace::UNLIMITED
	};
}

impl ProductTag for Cloudbeds {
	const ID: &'static str = "cloudbeds";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	fn tenant(&self) -> Option<&str> { self.tenant.as_deref() }

	/// `read:hotel` tells which property is meant, and what it sells in.
	fn scopes() -> Vec<ScopeNeed> {
		const READ: &str = "read:hotel read:reservation";
		const WRITE: &str = "read:hotel read:reservation write:reservation";
		[
			("bookings/list", READ),
			("bookings/get", READ),
			("bookings/answer", WRITE),
			("bookings/reschedule", WRITE),
			("bookings/cancel", WRITE),
			("watch/bookings", READ),
			("stays/units", "read:hotel read:room"),
			("stays/nights", "read:hotel read:rate"),
			("stays/quote", "read:hotel read:rate"),
			// its schema has a price written under `read:rate`, there being no
			// scope of writing one
			("stays/set-nights", "read:hotel read:rate read:room"),
			(
				"stays/book",
				"read:hotel read:room read:rate read:reservation \
				 write:reservation",
			),
		]
		.into_iter()
		.map(|(used_by, scopes)| ScopeNeed {
			used_by,
			any_of: vec![ScopeSet::parse(scopes)],
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		let tenant = mount.tenant()?;
		let api = mount
			.api(
				Url::parse(CloudbedsAccount::BASE)?,
				Audience::Account,
				CloudbedsReader,
			)?
			.with_tenant(
				tenant.clone(),
				TenantPlacement::Header("x-property-id".into()),
			);
		let property = CloudbedsProperty {
			api: mount.paced(api, Self::PACE)?,
			tenant,
			rate: self.rate.clone(),
			payment_method: self
				.payment_method
				.clone()
				.unwrap_or_else(|| "cash".into()),
			currency: default(),
		};
		mount.contract(Bookings::new(property.clone()))?;
		mount.contract(Stays::new(property.clone()))?;
		mount.feed(property.feed());
		mount.hook(CloudbedsHook { property });
		OK
	}
}

impl ProductProvider for CloudbedsProperty {
	fn id(&self) -> &'static str { Cloudbeds::ID }
	fn describe(&self) -> String { format!("cloudbeds {:?}", self.tenant) }
}

impl CloudbedsProperty {
	/// An error of Cloudbeds' own kind for what it was never asked, or
	/// answered with no error.
	pub fn failure(
		action: &str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: Cloudbeds::ID.into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}

	/// Whether Cloudbeds refused with this kind.
	pub fn is_failure(err: &BevyError, kind: ApiFailureKind) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.kind == kind)
	}

	/// The id each request names its property by.
	pub async fn property_id(&self) -> Result<SmolStr> {
		self.tenant.get().await?.id.xok()
	}

	/// Ask for `request`, a read, which names the property itself.
	pub async fn read<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<T> {
		self.api.send(action, request, Resend::Safe).await?.json()
	}

	/// Send `fields` and the property as a form, which is how every write but
	/// one is read.
	pub async fn write<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
		fields: Vec<(String, String)>,
		resend: Resend,
	) -> Result<T> {
		let form = fields
			.iter()
			.fold(Request::get(""), |form, (name, value)| {
				form.with_param(name, value)
			})
			.with_param("propertyID", &self.property_id().await?);
		let request = request
			.with_header_raw(
				"content-type",
				"application/x-www-form-urlencoded",
			)
			.with_body(form.query_string());
		self.api.send(action, request, resend).await?.json()
	}

	/// What it sells in, asked for once.
	pub async fn currency(&self) -> Result<Currency> {
		let held = *self.held_currency();
		if let Some(currency) = held {
			return currency.xok();
		}
		let id = self.property_id().await?;
		let currency = CloudbedsAccount::properties(&self.api)
			.await?
			.into_iter()
			.find(|property| property.property_id.0 == id)
			.and_then(|property| property.currency.into_iter().next())
			.ok_or_else(|| {
				bevyhow!("Cloudbeds names no currency for property `{id}`")
			})?;
		let currency = Currency::parse(&currency.code)?;
		*self.held_currency() = Some(currency);
		currency.xok()
	}

	fn held_currency(&self) -> std::sync::MutexGuard<'_, Option<Currency>> {
		self.currency.lock().unwrap_or_else(PoisonError::into_inner)
	}

	/// Shared with a feed, which answers as its product does.
	pub fn shared(&self) -> Arc<dyn ProductProvider> { Arc::new(self.clone()) }
}

#[cfg(test)]
mod test {
	use super::*;

	/// One request at a time still passes five a second where answers are
	/// quick.
	#[beet::test]
	fn paces_each_second() { Cloudbeds::PACE.per_second.xpect_eq(5); }
}
