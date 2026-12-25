//! [`BookingCom`], what one host has on it.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// A host's guests and their bookings, worked through the browser the host is
/// signed in with, ie
/// `<BookingCom browser=$entity:browser verbs=["bookings"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<BookingCom>)]
pub struct BookingCom {
	/// The browser it is worked in, ie a `<WebDriverBrowser/>`.
	#[entities]
	pub browser: Entity,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `posts`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to load the inbox again, ten minutes by default. What arrives
	/// in between is watched for.
	#[reflect(default)]
	pub every: Option<Duration>,
	/// The address of the site the host uses, `https://admin.booking.com` by
	/// default.
	#[reflect(default)]
	pub site: Option<SmolStr>,
	/// How long a page may take to show what is looked for, 15 seconds by
	/// default.
	#[reflect(default)]
	pub wait: Option<Duration>,
}

impl ProductTag for BookingCom {
	const ID: &'static str = "booking_com";
	fn source(&self) -> ProductSource { ProductSource::Browser(self.browser) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }

	/// None, whoever is signed in being asked for nothing.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }

	fn land(&self, mount: &mut ProductMount) -> Result {
		LettingSite::new(mount, BookingComNames::pages(), self.site.as_deref())?
			.with_every(self.every)
			.with_wait(self.wait)
			.land(mount, "booking_com/thread-for/:booking")
	}
}
