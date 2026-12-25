//! [`TransportNswMock`], the Trip Planner APIs as their manual has them, and
//! the suites run over it.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;

/// A small town's transport in memory, by the
/// [manual](https://opendata.transport.nsw.gov.au/sites/default/files/2026-04/trip-planner-api-manual-opendataproduction-v3.3.pdf).
/// Its places are invented but for Domestic Airport Station, the manual's own.
///
/// What the manual leaves unsaid is assumed as follows: a search that finds
/// nothing lists nothing, an unknown stop has no list at all, a request
/// lacking what its examples send is a `400`, a day and a time are those of
/// Sydney's clocks, a departure's estimate is `departureTimeEstimated`, and
/// what an alert affects is told as other lines and stops are.
#[derive(Clone)]
struct TransportNswMock(Arc<Mutex<TransportNswState>>);

struct TransportNswState {
	alerts: Vec<StoredAlert>,
	/// Whether a trip's times leave their zone out, as one of the manual's
	/// pictures has them.
	is_zoneless: bool,
}

#[derive(Clone)]
struct StoredAlert {
	title: String,
	/// Without one it is known by its title alone.
	url: Option<String>,
	modified: Timestamp,
	stop: &'static str,
}

/// The params of one request, as it sent them.
struct Asked<'a>(&'a RequestParams);

impl Asked<'_> {
	fn get(&self, name: &str) -> &str { self.0.get(name).unwrap_or_default() }

	/// The instant `itdDate` and `itdTime` say.
	fn time(&self) -> Option<Timestamp> {
		let (day, minute) = (self.get("itdDate"), self.get("itdTime"));
		if day.len() != 8 || minute.len() != 4 {
			return None;
		}
		TransportTime::parse(&format!(
			"{}-{}-{}T{}:{}",
			&day[..4],
			&day[4..6],
			&day[6..],
			&minute[..2],
			&minute[2..]
		))
		.ok()
		.map(|time| time.0)
	}
}

impl TransportNswMock {
	const AIRPORT: &'static str = "10101331";
	const POND: &'static str = "20000001";
	const POND_PLATFORM: &'static str = "2000001";
	/// Minutes from the time asked for to each trip.
	const TRIPS: [i64; 3] = [5, 20, 35];

	fn new() -> Self {
		let alert =
			|title: &str, url: Option<&str>, secs: i64, stop| StoredAlert {
				title: title.into(),
				url: url.map(Into::into),
				modified: Timestamp::from_secs(1_790_000_000 + secs),
				stop,
			};
		Self(Arc::new(Mutex::new(TransportNswState {
			alerts: vec![
				alert(
					"Trackwork on the T8",
					Some("https://alerts.example.com/trackwork"),
					10,
					Self::AIRPORT,
				),
				alert("The lift at Pond Street is out", None, 20, Self::POND),
			],
			is_zoneless: false,
		})))
	}

