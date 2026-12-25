//! The places a trip goes between: found by their name, and named in a
//! request.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The stops, stations, wharves, addresses and points of interest a name finds,
/// the best match first.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TransportNswPlaces(
	/// A name or an address, ie `Circular Quay`, or the id of a stop.
	#[param]
	search: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let places = ProductMount::own_of::<TransportNswClient>(&cx.caller)
		.await?
		.places(&search)
		.await?;
	MediaBytes::serialize(MediaType::Json, &places)
}

/// Somewhere a trip may begin or end.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct TransportPlace {
	pub id: SmolStr,
	pub name: SmolStr,
	/// Transport for NSW's own word, ie `stop`, `platform` or `singlehouse`.
	pub kind: SmolStr,
	/// What stops there.
	pub served_by: Vec<TransportKind>,
	pub position: Option<TransportPosition>,
	/// The id of the stop a platform is of.
	pub station: Option<SmolStr>,
	/// How well it matches, the higher the better.
	pub quality: Option<f64>,
	/// Whether it is the one best match.
	pub is_best: bool,
}

/// A place on the map, in degrees.
#[derive(Debug, Clone, Copy, PartialEq, Reflect, Serialize, Deserialize)]
pub struct TransportPosition {
	pub latitude: f64,
	pub longitude: f64,
}

/// What a leg of a trip is made by.
#[derive(
	Debug, Clone, PartialEq, Eq, Hash, Reflect, Serialize, Deserialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum TransportKind {
	Train,
	LightRail,
	Bus,
	Coach,
	Ferry,
	SchoolBus,
	/// A vehicle that comes only for whoever booked it with its operator, its
	/// times showing about when one might.
	OnDemand,
	Walk,
	Bicycle,
	/// Any other, by the name it is given or else the number, ie `Metro`.
	#[serde(untagged)]
	Unknown(SmolStr),
}

/// Where a trip begins or ends, as a request names it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TransportEnd {
	Stop(SmolStr),
	Position(TransportPosition),
}

/// An end and what it is called, for whoever asked by a name.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TransportFound {
	pub name: SmolStr,
	pub end: TransportEnd,
	/// The id of the platform, where that is what was found.
	pub platform: Option<SmolStr>,
}

impl TransportPlace {
	pub(crate) const STOP: &'static str = "stop";
	const PLATFORM: &'static str = "platform";

	/// `None` for one with no id, which nothing could be asked of.
	fn read(place: WireLocation) -> Option<Self> {
		let id = place.id.clone()?;
		Self {
			name: place
				.name
				.clone()
				.or(place.disassembled_name.clone())
				.unwrap_or_else(|| id.clone()),
			kind: place.kind.clone().unwrap_or_default(),
			served_by: place
				.modes
				.iter()
				.flatten()
				.map(|class| TransportKind::read(Some(*class), None))
				.collect(),
			position: place.position(),
			station: place.station(),
			quality: place.match_quality,
			is_best: place.is_best.unwrap_or_default(),
			id,
		}
		.xsome()
	}

	/// How a trip names it: a stop by its id, a platform by that of its stop,
	/// and anything else by where it is, which is how the manual has a trip
	/// begin where no stop is.
	fn end(&self) -> Option<TransportEnd> {
		let position = self.position.map(TransportEnd::Position);
		match self.kind.as_str() {
			Self::STOP => TransportEnd::Stop(self.id.clone()).xsome(),
			Self::PLATFORM => {
				self.station.clone().map(TransportEnd::Stop).or(position)
			}
			_ => position,
		}
	}
}

impl TransportPosition {
	/// # Errors
	/// Errors for one that is nowhere, ie its two numbers the wrong way around.
	pub fn new(latitude: f64, longitude: f64) -> Result<Self> {
		if !(-90.0..=90.0).contains(&latitude)
			|| !(-180.0..=180.0).contains(&longitude)
		{
			bevybail!(
				"`{latitude},{longitude}` is nowhere: a latitude comes first, \
				 ie `-33.8841,151.2063`"
			);
		}
		Self {
			latitude,
			longitude,
		}
		.xok()
	}

	/// A latitude and a longitude, ie `-33.8841,151.2063`, `None` for anything
	/// that is not two numbers.
	fn parse(text: &str) -> Option<Result<Self>> {
		let (latitude, longitude) = text.split_once(',')?;
		let latitude = latitude.trim().parse::<f64>().ok()?;
		let longitude = longitude.trim().parse::<f64>().ok()?;
		Self::new(latitude, longitude).xsome()
	}
}

