//! [`TransportNsw`], the tag.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Public transport across New South Wales, each part a verb of its own.
///
/// ```bsx
/// <TransportNsw account=$entity:transport
/// 	verbs=["transport_nsw"] watch=["alerts"] stops=["10101331"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<TransportNsw>)]
pub struct TransportNsw {
	#[entities]
	pub account: Entity,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `alerts` for each that comes, changes or is over.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// The ids of the stops whose alerts are watched, every alert by default.
	#[reflect(default)]
	pub stops: Vec<SmolStr>,
	/// How often to ask for the alerts, five minutes by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl ProductTag for TransportNsw {
	const ID: &'static str = "transport_nsw";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }

	/// A key has none.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }

	fn land(&self, mount: &mut ProductMount) -> Result {
		mount.vendor::<TransportNswAccount>()?;
		let api = mount.api(
			Url::parse(TransportNswAccount::BASE)?,
			Audience::Account,
			TransportNswReader,
		)?;
		let client = TransportNswClient {
			api: mount.paced(api, TransportNswClient::PACE)?,
			watched: self.stops.clone(),
		};
		mount.own(client.clone());
		mount.verb(Verb::read::<TransportNswPlaces>("transport_nsw/places"));
		mount.verb(Verb::read::<TransportNswTrips>("transport_nsw/trips"));
		mount.verb(Verb::read::<TransportNswDepartures>(
			"transport_nsw/departures",
		));
		mount.verb(Verb::read::<TransportNswAlerts>("transport_nsw/alerts"));
		mount.verb(Verb::read::<TransportNswAlert>(
			"transport_nsw/alert/:alert",
		));
		mount.feed(client.changed_alerts());
		OK
	}
}