	fn state(&self) -> std::sync::MutexGuard<'_, TransportNswState> {
		self.0.lock().unwrap()
	}

	fn refusal(status: u16, message: &str) -> Response {
		Response::with_json(&json!({"ErrorDetails": {
			"TransactionId": "0000015d",
			"ErrorDateTime": "2026-12-24T17:56:30.000+11:00",
			"Message": message,
			"RequestedUrl": "/v1/tp/trip",
			"RequestMethod": "GET",
		}}))
		.unwrap()
		.with_status(StatusCode::new(status))
	}

	fn time_text(&self, time: Timestamp) -> String {
		let text = time.format_iso8601_secs();
		match self.state().is_zoneless {
			true => text.trim_end_matches('Z').into(),
			false => text,
		}
	}

	fn airport() -> Json {
		json!({
			"id": Self::AIRPORT,
			"name": "Domestic Airport Station, Mascot",
			"disassembledName": "Domestic Airport Station",
			"type": "stop",
			"coord": [-33.933, 151.181],
			"modes": [1, 5],
			"isGlobalId": true,
		})
	}

	fn pond() -> Json {
		json!({
			"id": Self::POND,
			"name": "Pond Street, Frogmore",
			"disassembledName": "Pond Street",
			"type": "stop",
			"coord": [-33.5, 151.5],
			"modes": [5, 9, 3],
		})
	}

	fn pond_platform() -> Json {
		json!({
			"id": Self::POND_PLATFORM,
			"name": "Pond Street, Platform 1, Frogmore",
			"disassembledName": "Pond Street, Platform 1",
			"type": "platform",
			"coord": [-33.5, 151.5],
			"parent": {
				"id": Self::POND,
				"name": "Pond Street, Frogmore",
				"type": "stop",
			},
		})
	}

	fn house(suburb: &str) -> Json {
		json!({
			"id": format!("streetID:1:{suburb}"),
			"name": format!("1 Main Road, {suburb}"),
			"type": "singlehouse",
			"buildingNumber": "1",
			"streetName": "Main Road",
			"coord": [-33.6, 151.6],
			"parent": {"id": suburb, "name": suburb, "type": "locality"},
		})
	}

	fn matched(mut place: Json, quality: u64, is_best: bool) -> Json {
		place["matchQuality"] = quality.into();
		place["isBest"] = is_best.into();
		place
	}

	/// 3.2
	fn stop_finder(&self, asked: &Asked) -> Option<Json> {
		if asked.get("TfNSWSF") != "true"
			|| asked.get("anyMaxSizeHitList").is_empty()
		{
			return None;
		}
		let name = asked.get("name_sf").to_lowercase();
		let locations = match (asked.get("type_sf"), name.as_str()) {
			("stop" | "any", Self::AIRPORT) => {
				vec![Self::matched(Self::airport(), 1000, true)]
			}
			("stop", Self::POND) => {
				vec![Self::matched(Self::pond(), 1000, true)]
			}
			("any", "domestic") => {
				vec![Self::matched(Self::airport(), 900, true)]
			}
			// the best is not told first
			("any", "pond street") => vec![
				Self::matched(Self::house("Frogmore"), 400, false),
				Self::matched(Self::pond(), 900, true),
				Self::matched(Self::pond_platform(), 700, false),
			],
			("any", "pond street platform 1") => {
				vec![Self::matched(Self::pond_platform(), 900, true)]
			}
			("any", "1 main road, frogmore") => {
				vec![Self::matched(Self::house("Frogmore"), 900, true)]
			}
			// as good for either, and one has to be the best
			("any", "1 main road") => vec![
				Self::matched(Self::house("Frogmore"), 600, true),
				Self::matched(Self::house("Lilydale"), 600, false),
			],
			("any" | "stop", _) => vec![],
			_ => return None,
		};
		json!({"version": "10.2", "locations": locations}).xsome()
	}

	/// Whether the planner knows an end of a trip.
	fn is_known(asked: &Asked, end: &str) -> Option<bool> {
		let name = asked.get(&format!("name_{end}"));
		match asked.get(&format!("type_{end}")) {
			"stop" => [Self::AIRPORT, Self::POND].contains(&name).xsome(),
			// "Longitude is first"
			"coord" => {
				let parts = name.split(':').collect::<Vec<_>>();
				let [longitude, latitude, "EPSG", "4326"] = parts[..] else {
					return None;
				};
				(longitude.starts_with("151.") && latitude.starts_with("-33."))
					.xsome()
			}
			_ => None,
		}
	}

	/// 4.3
	fn trip(&self, asked: &Asked) -> Option<Json> {
		if asked.get("TfNSWTR") != "true" {
			return None;
		}
		let time = asked.time()?;
		if !Self::is_known(asked, "origin")?
			|| !Self::is_known(asked, "destination")?
		{
			return json!({"version": "10.2"}).xsome();
		}
		let minutes = |count: i64| Duration::from_secs(count as u64 * 60);
		let starts = Self::TRIPS.map(|count| match asked.get("depArrMacro") {
			"dep" => Some(time + minutes(count)),
			"arr" => Some(time - minutes(count) - minutes(40)),
			_ => None,
		});
		let [first, second, third] = starts;
		let (first, second, third) = (first?, second?, third?);
		let journeys = if asked.get("computeMonomodalTripBicycle") == "1" {
			let is_whole = [
				("cycleSpeed", "16"),
				("maxTimeBicycle", "240"),
				("onlyITBicycle", "1"),
				("useElevationData", "1"),
			]
			.iter()
			.all(|(name, value)| asked.get(name) == *value);
			let is_ride =
				[("EASIER", "0"), ("MODERATE", "50"), ("MORE_DIRECT", "100")]
					.contains(&(
						asked.get("bikeProfSpeed"),
						asked.get("elevFac"),
					));
			if !is_whole || !is_ride {
				return None;
			}
			vec![self.ride(first)]
		} else if asked.get("wheelchair") == "on" {
			vec![self.by_train(first)]
		} else {
			vec![
				self.by_train(first),
				self.on_demand(second),
				self.by_gondola(third),
			]
		};
		json!({"version": "10.2", "journeys": journeys}).xsome()
	}

	fn call(
		&self,
		mut stop: Json,
		arrives: Option<Timestamp>,
		departs: Option<Timestamp>,
	) -> Json {
		if let Some(arrives) = arrives {
			stop["arrivalTimePlanned"] = self.time_text(arrives).into();
		}
		if let Some(departs) = departs {
			stop["departureTimePlanned"] = self.time_text(departs).into();
		}
		stop
	}

	/// A walk, then a train two minutes late whose first cars alone reach the
	/// platform.
	fn by_train(&self, time: Timestamp) -> Json {
		let minutes = |count: u64| time + Duration::from_secs(count * 60);
		let mut boards = self.call(Self::airport(), None, Some(minutes(6)));
		boards["departureTimeEstimated"] = self.time_text(minutes(8)).into();
		boards["properties"] = json!({
			"WheelchairAccess": "true",
			"NumberofCars": "8",
			"TravelInCarsFrom": "1",
			"TravelInCarsTo": "6",
			"TravelInCarsMessage": "first 6",
		});
		let mut central = self.call(
			json!({
				"id": "20000002",
				"name": "Lily Pad Station, Lilydale",
				"disassembledName": "Lily Pad Station",
				"type": "platform",
			}),
			Some(minutes(20)),
			Some(minutes(21)),
		);
		central["properties"] = json!({"WheelchairAccess": "false"});
		let mut ends = self.call(Self::pond(), Some(minutes(40)), None);
		ends["arrivalTimeEstimated"] = self.time_text(minutes(41)).into();
		json!({
			"isAdditional": false,
			"rating": 0,
			"interchanges": 0,
			"legs": [
				{
					"duration": 300,
					"distance": 250,
					"origin": self.call(Self::airport(), None, Some(time)),
					"destination": self.call(
						Self::airport(),
						Some(minutes(5)),
						None
					),
					"transportation": {
						"product": {
							"class": 100,
							"name": "footpath",
							"iconId": 100,
						},
					},
					"coords": [[-33.933, 151.181], [-33.934, 151.182]],
				},
				{
					"duration": 1980,
					"origin": boards,
					"destination": ends,
					"stopSequence": [boards, central, ends],
					"transportation": {
						"id": "nsw:020T8:X:R:sj2",
						"name": "Sydney Trains Network T8",
						"disassembledName": "T8",
						"number": "T8 Airport & South Line",
						"iconId": 1,
						"product": {
							"class": 1,
							"name": "Sydney Trains Network",
							"iconId": 1,
						},
						"destination": {"id": "9", "name": "Frogmore"},
					},
					"infos": [{
						"subtitle": "Trackwork on the T8",
						"url": "https://alerts.example.com/trackwork",
					}],
					"hints": [{"infoText": "Have your ticket ready"}],
					"properties": {
						"PlanLowFloorVehicle": "0",
						"PlanWheelChairAccess": "1",
					},
				},
			],
		})
	}

	fn on_demand(&self, time: Timestamp) -> Json {
		let ends = time + Duration::from_secs(30 * 60);
		json!({
			"interchanges": 0,
			"legs": [{
				"duration": 1800,
				"origin": self.call(Self::airport(), None, Some(time)),
				"destination": self.call(Self::pond(), Some(ends), None),
				"transportation": {
					"number": "Frogmore on demand",
					"iconId": 23,
					"product": {"class": 5, "name": "On demand", "iconId": 5},
				},
			}],
		})
	}

	/// By something the manual gives no number.
	fn by_gondola(&self, time: Timestamp) -> Json {
		let ends = time + Duration::from_secs(40 * 60);
		json!({
			"interchanges": 1,
			"legs": [{
				"origin": self.call(Self::airport(), None, Some(time)),
				"destination": self.call(Self::pond(), Some(ends), None),
				"transportation": {
					"product": {"class": 3, "name": "Gondola", "iconId": 3},
				},
			}],
		})
	}

	/// 2.6.3: no class, and a name in German.
	fn ride(&self, time: Timestamp) -> Json {
		let ends = time + Duration::from_secs(50 * 60);
		json!({
			"legs": [{
				"duration": 3000,
				"distance": 13000,
				"origin": self.call(Self::airport(), None, Some(time)),
				"destination": self.call(Self::pond(), Some(ends), None),
				"transportation": {
					"product": {"name": "Fahrrad", "iconId": 107},
				},
			}],
		})
	}

	/// 5.3
	fn departure_mon(&self, asked: &Asked) -> Option<Json> {
		if [
			("mode", "direct"),
			("type_dm", "stop"),
			("depArrMacro", "dep"),
			("TfNSWDM", "true"),
		]
		.iter()
		.any(|(name, value)| asked.get(name) != *value)
		{
			return None;
		}
		let time = asked.time()?;
		let is_platform = asked.get("nameKey_dm") == "$USEPOINT$";
		let places = match (asked.get("name_dm"), is_platform) {
			(Self::POND, false) => vec![1, 2],
			(Self::POND_PLATFORM, true) => vec![1],
			_ => return json!({"version": "10.2"}).xsome(),
		};
		let minutes = |count: u64| time + Duration::from_secs(count * 60);
		let events = places
			.into_iter()
			.map(|platform: u64| {
				let mut event = json!({
					"departureTimePlanned": self.time_text(minutes(platform)),
					"location": {
						"id": Self::POND_PLATFORM,
						"disassembledName":
							format!("Pond Street, Platform {platform}"),
					},
					"transportation": {
						"number": format!("33{platform}"),
						"product": {"class": 5, "name": "Bus"},
						"destination": {"name": "Lilydale"},
					},
					"onwardLocations": [{
						"disassembledName": "Lilydale",
						"isAccessible": true,
					}],
				});
				// the first is so late that it leaves second, and the other
				// has an empty estimate, which the example of 4.3.2 allows for
				event["departureTimeEstimated"] = match platform {
					1 => self.time_text(minutes(9)).into(),
					_ => "".into(),
				};
				event
			})
			.collect::<Vec<_>>();
		json!({"version": "10.2", "stopEvents": events}).xsome()
	}

	/// 6.2
	fn add_info(&self, asked: &Asked) -> Option<Json> {
		let day = asked.get("filterDateValid").split('-').collect::<Vec<_>>();
		let is_day = day.iter().map(|part| part.len()).eq([2, 2, 4]);
		if !is_day || asked.get("filterPublicationStatus") != "current" {
			return None;
		}
		let stop = asked.get("itdLPxx_selStop");
		let current = self
			.state()
			.alerts
			.iter()
			.filter(|alert| stop.is_empty() || alert.stop == stop)
			.map(|alert| {
				let mut told = json!({
					"subtitle": alert.title,
					"timestamps": {
						"lastModification":
							alert.modified.format_iso8601_secs(),
					},
					"affected": {
						"lines": [{"number": "T8"}],
						"stops": [{"id": alert.stop, "name": "A stop"}],
					},
				});
				if let Some(url) = &alert.url {
					told["url"] = url.as_str().into();
				}
				told
			})
			.collect::<Vec<_>>();
		match current.is_empty() {
			true => json!({"version": "10.2", "infos": {}}),
			false => {
				json!({"version": "10.2", "infos": {"current": current}})
			}
		}
		.xsome()
	}

	fn reply(&self, parts: &RequestParts) -> Response {
		let asked = Asked(parts.params());
		let is_asked = parts.method() == &HttpMethod::Get
			&& asked.get("outputFormat") == "rapidJSON"
			&& asked.get("coordOutputFormat") == "EPSG:4326";
		let path = parts.path().last().map(|path| path.as_str());
		let answer = match path {
			_ if !is_asked => None,
			Some("stop_finder") => self.stop_finder(&asked),
			Some("trip") => self.trip(&asked),
			Some("departure_mon") => self.departure_mon(&asked),
			Some("add_info") => self.add_info(&asked),
			_ => return Self::refusal(404, "No such resource"),
		};
		match answer {
			Some(answer) => Response::with_json(&answer).unwrap(),
			None => Self::refusal(400, "The request is not as documented"),
		}
	}
}