impl TransportKind {
	/// By the manual's 4.3.1, which has no number for the metro.
	pub(crate) fn read(class: Option<i64>, name: Option<SmolStr>) -> Self {
		match class {
			Some(1) => Self::Train,
			Some(4) => Self::LightRail,
			Some(5) => Self::Bus,
			Some(7) => Self::Coach,
			Some(9) => Self::Ferry,
			Some(11) => Self::SchoolBus,
			Some(99 | 100) => Self::Walk,
			Some(107) => Self::Bicycle,
			class => Self::Unknown(
				name.or(class.map(|class| class.to_string().into()))
					.unwrap_or_else(|| "unknown".into()),
			),
		}
	}
}

impl TransportEnd {
	/// Its type and its name, a coordinate being its longitude first (4.3.4).
	pub fn to_params(&self) -> (&'static str, String) {
		match self {
			Self::Stop(id) => (TransportPlace::STOP, id.to_string()),
			Self::Position(TransportPosition {
				latitude,
				longitude,
			}) => ("coord", format!("{longitude:.6}:{latitude:.6}:EPSG:4326")),
		}
	}
}

impl TransportNswClient {
	/// How many places a search answers at most, as the manual's own do.
	const FOUND: &'static str = "10";

	/// The places `search` finds, the best match first.
	pub async fn places(&self, search: &str) -> Result<Vec<TransportPlace>> {
		const ACTION: &str = "find places";
		let search = search.trim();
		if search.is_empty() {
			bevybail!("say what to look for, ie `Circular Quay`");
		}
		// "it will ensure only locations with a type of stop are returned"
		let kind = match Self::is_id(search) {
			true => TransportPlace::STOP,
			false => "any",
		};
		let found = self
			.read::<WirePlaces>(ACTION, "stop_finder", &[
				("type_sf", kind),
				("name_sf", search),
				("anyMaxSizeHitList", Self::FOUND),
				("TfNSWSF", "true"),
			])
			.await?;
		let mut places = Self::listed(ACTION, found.locations)?
			.into_iter()
			.filter_map(TransportPlace::read)
			.collect::<Vec<_>>();
		places.sort_by(|left, right| {
			right.is_best.cmp(&left.is_best).then(
				right
					.quality
					.unwrap_or_default()
					.total_cmp(&left.quality.unwrap_or_default()),
			)
		});
		places.xok()
	}

	/// Every id of a stop the manual has is a number.
	fn is_id(text: &str) -> bool {
		!text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
	}

	/// What `text` names: a stop's id, a latitude and a longitude, or the one
	/// place that matches a name best.
	///
	/// # Errors
	/// Errors where a name is as good for several places, "1 Main Road" being
	/// in many a suburb, and says which.
	pub(crate) async fn find(&self, text: &str) -> Result<TransportFound> {
		let text = text.trim();
		if Self::is_id(text) {
			return TransportFound {
				name: text.into(),
				end: TransportEnd::Stop(text.into()),
				platform: None,
			}
			.xok();
		}
		if let Some(position) = TransportPosition::parse(text) {
			return TransportFound {
				name: text.into(),
				end: TransportEnd::Position(position?),
				platform: None,
			}
			.xok();
		}
		let places = self.places(text).await?;
		let is_alone = match places.as_slice() {
			[] => bevybail!("no place is called `{text}`"),
			[_] => true,
			[best, next, ..] => {
				best.is_best
					&& best.quality.is_some_and(|quality| {
						next.quality.is_none_or(|next| quality > next)
					})
			}
		};
		if !is_alone {
			let names = places
				.iter()
				.map(|place| match place.kind.as_str() {
					TransportPlace::STOP => {
						format!("{} ({})", place.name, place.id)
					}
					_ => place.name.to_string(),
				})
				.collect::<Vec<_>>();
			bevybail!(
				"`{text}` may be any of these, so name one in full or by its \
				 id: {}",
				names.join("; ")
			);
		}
		let best = &places[0];
		TransportFound {
			name: best.name.clone(),
			end: best.end().ok_or_else(|| {
				bevyhow!("no answer says where `{}` is", best.name)
			})?,
			platform: (best.kind == TransportPlace::PLATFORM)
				.then(|| best.id.clone()),
		}
		.xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// "Longitude is first" in a request, and last everywhere else.
	#[beet::test]
	fn names_a_position() {
		let position = TransportPosition::parse("-33.884080, 151.206290")
			.unwrap()
			.unwrap();
		TransportEnd::Position(position)
			.to_params()
			.1
			.as_str()
			.xpect_eq("151.206290:-33.884080:EPSG:4326");
		TransportPosition::parse("151.206290,-33.884080")
			.unwrap()
			.xpect_err();
		TransportPosition::parse("Main Road, Hay").xpect_none();
	}
}
