//! What the Trip Planner APIs answer, by the
//! [manual](https://opendata.transport.nsw.gov.au/sites/default/files/2026-04/trip-planner-api-manual-opendataproduction-v3.3.pdf),
//! its schema being behind a login. A field is an [`Option`] wherever the
//! manual does not say it is always there.
use crate::prelude::*;
use beet::prelude::*;
use serde_json::Value as Json;
use std::collections::BTreeMap;

/// Facts by their name, whose case the manual writes one way for a trip and
/// another for a departure, and whose numbers are text in one of them.
#[derive(Default, Deserialize)]
#[serde(transparent)]
pub(crate) struct WireFacts(BTreeMap<String, Json>);

impl WireFacts {
	pub fn text(&self, name: &str) -> Option<SmolStr> {
		let (_, fact) = self
			.0
			.iter()
			.find(|(held, _)| held.eq_ignore_ascii_case(name))?;
		match fact {
			Json::String(text) => SmolStr::new(text),
			Json::Number(number) => number.to_string().into(),
			Json::Bool(is_so) => is_so.to_string().into(),
			_ => return None,
		}
		.xsome()
		.filter(|text: &SmolStr| !text.trim().is_empty())
	}

	pub fn number(&self, name: &str) -> Option<u32> {
		self.text(name)?.parse().ok()
	}

	/// "due to legacy reasons, this value is a JSON "string" type", `true` for
	/// a stop and `1` for a vehicle (4.3.10).
	pub fn is_so(&self, name: &str) -> Option<bool> {
		matches!(self.text(name)?.as_str(), "true" | "1").xsome()
	}
}

/// A place, and where it is a stop of a service, when that is there.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireLocation {
	pub id: Option<SmolStr>,
	pub name: Option<SmolStr>,
	pub disassembled_name: Option<SmolStr>,
	#[serde(rename = "type")]
	pub kind: Option<SmolStr>,
	/// The latitude, then the longitude.
	pub coord: Option<Vec<f64>>,
	pub is_best: Option<bool>,
	pub match_quality: Option<f64>,
	pub modes: Option<Vec<i64>>,
	pub parent: Option<Box<WireLocation>>,
	pub properties: Option<WireFacts>,
	pub arrival_time_planned: Option<String>,
	pub arrival_time_estimated: Option<String>,
	pub departure_time_planned: Option<String>,
	pub departure_time_estimated: Option<String>,
}

impl WireLocation {
	pub fn position(&self) -> Option<TransportPosition> {
		match self.coord.as_deref()? {
			[latitude, longitude, ..] => {
				TransportPosition::new(*latitude, *longitude).ok()
			}
			_ => None,
		}
	}

	pub fn fact<T>(
		&self,
		read: impl FnOnce(&WireFacts) -> Option<T>,
	) -> Option<T> {
		self.properties.as_ref().and_then(read)
	}

	/// The stop a platform is of.
	pub fn station(&self) -> Option<SmolStr> {
		let parent = self.parent.as_ref()?;
		(parent.kind.as_deref() == Some(TransportPlace::STOP))
			.then(|| parent.id.clone())
			.flatten()
	}
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireTransportation {
	pub name: Option<SmolStr>,
	pub disassembled_name: Option<SmolStr>,
	pub number: Option<SmolStr>,
	pub icon_id: Option<i64>,
	pub product: Option<WireProduct>,
	pub destination: Option<WireLocation>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireProduct {
	pub class: Option<i64>,
	pub name: Option<SmolStr>,
	pub icon_id: Option<i64>,
}

impl WireTransportation {
	/// "On Demand services in the trip planner results are identified by
	/// `transportation:iconId:23`" (2.6.1).
	const ON_DEMAND: i64 = 23;
	/// A leg by bicycle has this icon and no class (2.6.3).
	const BICYCLE: i64 = 107;

	pub fn kind(&self) -> TransportKind {
		if self.icon_id == Some(Self::ON_DEMAND) {
			return TransportKind::OnDemand;
		}
		let product = self.product.as_ref();
		let class = product.and_then(|product| {
			product
				.class
				.or(product.icon_id.filter(|icon| *icon == Self::BICYCLE))
		});
		let name = product.and_then(|product| product.name.clone());
		TransportKind::read(class, name)
	}

	/// What the line is called, ie `T8` or `333`.
	pub fn line(&self) -> Option<SmolStr> {
		[&self.number, &self.disassembled_name, &self.name]
			.into_iter()
			.flatten()
			.find(|name| !name.trim().is_empty())
			.cloned()
	}

	pub fn towards(&self) -> Option<SmolStr> {
		self.destination.as_ref()?.name.clone()
	}
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireLeg {
	/// Seconds.
	pub duration: Option<u64>,
	pub distance: Option<f64>,
	pub origin: WireLocation,
	pub destination: WireLocation,
	pub stop_sequence: Option<Vec<WireLocation>>,
	pub transportation: Option<WireTransportation>,
	pub infos: Option<Vec<WireInfo>>,
	pub hints: Option<Vec<WireHint>>,
	pub properties: Option<WireFacts>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireHint {
	pub info_text: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct WireJourney {
	#[serde(default)]
	pub interchanges: Option<u32>,
	pub legs: Vec<WireLeg>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireStopEvent {
	pub departure_time_planned: String,
	#[serde(default)]
	pub departure_time_estimated: Option<String>,
	#[serde(default)]
	pub location: WireLocation,
	#[serde(default)]
	pub transportation: WireTransportation,
}

/// An alert, its timestamps and what it affects told by `add_info` alone.
#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct WireInfo {
	pub subtitle: Option<String>,
	pub url: Option<String>,
	pub timestamps: Option<WireTimestamps>,
	pub affected: Option<WireAffected>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireTimestamps {
	pub last_modification: Option<String>,
}

/// That a line has the fields of a [`WireTransportation`] and a stop those of a
/// [`WireLocation`] is assumed: "This includes information about route / stop
/// number and titles" (6.2.1).
#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct WireAffected {
	pub lines: Option<Vec<WireTransportation>>,
	pub stops: Option<Vec<WireLocation>>,
}

#[derive(Deserialize)]
pub(crate) struct WirePlaces {
	pub locations: Option<Vec<WireLocation>>,
}

#[derive(Deserialize)]
pub(crate) struct WireTrips {
	pub journeys: Option<Vec<WireJourney>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireDepartures {
	pub stop_events: Option<Vec<WireStopEvent>>,
}

#[derive(Deserialize)]
pub(crate) struct WireAlerts {
	pub infos: Option<WireInfos>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct WireInfos {
	pub current: Option<Vec<WireInfo>>,
}