impl VendorMock for TransportNswMock {
	fn install(&self, app: &mut App) { app.add_plugins(TransportNswPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let is_known = request
				.headers
				.first_raw("authorization")
				.and_then(|sent| sent.strip_prefix("apikey "))
				.is_some_and(|sent| sent.contains(MockTransport::CREDENTIAL));
			match is_known {
				true => this.reply(&request),
				false => {
					this.refuse(&request, MockRefusal::LapsedToken).unwrap()
				}
			}
			.xok()
		})
	}

	/// By [API basics](https://opendata.transport.nsw.gov.au/developers/api-basics).
	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		// its body says the rate for either
		let limited = |detail: &str| {
			Response::with_json(
				&json!({"code": 403, "message": "Account over rate limit"}),
			)
			.unwrap()
			.with_status(StatusCode::new(403))
			.with_header("X-Error-Detail", detail)
		};
		match refusal {
			MockRefusal::LapsedToken => Self::refusal(
				401,
				"The calling application is unauthenticated.",
			),
			// for how long is not told
			MockRefusal::Throttled { .. } => limited("Account Over Rate Limit"),
			MockRefusal::QuotaSpent => limited("Account Over Quota Limit"),
			// assumed, no page telling a failure of its own
			MockRefusal::Unavailable => {
				Self::refusal(503, "Service Unavailable")
			}
			// a key has no scopes, what is asked for is public, no page tells
			// of one that is not there, and nothing has pages
			MockRefusal::RefusedScope
			| MockRefusal::Forbidden
			| MockRefusal::NotFound
			| MockRefusal::CursorExpired => return None,
		}
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut state = self.state();
		let count = state.alerts.len();
		match event {
			MockEvent::Arrives { .. } => state.alerts.push(StoredAlert {
				title: format!("Delay number {count}"),
				url: Some(format!("https://alerts.example.com/{count}")),
				modified: Timestamp::now(),
				stop: Self::POND,
			}),
			MockEvent::Changes { .. } => {
				state.alerts[0].modified = Timestamp::now();
			}
			MockEvent::Vanishes { .. } => {
				state.alerts.remove(0);
			}
		}
	}
}

