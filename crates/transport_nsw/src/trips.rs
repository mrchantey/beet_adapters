//! Trips from one place to another, by public transport or by bicycle.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Ways to get from one place to another, those leaving soonest first, or those
/// arriving latest first where `arrive` is given.
///
/// A place is a stop's id, a latitude and a longitude, or a name that one place
/// matches best. A time is what Sydney's clocks read, ie `2026-12-24T17:56`, or
/// one with its offset.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TransportNswTrips(
	/// Where to begin, ie `Circular Quay` or `-33.8841,151.2063`.
	#[param]
	from: SmolStr,
	/// Where to end.
	#[param]
	to: SmolStr,
	/// Leave no earlier than this, now by default.
	#[param]
	leave: Option<SmolStr>,
	/// Arrive no later than this.
	#[param]
	arrive: Option<SmolStr>,
	/// Only trips a wheelchair can make.
	#[param]
	wheelchair: bool,
	/// Ride the whole way: `easier`, `moderate` or `direct`.
	#[param]
	bicycle: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let when = match (leave, arrive) {
		(Some(_), Some(_)) => {
			bevybail!("a trip goes by when to `leave` or when to `arrive`")
		}
		(None, Some(arrive)) => {
			TransportWhen::Arrive(TransportTime::parse(&arrive)?)
		}
		(Some(leave), None) => {
			TransportWhen::Leave(TransportTime::parse(&leave)?)
		}
		(None, None) => TransportWhen::Leave(TransportTime::now()),
	};
	let trips = ProductMount::own_of::<TransportNswClient>(&cx.caller)
		.await?
		.trips(&from, &to, TransportTripWish {
			when,
			wheelchair,
			bicycle: bicycle
				.map(|ride| TransportRide::parse(&ride))
				.transpose()?,
		})
		.await?;
	MediaBytes::serialize(MediaType::Json, &trips)
}

/// What a trip is to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransportTripWish {
	pub when: TransportWhen,
	/// Whether each part of it must take a wheelchair.
	pub wheelchair: bool,
	/// By bicycle the whole way, and how.
	pub bicycle: Option<TransportRide>,
}

/// The time a trip goes by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportWhen {
	/// No earlier than this.
	Leave(TransportTime),
	/// No later than this.
	Arrive(TransportTime),
}

/// How hard a ride may be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportRide {
	/// Few hills and few busy roads.
	Easier,
	/// The occasional hill, and some roads.
	Moderate,
	/// The least time, over steeper hills and busy roads.
	Direct,
}

/// The trips between two places, and which places those were taken to be.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct TransportTrips {
	pub from: SmolStr,
	pub to: SmolStr,
	pub trips: Vec<TransportTrip>,
}

/// One way to get there.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct TransportTrip {
	pub departs: Option<TransportMoment>,
	pub arrives: Option<TransportMoment>,
	/// How many times to change from one service to another.
	pub changes: Option<u32>,
	/// Whether a part of it runs only for who booked it, its times then being
	/// about when it might.
	pub needs_booking: bool,
	pub legs: Vec<TransportLeg>,
}

/// One vehicle, walk or ride of a trip.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct TransportLeg {
	pub kind: TransportKind,
	/// What the line is called, ie `T8`.
	pub line: Option<SmolStr>,
	/// Where the vehicle goes on to, as its front says.
	pub towards: Option<SmolStr>,
	pub from: TransportCall,
	pub to: TransportCall,
	/// Where it stops on the way.
	pub between: Vec<TransportCall>,
	pub seconds: Option<u64>,
	/// Assumed to be in meters, no page saying so.
	pub distance: Option<f64>,
	/// Whether the vehicle takes a wheelchair, `None` where nothing says.
	pub wheelchair: Option<bool>,
	/// Whether its floor is low, `None` where nothing says.
	pub low_floor: Option<bool>,
	/// Which cars of a train to be in, where it is longer than a platform.
	pub cars: Option<TransportCars>,
	/// What is wrong along it.
	pub alerts: Vec<TransportAlert>,
	/// What else helps whoever travels it.
	pub hints: Vec<String>,
}

/// A stop of a service, and when it is there.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct TransportCall {
	/// `None` for somewhere that is no stop.
	pub id: Option<SmolStr>,
	pub name: SmolStr,
	pub arrives: Option<TransportMoment>,
	pub departs: Option<TransportMoment>,
	/// Whether a wheelchair can use the stop, `None` where nothing says.
	pub wheelchair: Option<bool>,
}

/// The cars of a train that reach the platform where a leg ends, the first
/// being the front one.
#[derive(Debug, Clone, PartialEq, Eq, Reflect, Serialize, Deserialize)]
pub struct TransportCars {
	/// How many the train has.
	pub count: Option<u32>,
	pub from: Option<u32>,
	pub to: Option<u32>,
	/// The same in words, ie `first 6`, or `any`.
	pub words: SmolStr,
}

impl TransportRide {
	/// # Errors
	/// Errors for any but `easier`, `moderate` and `direct`.
	pub fn parse(text: &str) -> Result<Self> {
		match text {
			"easier" => Self::Easier,
			"moderate" => Self::Moderate,
			"direct" => Self::Direct,
			_ => bevybail!(
				"`{text}` is no way to ride: say `easier`, `moderate` or \
				 `direct`"
			),
		}
		.xok()
	}

