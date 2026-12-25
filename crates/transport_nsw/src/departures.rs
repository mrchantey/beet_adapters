//! What leaves a stop next.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// What is about to leave a stop, station or wharf, or one platform of it.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TransportNswDepartures(
	/// A stop's id, or a name that one stop matches best, ie `Central Station`.
	#[param]
	stop: Option<SmolStr>,
	/// The id of one platform, in place of a stop's.
	#[param]
	platform: Option<SmolStr>,
	/// From when, as Sydney's clocks read it or with an offset, now by default.
	#[param]
	from: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let from = match from {
		Some(from) => TransportTime::parse(&from)?,
		None => TransportTime::now(),
	};
	let client = ProductMount::own_of::<TransportNswClient>(&cx.caller).await?;
	let departures = match (stop, platform) {
		(Some(stop), None) => client.departures(&stop, from).await?,
		(None, Some(platform)) => {
			client.platform_departures(&platform, from).await?
		}
		_ => bevybail!("name a `stop` or a `platform`, one of them"),
	};
	MediaBytes::serialize(MediaType::Json, &departures)
}

/// What leaves a place, the soonest first.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct TransportDepartures {
	/// The place asked for, as it was taken.
	pub stop: SmolStr,
	pub departures: Vec<TransportDeparture>,
}

/// One service leaving a stop.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct TransportDeparture {
	pub departs: TransportMoment,
	pub kind: TransportKind,
	/// What the line is called, ie `T8`.
	pub line: Option<SmolStr>,
	pub towards: Option<SmolStr>,
	/// Where it leaves from, with its platform for a train.
	pub place: SmolStr,
	/// Whether it runs only for who booked it, its time then being about when
	/// it might.
	pub needs_booking: bool,
}

impl TransportNswClient {
	/// What leaves `stop` from `time` on, named as [`TransportNswDepartures`]
	/// has it.
	pub async fn departures(
		&self,
		stop: &str,
		time: TransportTime,
	) -> Result<TransportDepartures> {
		let found = self.find(stop).await?;
		match (&found.platform, &found.end) {
			(Some(platform), _) => {
				self.leaving(found.name, platform, true, time).await
			}
			(None, TransportEnd::Stop(id)) => {
				self.leaving(found.name, id, false, time).await
			}
			(None, TransportEnd::Position(_)) => bevybail!(
				"`{}` is no stop: `transport_nsw/places` finds those near a \
				 name",
				found.name
			),
		}
	}

	/// What leaves the platform of this id from `time` on.
	pub async fn platform_departures(
		&self,
		platform: &str,
		time: TransportTime,
	) -> Result<TransportDepartures> {
		self.leaving(platform.into(), platform, true, time).await
	}

	async fn leaving(
		&self,
		stop: SmolStr,
		id: &str,
		is_platform: bool,
		time: TransportTime,
	) -> Result<TransportDepartures> {
		const ACTION: &str = "list departures";
		let (day, minute) = time.to_params()?;
		let mut params = vec![
			("mode", "direct"),
			("type_dm", TransportPlace::STOP),
			("name_dm", id),
			("depArrMacro", "dep"),
			("itdDate", day.as_str()),
			("itdTime", minute.as_str()),
			("TfNSWDM", "true"),
		];
		if is_platform {
			// without it the whole station is answered (5.3.2)
			params.push(("nameKey_dm", "$USEPOINT$"));
		}
		let found = self
			.read::<WireDepartures>(ACTION, "departure_mon", &params)
			.await?;
		let mut departures = Self::listed(ACTION, found.stop_events)?
			.into_iter()
			.map(|event| {
				let kind = event.transportation.kind();
				TransportDeparture {
					departs: TransportMoment {
						planned: Self::time(
							ACTION,
							&event.departure_time_planned,
						)?,
						// empty where there is none, as 4.3.2 allows for
						estimated: event
							.departure_time_estimated
							.filter(|text| !text.trim().is_empty())
							.map(|text| Self::time(ACTION, &text))
							.transpose()?,
					},
					line: event.transportation.line(),
					towards: event.transportation.towards(),
					place: event
						.location
						.disassembled_name
						.or(event.location.name)
						.unwrap_or_default(),
					needs_booking: kind == TransportKind::OnDemand,
					kind,
				}
				.xok()
			})
			.collect::<Result<Vec<_>>>()?;
		departures.sort_by_key(|departure| departure.departs.expected());
		TransportDepartures { stop, departures }.xok()
	}
}