/// Run `test` with a key and the tag declaring `tag` too.
async fn with_scene<Fut>(
	mock: &TransportNswMock,
	tag: &str,
	test: impl 'static + FnOnce(MockScene) -> Fut,
) where
	Fut: 'static + Future<Output = Result>,
{
	let scene = format!(
		r#"
<TransportNswAccount bx:ref="transport" name="transport" secret="TRANSPORT_NSW"/>
<Router>
	<TransportNsw account=$entity:transport {tag}/>
</Router>
"#
	);
	MockTransport::new(mock.clone())
		.run(&scene, test)
		.await
		.unwrap();
}

/// What a verb answers, asked as a command is.
async fn ask(scene: &MockScene, path: &str) -> Result<Json> {
	let router = scene
		.world()
		.with_state::<Query<Entity, With<Router>>, _>(|routers| {
			routers.iter().next()
		})
		.await
		.ok_or_else(|| bevyhow!("the scene has no router"))?;
	scene
		.world()
		.entity(router)
		.exchange(Request::get(path))
		.await
		.into_result()
		.await?
		.json()
		.await
}

fn wish() -> TransportTripWish {
	TransportTripWish {
		when: TransportWhen::Leave(
			TransportTime::parse("2026-12-24T17:00").unwrap(),
		),
		wheelchair: false,
		bicycle: None,
	}
}