	/// The profile and its weight of hills, "according to the table" of
	/// 4.3.12, the example above it having `MOST_DIRECT` for the last.
	fn to_params(self) -> (&'static str, &'static str) {
		match self {
			Self::Easier => ("EASIER", "0"),
			Self::Moderate => ("MODERATE", "50"),
			Self::Direct => ("MORE_DIRECT", "100"),
		}
	}
}

impl TransportCall {
	fn read(action: &'static str, stop: &WireLocation) -> Result<Self> {
		Self {
			id: stop.id.clone(),
			name: stop
				.disassembled_name
				.clone()
				.or(stop.name.clone())
				.unwrap_or_default(),
			arrives: TransportNswClient::moment(
				action,
				stop.arrival_time_planned.as_deref(),
				stop.arrival_time_estimated.as_deref(),
			)?,
			departs: TransportNswClient::moment(
				action,
				stop.departure_time_planned.as_deref(),
				stop.departure_time_estimated.as_deref(),
			)?,
			wheelchair: stop.fact(|facts| facts.is_so("WheelchairAccess")),
		}
		.xok()
	}
}

impl TransportCars {
	/// By 2.6.2, `None` where nothing is told, which is not to say that any
	/// car will do.
	fn read(facts: &WireFacts) -> Option<Self> {
		Self {
			words: facts.text("TravelInCarsMessage")?,
			count: facts.number("NumberOfCars"),
			from: facts.number("TravelInCarsFrom"),
			to: facts.number("TravelInCarsTo"),
		}
		.xsome()
	}
}

impl TransportLeg {
	fn read(action: &'static str, leg: WireLeg) -> Result<Self> {
		let transportation = leg.transportation.unwrap_or_default();
		let facts = leg.properties.unwrap_or_default();
		// "the first element in this array is the same as the leg's origin
		// element, while the last [..] is the same as the leg's destination"
		let stops = leg.stop_sequence.unwrap_or_default();
		let between = match stops.as_slice() {
			[_, between @ .., _] => between,
			_ => &[],
		};
		Self {
			kind: transportation.kind(),
			line: transportation.line(),
			towards: transportation.towards(),
			from: TransportCall::read(action, &leg.origin)?,
			to: TransportCall::read(action, &leg.destination)?,
			between: between
				.iter()
				.map(|stop| TransportCall::read(action, stop))
				.collect::<Result<_>>()?,
			seconds: leg.duration,
			distance: leg.distance,
			wheelchair: facts.is_so("PlanWheelChairAccess"),
			low_floor: facts.is_so("PlanLowFloorVehicle"),
			cars: leg.origin.fact(TransportCars::read),
			alerts: leg
				.infos
				.into_iter()
				.flatten()
				.filter_map(TransportAlert::read)
				.collect(),
			hints: leg
				.hints
				.into_iter()
				.flatten()
				.filter_map(|hint| hint.info_text)
				.filter(|hint| !hint.trim().is_empty())
				.collect(),
		}
		.xok()
	}
}

impl TransportNswClient {
	/// Ways from one place to another, each named as [`TransportNswTrips`] has
	/// it.
	pub async fn trips(
		&self,
		from: &str,
		to: &str,
		wish: TransportTripWish,
	) -> Result<TransportTrips> {
		const ACTION: &str = "plan a trip";
		// 1. where, and when
		let from = self.find(from).await?;
		let to = self.find(to).await?;
		let (from_kind, from_name) = from.end.to_params();
		let (to_kind, to_name) = to.end.to_params();
		let (by, time) = match wish.when {
			TransportWhen::Leave(time) => ("dep", time),
			TransportWhen::Arrive(time) => ("arr", time),
		};
		let (day, minute) = time.to_params()?;
		let mut params = vec![
			("depArrMacro", by),
			("itdDate", day.as_str()),
			("itdTime", minute.as_str()),
			("type_origin", from_kind),
			("name_origin", from_name.as_str()),
			("type_destination", to_kind),
			("name_destination", to_name.as_str()),
			("TfNSWTR", "true"),
		];
		// 2. how
		if wish.wheelchair {
			params.push(("wheelchair", "on"));
		}
		if let Some(ride) = wish.bicycle {
			// "The recommended values for the other variables are as shown"
			let (profile, hills) = ride.to_params();
			params.extend([
				("cycleSpeed", "16"),
				("computeMonomodalTripBicycle", "1"),
				("maxTimeBicycle", "240"),
				("onlyITBicycle", "1"),
				("useElevationData", "1"),
				("bikeProfSpeed", profile),
				("elevFac", hills),
			]);
		}
		// 3. what there is
		let found = self.read::<WireTrips>(ACTION, "trip", &params).await?;
		let trips = Self::listed(ACTION, found.journeys)?
			.into_iter()
			.map(|journey| {
				let legs = journey
					.legs
					.into_iter()
					.map(|leg| TransportLeg::read(ACTION, leg))
					.collect::<Result<Vec<_>>>()?;
				TransportTrip {
					departs: legs.first().and_then(|leg| leg.from.departs),
					arrives: legs.last().and_then(|leg| leg.to.arrives),
					changes: journey.interchanges,
					needs_booking: legs
						.iter()
						.any(|leg| leg.kind == TransportKind::OnDemand),
					legs,
				}
				.xok()
			})
			.collect::<Result<_>>()?;
		TransportTrips {
			from: from.name,
			to: to.name,
			trips,
		}
		.xok()
	}
}
