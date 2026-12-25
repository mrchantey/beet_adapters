//! [`Momence`], the bookings, classes and members of one studio.
use crate::hook::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Who has booked at a yoga, fitness or community studio, its classes and its
/// members, ie
/// `<Momence account=$entity:studio zone="Australia/Sydney" verbs=["bookings", "contacts"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Momence>)]
pub struct Momence {
	/// The [`MomenceAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The time zone the studio keeps, ie `Australia/Sydney`, which nothing a
	/// member of staff may ask says.
	pub zone: SmolStr,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `bookings`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, half an hour by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl Momence {
	/// Momence publishes no limit but for its reports, so a gentle one.
	const PACE: Pace = Pace {
		at_once: 4,
		per_minute: 120,
		..Pace::UNLIMITED
	};
}

impl ProductTag for Momence {
	const ID: &'static str = "momence";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	/// A login has none: it does whatever its member of staff may.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }

	fn land(&self, mount: &mut ProductMount) -> Result {
		let api = mount
			.api(
				Url::parse(MomenceAccount::BASE)?,
				Audience::Account,
				MomenceReader,
			)?
			.with_header("accept", "application/json");
		let client = MomenceClient::new(
			mount.paced(api, Self::PACE)?,
			mount.account()?.clone(),
			TimeZoneId::parse(&self.zone)?,
		);
		mount.own(client.clone());

		// 1. what is on, and whom a pass lets in
		mount.verb(Verb::read::<MomenceClasses>("momence/classes"));
		mount.verb(Verb::read::<MomenceGetClass>("momence/class"));
		mount.verb(Verb::read::<MomencePasses>("momence/passes"));

		// 2. who comes to a class
		mount.verb(
			Verb::shared::<MomenceAdd>("momence/add")
				.shows(MomenceClient::describe_add),
		);
		mount.verb(
			Verb::shared::<MomenceWait>("momence/wait")
				.shows(MomenceClient::describe_wait),
		);
		mount.verb(
			Verb::write::<MomenceCheckIn>("momence/check-in")
				.shows(MomenceClient::describe_place),
		);
		mount.verb(
			Verb::write::<MomenceUndoCheckIn>("momence/undo-check-in")
				.shows(MomenceClient::describe_place),
		);

		// 3. what is shared with other products
		mount.contract(Bookings::new(client.clone()))?;
		mount.contract(ContactBook::new(client.clone()))?;
		mount.feed(client.feed());
		let declared = mount
			.vendor::<MomenceAccount>()?
			.hook_secret
			.map(|name| mount.secret(&name));
		mount.hook(MomenceHook::new(client, declared));
		OK
	}
}