const VERBS: &str = r#"verbs=["transport_nsw"]"#;

#[beet::test(timeout_ms = 60_000)]
async fn reads_conform() {
	with_scene(&TransportNswMock::new(), "", |scene| async move {
		let checks = ContractChecks::new(&scene.mock);
		let own = scene.own::<TransportNswClient>().await?;
		let client = &own;
		checks
			.read("places", || {
				let client = client.clone();
				Box::pin(async move { client.places("domestic").await })
			})
			.await?;
		checks
			.read("trips", || {
				let client = client.clone();
				Box::pin(async move {
					client
						.trips(
							TransportNswMock::AIRPORT,
							TransportNswMock::POND,
							wish(),
						)
						.await
				})
			})
			.await?;
		checks
			.read("departures", || {
				let client = client.clone();
				Box::pin(async move {
					client
						.departures(
							TransportNswMock::POND,
							TransportTime::now(),
						)
						.await
				})
			})
			.await?;
		checks
			.read("alerts", || {
				let client = client.clone();
				Box::pin(async move { client.alerts(None, None).await })
			})
			.await?;
		OK
	})
	.await;
}

/// A key proves itself and names nobody.
#[beet::test(timeout_ms = 60_000)]
async fn proves_its_key() {
	with_scene(&TransportNswMock::new(), "", |scene| async move {
		let account = scene
			.world()
			.with_state::<Query<&VendorAccount>, _>(|accounts| {
				accounts.iter().next().cloned()
			})
			.await
			.unwrap();
		account
			.check()
			.await?
			.xpect_eq(VendorAccountIdentity::default());
		scene
			.mock
			.fail_next(MockFault::Refuse(MockRefusal::LapsedToken));
		account.check().await.xpect_err();
		OK
	})
	.await;
}

