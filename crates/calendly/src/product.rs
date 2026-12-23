//! [`Calendly`], the meetings one person holds.
use crate::hook::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// The meetings booked with the person whose token it is, and the times they
/// are open for, ie
/// `<Calendly account=$entity:work verbs=["bookings", "appointments"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Calendly>)]
pub struct Calendly {
	/// The [`CalendlyAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `bookings`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, ten minutes by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

/// One person's part of the API, which is each of its contracts.
#[derive(Clone)]
pub(crate) struct CalendlyDesk {
	pub api: ApiClient,
	pub account: VendorAccount,
}

impl Calendly {
	/// What a paid plan is
	/// [allowed](https://developer.calendly.com/api-docs/overview/rate-limits).
	/// A free one is allowed a tenth, and past it is told how long to wait.
	const PACE: Pace = Pace {
		at_once: 4,
		per_minute: 500,
		..Pace::UNLIMITED
	};
}

impl ProductTag for Calendly {
	const ID: &'static str = "calendly";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }

	/// By [the scopes page](https://developer.calendly.com/docs/authentication/scopes),
	/// `users:read` telling whose they are and in which time zone, a watch
	/// asking for the webhooks `changes/register` subscribes too.
	fn scopes() -> Vec<ScopeNeed> {
		const READ: &str = "users:read scheduled_events:read";
		[
			("bookings/list", READ),
			("bookings/get", READ),
			("bookings/cancel", "users:read scheduled_events:write"),
			(
				"watch/bookings",
				"users:read scheduled_events:read webhooks:read webhooks:write",
			),
			("appointments/services", "users:read event_types:read"),
			("appointments/slots", "users:read event_types:read"),
			(
				"appointments/book",
				"users:read event_types:read scheduled_events:write",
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
		let api = mount.api(
			Url::parse(CalendlyAccount::BASE)?,
			Audience::Account,
			CalendlyReader,
		)?;
		let desk = CalendlyDesk {
			api: mount.paced(api, Self::PACE)?,
			account: mount.account()?.clone(),
		};
		mount.contract(Bookings::new(desk.clone()))?;
		mount.contract(Appointments::new(desk.clone()))?;
		mount.feed(desk.feed());
		mount.hook(CalendlyHook { desk });
		OK
	}
}

impl ProductProvider for CalendlyDesk {
	fn id(&self) -> &'static str { Calendly::ID }
	fn describe(&self) -> String { format!("calendly {}", self.account.name()) }
}

impl CalendlyDesk {
	/// An error of Calendly's own kind for what it was never asked, or
	/// answered with no error.
	pub fn failure(
		action: &str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: Calendly::ID.into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}

	/// What Calendly refused with, `None` where it was no refusal.
	pub fn refusal(err: &BevyError) -> Option<&ApiFailure> {
		err.downcast_ref::<ApiError>().map(|err| &err.failure)
	}

	/// Whose token it is, asked for each time, since they may move to another
	/// time zone.
	pub async fn user(&self) -> Result<WireUser> {
		CalendlyAccount::user(&self.api).await
	}

	/// The whole address of the `id` of a `kind`, ie `event_types`.
	pub fn uri(kind: &str, id: &str) -> String {
		format!("{}/{kind}/{id}", CalendlyAccount::BASE)
	}

	/// Ask for `request`, a read.
	pub async fn read<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<T> {
		self.api.send(action, request, Resend::Safe).await?.json()
	}

	/// Everyone with a place at a meeting, whether or not they still have it.
	pub async fn invitees(
		&self,
		event: &WireEvent,
	) -> Result<Vec<WireInvitee>> {
		let path = format!("scheduled_events/{}/invitees", event.uri.id()?);
		let mut invitees = Vec::new();
		let mut page = None;
		loop {
			let answer = self
				.read::<WirePage<WireInvitee>>(
					"list invitees",
					WirePage::<WireInvitee>::request(
						Request::get(&path),
						WirePage::<WireInvitee>::MOST,
						page.as_ref(),
					),
				)
				.await?;
			page = answer.next();
			invitees.extend(answer.collection);
			if page.is_none() {
				return invitees.xok();
			}
		}
	}

	/// Shared with a feed, which answers as its product does.
	pub fn shared(&self) -> Arc<dyn ProductProvider> { Arc::new(self.clone()) }
}

#[cfg(test)]
mod test {
	use super::*;

	/// What `changes/register` lists, ends and makes needs both.
	#[beet::test]
	fn names_the_webhook_scopes() {
		let needs = Calendly::scopes();
		let watched = needs
			.iter()
			.find(|need| need.used_by == "watch/bookings")
			.unwrap();
		watched.any_of[0]
			.covers(&ScopeSet::parse("webhooks:read webhooks:write"))
			.xpect_true();
	}
}