#[beet::test(timeout_ms = 60_000)]
async fn its_feed_conforms() {
	let watch = r#"watch=["alerts"]"#;
	with_scene(&TransportNswMock::new(), watch, |scene| async move {
		let feed = scene.feed("alerts").await?;
		ChangeChecks::new(&scene.mock).feed(&feed).await
	})
	.await;
}

/// One changed and one that is over are each told of, and those of a stop
/// nobody watches are not.
#[beet::test(timeout_ms = 60_000)]
async fn watches_the_stops_it_names() {
	let watch = r#"watch=["alerts"] stops=["10101331"]"#;
	with_scene(&TransportNswMock::new(), watch, |scene| async move {
		let feed = scene.feed("alerts").await?;
		let event = |event: fn(SmolStr) -> MockEvent| event("alerts".into());
		feed.pass().await?.landed.xpect_eq(0);
		// at the other stop
		scene
			.mock
			.happen(event(|resource| MockEvent::Arrives { resource }));
		feed.pass().await?.landed.xpect_eq(0);
		scene
			.mock
			.happen(event(|resource| MockEvent::Changes { resource }));
		feed.pass().await?.landed.xpect_eq(1);
		scene
			.mock
			.happen(event(|resource| MockEvent::Vanishes { resource }));
		feed.pass().await?.landed.xpect_eq(2);
		OK
	})
	.await;
}

#[beet::test(timeout_ms = 60_000)]
async fn tells_each_part_of_a_trip() {
	with_scene(&TransportNswMock::new(), VERBS, |scene| async move {
		let trips = ask(
			&scene,
			"transport_nsw/trips?from=domestic&to=pond%20street\
			 &leave=2026-12-24T17:00",
		)
		.await?;
		// 1. what the names were taken to be
		trips["from"].xpect_eq(json!("Domestic Airport Station, Mascot"));
		trips["to"].xpect_eq(json!("Pond Street, Frogmore"));
		// 2. a train, on Sydney's clocks and in real time where it is told
		let trip = &trips["trips"][0];
		trip["departs"]["planned"].xpect_eq(json!("2026-12-24T17:05:00+11:00"));
		trip["departs"]["estimated"].xpect_eq(Json::Null);
		trip["arrives"]["planned"].xpect_eq(json!("2026-12-24T17:45:00+11:00"));
		trip["arrives"]["estimated"]
			.xpect_eq(json!("2026-12-24T17:46:00+11:00"));
		trip["needs_booking"].xpect_eq(json!(false));
		trip["legs"][0]["kind"].xpect_eq(json!("walk"));
		trip["legs"][0]["wheelchair"].xpect_eq(Json::Null);
		let train = &trip["legs"][1];
		train["kind"].xpect_eq(json!("train"));
		train["line"].xpect_eq(json!("T8 Airport & South Line"));
		train["towards"].xpect_eq(json!("Frogmore"));
		train["wheelchair"].xpect_eq(json!(true));
		train["low_floor"].xpect_eq(json!(false));
		train["cars"].xpect_eq(json!({
			"count": 8, "from": 1, "to": 6, "words": "first 6",
		}));
		train["alerts"][0]["title"].xpect_eq(json!("Trackwork on the T8"));
		train["hints"].xpect_eq(json!(["Have your ticket ready"]));
		// 3. only the stops between, a stop with no way in for a wheelchair
		train["between"].as_array().unwrap().len().xpect_eq(1);
		train["between"][0]["name"].xpect_eq(json!("Lily Pad Station"));
		train["between"][0]["wheelchair"].xpect_eq(json!(false));
		// 4. a bus that wants booking, and what has no number
		trips["trips"][1]["needs_booking"].xpect_eq(json!(true));
		trips["trips"][1]["legs"][0]["kind"].xpect_eq(json!("on-demand"));
		trips["trips"][2]["legs"][0]["kind"].xpect_eq(json!("Gondola"));
		OK
	})
	.await;
}

#[beet::test(timeout_ms = 60_000)]
async fn plans_as_it_is_asked() {
	with_scene(&TransportNswMock::new(), VERBS, |scene| async move {
		// 1. arriving, by an offset of its own
		let trips = ask(
			&scene,
			"transport_nsw/trips?from=10101331&to=20000001\
			 &arrive=2026-07-24T07:00:00Z",
		)
		.await?;
		trips["trips"][0]["arrives"]["planned"]
			.xpect_eq(json!("2026-07-24T16:55:00+10:00"));
		// 2. from a position to a house, which has no id to go by, and only
		// where a wheelchair may
		let trips = ask(
			&scene,
			"transport_nsw/trips?from=-33.88,151.2\
			 &to=1%20main%20road,%20frogmore&wheelchair=true",
		)
		.await?;
		trips["trips"].as_array().unwrap().len().xpect_eq(1);
		// 3. a platform, by its station
		ask(
			&scene,
			"transport_nsw/trips?from=domestic&to=pond%20street%20platform%201",
		)
		.await?;
		// 4. riding, each way there is to
		for ride in ["easier", "moderate", "direct"] {
			let trips = ask(
				&scene,
				&format!(
					"transport_nsw/trips?from=10101331&to=20000001&bicycle={ride}"
				),
			)
			.await?;
			trips["trips"][0]["legs"][0]["kind"].xpect_eq(json!("bicycle"));
		}
		OK
	})
	.await;
}

#[beet::test(timeout_ms = 60_000)]
async fn refuses_what_it_cannot_plan() {
	with_scene(&TransportNswMock::new(), VERBS, |scene| async move {
		for (path, said) in [
			// as good for two suburbs, both of which it names
			("trips?from=1%20main%20road&to=20000001", "Lilydale"),
			("trips?from=nowhere&to=20000001", "no place is called"),
			(
				"trips?from=151.2,-33.88&to=20000001",
				"latitude comes first",
			),
			(
				"trips?from=10101331&to=20000001&leave=2026-12-24T17:00\
				 &arrive=2026-12-24T18:00",
				"`leave` or when to `arrive`",
			),
			("trips?from=10101331&to=20000001&leave=noon", "is no time"),
			(
				"trips?from=10101331&to=20000001&bicycle=fast",
				"no way to ride",
			),
			// known to nobody, which is not the same as no trips
			("trips?from=10101331&to=404", "lists nothing"),
			("departures?stop=404", "lists nothing"),
			("departures?stop=1%20main%20road,%20frogmore", "is no stop"),
			("departures", "name a `stop` or a `platform`"),
			("alerts?stop=1%20main%20road,%20frogmore", "is no stop"),
		] {
			ask(&scene, &format!("transport_nsw/{path}"))
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains(said);
		}
		OK
	})
	.await;
}

/// A time that names no zone may be ten hours out, so it is refused.
#[beet::test(timeout_ms = 60_000)]
async fn guesses_no_zone() {
	let mock = TransportNswMock::new();
	mock.state().is_zoneless = true;
	with_scene(&mock, VERBS, |scene| async move {
		for path in [
			"transport_nsw/trips?from=10101331&to=20000001",
			"transport_nsw/departures?stop=20000001",
		] {
			ask(&scene, path)
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("names no zone");
		}
		OK
	})
	.await;
}

#[beet::test(timeout_ms = 60_000)]
async fn lists_departures_by_when_they_leave() {
	with_scene(&TransportNswMock::new(), VERBS, |scene| async move {
		let ask = |path: &'static str| {
			let scene = scene.clone();
			async move { ask(&scene, path).await }
		};
		// 1. the late one after the one behind it
		let all = ask(
			"transport_nsw/departures?stop=pond%20street&from=2026-12-24T17:00",
		)
		.await?;
		all["stop"].xpect_eq(json!("Pond Street, Frogmore"));
		all["departures"][0]["line"].xpect_eq(json!("332"));
		all["departures"][0]["departs"]["estimated"].xpect_eq(Json::Null);
		all["departures"][1].xpect_eq(json!({
			"departs": {
				"planned": "2026-12-24T17:01:00+11:00",
				"estimated": "2026-12-24T17:09:00+11:00",
			},
			"kind": "bus",
			"line": "331",
			"towards": "Lilydale",
			"place": "Pond Street, Platform 1",
			"needs_booking": false,
		}));
		// 2. of one platform, by its id and by its name
		for path in [
			"transport_nsw/departures?platform=2000001",
			"transport_nsw/departures?stop=pond%20street%20platform%201",
		] {
			let platform = ask(path).await?;
			platform["departures"].as_array().unwrap().len().xpect_eq(1);
		}
		OK
	})
	.await;
}

#[beet::test(timeout_ms = 60_000)]
async fn lists_and_reads_alerts() {
	with_scene(&TransportNswMock::new(), VERBS, |scene| async move {
		// 1. all of them, the last changed first, one of which has no address
		let alerts = ask(&scene, "transport_nsw/alerts").await?;
		let alerts = alerts.as_array().unwrap();
		alerts.len().xpect_eq(2);
		alerts[0]["url"].xpect_eq(Json::Null);
		alerts[1]["lines"].xpect_eq(json!(["T8"]));
		// 2. each by its id, which stays as it is
		for alert in alerts {
			let id = alert["id"].as_str().unwrap();
			ask(&scene, &format!("transport_nsw/alert/{id}"))
				.await?
				.xpect_eq(alert.clone());
		}
		ask(&scene, "transport_nsw/alert/gone")
			.await?
			.xpect_eq(Json::Null);
		// 3. of one stop, and of one with nothing wrong
		ask(
			&scene,
			"transport_nsw/alerts?stop=pond%20street&day=2026-12-24",
		)
		.await?
		.as_array()
		.unwrap()
		.len()
		.xpect_eq(1);
		ask(&scene, "transport_nsw/alerts?stop=404")
			.await?
			.xpect_eq(json!([]));
		OK
	})
	.await;
}
