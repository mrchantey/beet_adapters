//! [`MockSteam`], a few people and the news of a game as a person's key reads
//! them, and the tests run over it.
//!
//! Written from the [reference](https://partner.steamgames.com/doc/webapi),
//! each method taking the parameters its page lists and refusing any other. The
//! answers are of its examples where it has one, and otherwise as
//! [`types`](crate::types) says.
use crate::client::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

const KEY: &str = "EXAMPLEKEYOFAPERSON";
/// The account's own, whose number is below any Steam gives out.
const OWN: &str = "76561190000000001";
/// The name in the address of [`OWN`]'s profile.
const OWN_NAME: &str = "example_player";
/// One who hides everything there is to hide.
const HIDDEN: &str = "76561190000000002";
/// One with a visible library of no games.
const NEW: &str = "76561190000000003";
/// A friend of [`OWN`] of whom nothing is told.
const GONE: &str = "76561190000000004";
/// Friends of [`OWN`], more than one request may ask of.
const FRIENDS: u64 = 120;
const GAME: u32 = 440;
/// One with no achievements.
const PLAIN: u32 = 570;
/// How many posts [`GAME`] has, which make three pages of twenty.
const POSTS: i64 = 45;
/// Those of one second, over the end of the first page, the next being of the
/// second after.
const TOGETHER: core::ops::Range<i64> = 23..28;

fn friend(index: u64) -> String { format!("765611900000{index:05}") }

/// A clone is the same Steam.
#[derive(Clone, Default)]
struct MockSteam(Arc<Mutex<MockPlace>>);

struct MockPlace {
	/// The news of [`GAME`], in no order.
	news: Vec<Json>,
	/// Every query asked, by its method.
	asked: Vec<(SmolStr, MockParams)>,
	/// Whether `enddate` holds its own second, which no page says.
	holds_enddate: bool,
	/// Whether a hidden list of friends is an answer of nothing, as published
	/// clients have it, rather than the reference's 401.
	hides_as_nothing: bool,
	made: i64,
}

type MockParams = HashMap<SmolStr, SmolStr>;
/// An answer, or the status of a refusal.
type MockAnswer = Result<Json, u16>;

/// By the example of
/// [response formats](https://partner.steamgames.com/doc/webapi_overview/responses).
fn post(id: i64, date: i64) -> Json {
	json!({
		"gid": format!("19043063760925{id:05}"),
		"title": format!("Example Event {id} "),
		"url": format!("https://example.com/news/{id}"),
		"is_external_url": true,
		"author": "",
		"contents": "<p><b>This Sunday</b> there is an event.</p><br>",
		"feedlabel": "Example Blog",
		"date": date,
		"feedname": "example_blog",
		"feed_type": 0,
		"appid": GAME,
	})
}

impl Default for MockPlace {
	fn default() -> Self {
		let mut news = (0..POSTS)
			.map(|id| {
				let hour = |hour: i64| 1_495_000_000 + hour * 3600;
				post(id, match id {
					id if TOGETHER.contains(&id) => hour(TOGETHER.start),
					id if id == TOGETHER.end => hour(TOGETHER.start) + 1,
					id => hour(id),
				})
			})
			.collect::<Vec<_>>();
		// "each method may return results in an arbitrary order"
		news.rotate_left(7);
		Self {
			news,
			asked: default(),
			holds_enddate: false,
			hides_as_nothing: false,
			made: 1000,
		}
	}
}

/// By the example of
/// [`GetPlayerSummaries`](https://partner.steamgames.com/doc/webapi/ISteamUser#GetPlayerSummaries).
fn player(id: &str) -> Json {
	let mut player = json!({
		"steamid": id,
		"communityvisibilitystate": 3,
		"profilestate": 1,
		"personaname": format!("Player {}", &id[12..]),
		"lastlogoff": 1_495_000_000,
		"commentpermission": 1,
		"profileurl": format!("https://steamcommunity.com/profiles/{id}/"),
		"avatar": "https://example.com/small.jpg",
		"avatarmedium": "https://example.com/medium.jpg",
		"avatarfull": "https://example.com/full.jpg",
		"personastate": 0,
	});
	match id {
		OWN => {
			player["personastate"] = json!(1);
			player["realname"] = json!("Example Person");
			player["timecreated"] = json!(1_063_407_589);
			player["loccountrycode"] = json!("AU");
			player["gameid"] = json!("440");
			player["gameextrainfo"] = json!("Example Fortress");
		}
		HIDDEN => player["communityvisibilitystate"] = json!(1),
		_ => {}
	}
	player
}

fn game(id: u32, name: &str, minutes: u64) -> Json {
	json!({
		"appid": id,
		"name": name,
		"playtime_forever": minutes,
		"img_icon_url": "e3f595a92552da3d664ad00277fad2107345f743",
		"has_community_visible_stats": true,
		"rtime_last_played": if minutes == 0 { 0 } else { 1_495_000_000 },
	})
}

impl MockPlace {
	/// Answer `method`, which takes `params` and none but those named here.
	fn answer(&mut self, method: &str, params: &MockParams) -> MockAnswer {
		let takes = |names: &[&str]| {
			let unknown =
				params.keys().find(|name| !names.contains(&name.as_str()));
			assert!(unknown.is_none(), "{method} takes no {unknown:?}");
		};
		let need = |name: &str| params.get(name).cloned().ok_or(400_u16);
		let person = |name: &str| -> Result<SmolStr, u16> {
			let id = need(name)?;
			id.parse::<u64>().map_err(|_| 400_u16)?;
			Ok(id)
		};
		match method {
			"IPlayerService/GetOwnedGames/v1"
			| "IPlayerService/GetRecentlyPlayedGames/v1" => {
				takes(&["input_json"]);
				let input = need("input_json")?;
				let input = serde_json::from_str::<Json>(&input).unwrap();
				let is_owned = method.contains("Owned");
				let listed: &[&str] = match is_owned {
					true => &[
						"steamid",
						"include_appinfo",
						"include_played_free_games",
						"appids_filter",
					],
					false => &["steamid", "count"],
				};
				let unknown = input
					.as_object()
					.unwrap()
					.keys()
					.find(|name| !listed.contains(&name.as_str()));
				assert!(unknown.is_none(), "{method} takes no {unknown:?}");
				// a number, as in the example of "Service Interfaces"
				let id = input["steamid"].as_u64().ok_or(400_u16)?;
				Ok(json!({
					"response": Self::games(is_owned, &id.to_string(), &input)
				}))
			}
			"ISteamUserStats/GetPlayerAchievements/v1" => {
				takes(&["steamid", "appid", "l"]);
				Self::achievements(
					&person("steamid")?,
					need("appid")?.parse().unwrap(),
					params.get("l"),
				)
			}
			"ISteamUser/GetFriendList/v1" => {
				takes(&["steamid", "relationship"]);
				match person("steamid")?.as_str() {
					// "marked as private, then GetFriendList will return an
					// HTTP 401 Unauthorized"
					HIDDEN if !self.hides_as_nothing => Err(401),
					// nothing, of a list with none or one hidden
					HIDDEN => Ok(json!({})),
					NEW => Ok(json!({})),
					_ => {
						let friends = (0..FRIENDS)
							.map(|index| friend(1000 + index))
							.chain([GONE.to_string()])
							.map(|id| {
								json!({
									"steamid": id,
									"relationship": "friend",
									"friend_since": 1_495_000_000,
								})
							})
							.collect::<Vec<_>>();
						Ok(json!({ "friendslist": { "friends": friends } }))
					}
				}
			}
			"ISteamUser/GetPlayerSummaries/v2" => {
				takes(&["steamids"]);
				let ids = need("steamids")?;
				let ids = ids.split(',').collect::<Vec<_>>();
				if ids.len() > 100 {
					return Err(400);
				}
				let mut players = ids
					.into_iter()
					.filter(|id| *id != GONE)
					.map(player)
					.collect::<Vec<_>>();
				players.reverse();
				Ok(json!({ "response": { "players": players } }))
			}
			"ISteamUser/ResolveVanityURL/v1" => {
				takes(&["vanityurl", "url_type"]);
				Ok(match need("vanityurl")?.as_str() {
					OWN_NAME => {
						json!({ "response": { "steamid": OWN, "success": 1 } })
					}
					_ => json!({
						"response": { "success": 42, "message": "No match" }
					}),
				})
			}
			"ISteamNews/GetNewsForApp/v2" => {
				takes(&["appid", "maxlength", "enddate", "count", "feeds"]);
				self.news(need("appid")?.parse().unwrap(), params)
			}
			other => panic!("the reference has no `{other}`"),
		}
	}

	fn games(is_owned: bool, id: &str, input: &Json) -> Json {
		let has = |name: &str| input[name].as_bool().unwrap_or(false);
		let count = match is_owned {
			true => "game_count",
			false => "total_count",
		};
		if id == HIDDEN {
			return json!({});
		}
		if id == NEW {
			return json!({ (count): 0 });
		}
		let mut played = game(GAME, "Example Fortress", 6000);
		played["playtime_2weeks"] = json!(90);
		let mut other = game(620, "Example Portal", 9000);
		other["playtime_2weeks"] = json!(30);
		let games = match is_owned {
			false => vec![other, played],
			true => {
				let mut games =
					vec![game(PLAIN, "Example Defense", 0), played, other];
				if !has("include_played_free_games") {
					games.retain(|game| game["appid"] != json!(GAME));
				}
				if !has("include_appinfo") {
					for game in &mut games {
						let game = game.as_object_mut().unwrap();
						game.remove("name");
						game.remove("img_icon_url");
					}
				}
				games
			}
		};
		json!({ (count): games.len(), "games": games })
	}

	fn achievements(
		id: &str,
		game: u32,
		language: Option<&SmolStr>,
	) -> MockAnswer {
		let refused = |name: &str, reason: &str| {
			Ok(json!({ "playerstats": { (name): reason, "success": false } }))
		};
		if id == HIDDEN {
			return refused("error", "The profile is hidden");
		}
		if game != GAME {
			return refused("message", "The game has no stats");
		}
		let row = |name: &str, unlocked: Option<i64>| {
			let mut row = json!({
				"apiname": name,
				"achieved": u8::from(unlocked.is_some()),
				"unlocktime": unlocked.unwrap_or(0),
			});
			if let Some(language) = language {
				row["name"] = json!(format!("{name} in {language}"));
				row["description"] = json!("");
			}
			row
		};
		Ok(json!({
			"playerstats": {
				"steamID": id,
				"gameName": "Example Fortress",
				"achievements": [
					row("LOCKED", None),
					row("EARLY", Some(1_400_000_000)),
					row("LATE", Some(1_495_000_000)),
					row("UNDATED", Some(0)),
				],
				"success": true,
			}
		}))
	}

	fn news(&self, game: u32, params: &MockParams) -> MockAnswer {
		let number =
			|name: &str| params.get(name).map(|it| it.parse::<i64>().unwrap());
		let mut news = match game {
			GAME => self.news.clone(),
			_ => default(),
		};
		let all = news.len();
		if let Some(end) = number("enddate") {
			let end = end + i64::from(self.holds_enddate);
			news.retain(|post| post["date"].as_i64().unwrap() < end);
		}
		// the latest, answered in the order they are held
		let mut dates = news
			.iter()
			.map(|post| post["date"].as_i64())
			.collect::<Vec<_>>();
		dates.sort();
		let count = number("count").unwrap_or(20) as usize;
		let mut latest = news.clone();
		latest.sort_by_key(|post| core::cmp::Reverse(post["date"].as_i64()));
		latest.truncate(count);
		news.retain(|post| latest.contains(post));
		if let Some(length) = number("maxlength").filter(|length| *length > 0) {
			// "if it's less then a blurb is generated to fit", of a form that
			// no page shows
			for post in &mut news {
				let text = post["contents"].as_str().unwrap();
				if text.chars().count() > length as usize {
					let blurb = "This Sunday there is an event.".chars();
					let blurb = blurb.take(length as usize);
					post["contents"] = json!(blurb.collect::<String>());
				}
			}
		}
		Ok(json!({
			"appnews": { "appid": game, "newsitems": news, "count": all }
		}))
	}
}

impl MockSteam {
	fn place(&self) -> MutexGuard<'_, MockPlace> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	fn response(answer: MockAnswer) -> Response {
		match answer {
			Ok(body) => Response::ok_body(body.to_string(), MediaType::Json),
			// what a refusal says is told nowhere
			Err(status) => Response::from_status(StatusCode::new(status)),
		}
	}
}

impl VendorMock for MockSteam {
	fn install(&self, app: &mut App) { app.add_plugins(SteamPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let parts = request.request_parts();
			let url = parts.url();
			assert_eq!(*parts.method(), HttpMethod::Get);
			// the host a person's key is good for, the key in no address
			let address = url.to_string();
			assert!(address.starts_with("https://api.steampowered.com/"));
			assert!(!address.contains(KEY));
			if parts.headers.first_raw("x-webapi-key") != Some(KEY) {
				return Self::response(Err(401)).xok();
			}
			let params = url
				.params()
				.iter()
				.map(|entry| {
					let value = url.params().last(&entry.key).unwrap();
					let ParamInput::Text(value) = value else {
						panic!("a parameter is a text");
					};
					(entry.key.clone(), value.clone())
				})
				.collect::<MockParams>();
			let method = parts
				.path()
				.iter()
				.map(SmolStr::as_str)
				.filter(|segment| !segment.is_empty())
				.collect::<Vec<_>>()
				.join("/");
			let mut place = this.place();
			place.asked.push((method.as_str().into(), params.clone()));
			Self::response(place.answer(&method, &params)).xok()
		})
	}

	/// By their [status codes](https://partner.steamgames.com/doc/webapi_overview/responses).
	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		let status = match refusal {
			MockRefusal::LapsedToken => 403,
			// with no word of how long
			MockRefusal::Throttled { .. } => 429,
			MockRefusal::Unavailable => 503,
			// a key has no scopes, 404 is of a method and never a person, and
			// neither a day's quota nor a cursor is told of
			MockRefusal::RefusedScope
			| MockRefusal::Forbidden
			| MockRefusal::NotFound
			| MockRefusal::QuotaSpent
			| MockRefusal::CursorExpired => return None,
		};
		Self::response(Err(status)).xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut place = self.place();
		if let MockEvent::Arrives { .. } = event {
			place.made += 1;
			let made = place.made;
			place.news.push(post(made, Timestamp::now().secs()));
		}
	}
}

mod test {
	use super::*;

	async fn run<Fut>(
		mock: &MockSteam,
		product: &str,
		test: impl 'static + FnOnce(MockScene) -> Fut,
	) -> Result
	where
		Fut: 'static + Future<Output = Result>,
	{
		let scene = format!(
			r#"<SteamAccount bx:ref="steam" name="player" person="{OWN_NAME}" secret="steam"/>
			<Steam account=$entity:steam {product}/>"#
		);
		MockTransport::new(mock.clone())
			.with_secret("steam", KEY)
			.run(&scene, test)
			.await
	}

	const VERBS: &str = r#"verbs=["steam"]"#;

	fn failure(err: &BevyError) -> ApiFailure {
		err.downcast_ref::<ApiError>().unwrap().failure.clone()
	}

	/// Every read meets a refused key, a throttle, an outage and an answer that
	/// will not read as each is. A list of friends asks twice of a refused key,
	/// so [`tells_a_hidden_list_from_a_refused_key`] is its own.
	#[beet::test(timeout_ms = 60_000)]
	async fn reads() {
		run(&default(), VERBS, async move |scene| {
			let client = scene.own::<SteamClient>().await?;
			let checks = ContractChecks::new(&scene.mock);
			macro_rules! check {
				($what:literal, |$client:ident| $ask:expr) => {
					checks
						.read($what, || {
							let $client = client.clone();
							Box::pin(async move { $ask.await })
						})
						.await?;
				};
			}
			check!("games", |client| client.games(Some(OWN)));
			check!("recent", |client| client.recent(Some(OWN)));
			check!("profile", |client| client.profile(Some(OWN)));
			check!("news", |client| client.news(GAME, None, None));
			check!("achievements", |client| client.achievements(
				GAME,
				Some(OWN),
				"english"
			));
			OK
		})
		.await
		.unwrap();
	}

	/// The free games and the names are asked for, the most played comes first,
	/// and the account's own name is looked up once.
	#[beet::test(timeout_ms = 60_000)]
	async fn lists_games() {
		let mock = MockSteam::default();
		let steam = mock.clone();
		run(&mock, VERBS, async move |scene| {
			let client = scene.own::<SteamClient>().await?;
			let library = client.games(None).await?;
			library.total.xpect_eq(3);
			library
				.games
				.iter()
				.map(|game| (game.id, game.minutes, game.recent_minutes))
				.collect::<Vec<_>>()
				.xpect_eq(vec![(620, 9000, 30), (GAME, 6000, 90), (PLAIN, 0, 0)]);
			library.games[1].name.as_deref().xpect_eq(Some("Example Fortress"));
			library.games[1].icon.as_ref().unwrap().to_string().xpect_eq(
				"https://media.steampowered.com/steamcommunity/public/images/apps/440/e3f595a92552da3d664ad00277fad2107345f743.jpg",
			);
			library.games[1]
				.last_played
				.xpect_eq(Some(Timestamp::from_secs(1_495_000_000)));
			// never played, which is no day of 1970
			library.games[2].last_played.xpect_none();
			let found = library.clone().find(Some("PORTAL"), None);
			(found.total, found.games.len(), found.games[0].id)
				.xpect_eq((3, 1, 620));
			library.find(None, Some(2)).games.len().xpect_eq(2);
			let recent = client.recent(None).await?;
			recent
				.games
				.iter()
				.map(|game| game.id)
				.collect::<Vec<_>>()
				.xpect_eq(vec![GAME, 620]);
			steam
				.place()
				.asked
				.iter()
				.filter(|(method, _)| method.contains("ResolveVanityURL"))
				.count()
				.xpect_eq(1);
			OK
		})
		.await
		.unwrap();
	}

	/// The account is the person of its tag, whom its key was tried on.
	#[beet::test(timeout_ms = 60_000)]
	async fn says_whose_it_is() {
		run(&default(), VERBS, async move |scene| {
			let account = scene
				.world()
				.with_state::<Query<&VendorAccount>, _>(|query| {
					query.iter().next().cloned()
				})
				.await
				.unwrap();
			account.check().await?.xpect_eq(VendorAccountIdentity {
				id: Some(OWN.into()),
				name: Some("Player 00001".into()),
			});
			scene
				.mock
				.fail_next(MockFault::Refuse(MockRefusal::LapsedToken));
			failure(&account.check().await.unwrap_err())
				.kind
				.xpect_eq(ApiFailureKind::Unauthorized);
			OK
		})
		.await
		.unwrap();
	}

	/// Games that are hidden are an error, and no games are none.
	#[beet::test(timeout_ms = 60_000)]
	async fn tells_hidden_from_none() {
		run(&default(), VERBS, async move |scene| {
			let client = scene.own::<SteamClient>().await?;
			for library in [
				client.games(Some(NEW)).await?,
				client.recent(Some(NEW)).await?,
			] {
				library.xpect_eq(SteamLibrary {
					total: 0,
					games: vec![],
				});
			}
			for err in [
				client.games(Some(HIDDEN)).await.unwrap_err(),
				client.recent(Some(HIDDEN)).await.unwrap_err(),
			] {
				failure(&err).kind.xpect_eq(ApiFailureKind::Forbidden);
				err.to_string().xpect_contains("are hidden");
			}
			// a hidden profile is not said to be offline
			let hidden = client.profile(Some(HIDDEN)).await?;
			hidden.is_visible.xpect_false();
			hidden.state.xpect_none();
			client
				.profile(Some(NEW))
				.await?
				.state
				.as_deref()
				.xpect_eq(Some("offline"));
			OK
		})
		.await
		.unwrap();
	}

	/// A hidden list of friends is answered as a refused key is, and is told
	/// from one. An answer of nothing is a hidden list only of a hidden
	/// profile, and otherwise a list of none.
	#[beet::test(timeout_ms = 60_000)]
	async fn tells_a_hidden_list_from_a_refused_key() {
		let mock = MockSteam::default();
		let steam = mock.clone();
		run(&mock, VERBS, async move |scene| {
			let client = scene.own::<SteamClient>().await?;
			for hides_as_nothing in [false, true] {
				steam.place().hides_as_nothing = hides_as_nothing;
				let err = client.friends(Some(HIDDEN)).await.unwrap_err();
				failure(&err).kind.xpect_eq(ApiFailureKind::Forbidden);
				err.to_string().xpect_contains("friends");
			}
			client.friends(Some(NEW)).await?.len().xpect_eq(0);
			// the list, and then the profile that proves the key
			for _ in 0..2 {
				scene
					.mock
					.fail_next(MockFault::Refuse(MockRefusal::LapsedToken));
			}
			let err = client.friends(Some(OWN)).await.unwrap_err();
			failure(&err).kind.xpect_eq(ApiFailureKind::Unauthorized);
			OK
		})
		.await
		.unwrap();
	}

	/// Friends come with who they are, however many there are and whatever order
	/// Steam has them in.
	#[beet::test(timeout_ms = 60_000)]
	async fn lists_friends() {
		run(&default(), VERBS, async move |scene| {
			let client = scene.own::<SteamClient>().await?;
			let friends = client.friends(None).await?;
			friends.len().xpect_eq(FRIENDS as usize + 1);
			for (index, friend_of) in
				friends.iter().take(FRIENDS as usize).enumerate()
			{
				let id = friend(1000 + index as u64);
				friend_of.id.as_str().xpect_eq(id.as_str());
				friend_of
					.profile
					.as_ref()
					.unwrap()
					.name
					.xpect_eq(format!("Player {}", &id[12..]));
			}
			let gone = friends.last().unwrap();
			gone.id.as_str().xpect_eq(GONE);
			gone.profile.xpect_none();
			gone.since
				.xpect_eq(Some(Timestamp::from_secs(1_495_000_000)));
			OK
		})
		.await
		.unwrap();
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn reads_a_profile() {
		run(&default(), VERBS, async move |scene| {
			let client = scene.own::<SteamClient>().await?;
			let profile = client.profile(None).await?;
			profile.id.as_str().xpect_eq(OWN);
			profile.state.as_deref().xpect_eq(Some("online"));
			profile.playing.xpect_eq(Some(SteamPlaying {
				id: "440".into(),
				name: Some("Example Fortress".into()),
			}));
			profile.country.as_deref().xpect_eq(Some("AU"));
			for nobody in ["nobody_at_all", GONE] {
				let err = client.profile(Some(nobody)).await.unwrap_err();
				failure(&err).kind.xpect_eq(ApiFailureKind::NotFound);
				err.to_string().xpect_contains(nobody);
			}
			OK
		})
		.await
		.unwrap();
	}

	/// The last unlocked comes first, one with no time is unlocked all the same,
	/// and what Steam says of a refusal is said.
	#[beet::test(timeout_ms = 60_000)]
	async fn reads_achievements() {
		run(&default(), VERBS, async move |scene| {
			let client = scene.own::<SteamClient>().await?;
			let read = client.achievements(GAME, None, "german").await?;
			(read.unlocked, read.total).xpect_eq((3, 4));
			read.achievements
				.iter()
				.map(|row| {
					(row.id.as_str(), row.is_unlocked, row.unlocked.is_some())
				})
				.collect::<Vec<_>>()
				.xpect_eq(vec![
					("LATE", true, true),
					("EARLY", true, true),
					("UNDATED", true, false),
					("LOCKED", false, false),
				]);
			read.achievements[0]
				.name
				.as_deref()
				.xpect_eq(Some("LATE in german"));
			read.achievements[0].description.xpect_none();
			for (game, person, said) in [
				(GAME, HIDDEN, "The profile is hidden"),
				(PLAIN, OWN, "The game has no stats"),
			] {
				client
					.achievements(game, Some(person), "english")
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains(said);
			}
			OK
		})
		.await
		.unwrap();
	}

	/// Every post comes once, over pages that end among several of one second,
	/// whether or not `enddate` holds its own.
	#[beet::test(timeout_ms = 60_000)]
	async fn pages_the_news() {
		for holds_enddate in [false, true] {
			let mock = MockSteam::default();
			mock.place().holds_enddate = holds_enddate;
			run(&mock, VERBS, async move |scene| {
				let client = scene.own::<SteamClient>().await?;
				let posts = ContractChecks::new(&scene.mock)
					.pages("news", |page| {
						let client = client.clone();
						Box::pin(async move {
							client.news(GAME, None, page.as_ref()).await
						})
					})
					.await?;
				posts.len().xpect_eq(POSTS as usize);
				posts
					.is_sorted_by_key(|post| core::cmp::Reverse(post.posted))
					.xpect_true();
				posts
					.iter()
					.map(|post| post.id.clone())
					.collect::<HashSet<_>>()
					.len()
					.xpect_eq(POSTS as usize);
				posts[0].text.as_str().xpect_contains("an event.</p>");
				// what is asked for is sent, and what comes is passed on
				client.news(GAME, Some(11), None).await?.items[0]
					.text
					.as_str()
					.xpect_eq("This Sunday");
				client.news(PLAIN, None, None).await?.next.xpect_none();
				OK
			})
			.await
			.unwrap();
		}
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn feeds_the_news() {
		run(
			&default(),
			r#"games=[440] watch=["news"]"#,
			async move |scene| {
				let feed = scene.feed("news").await?;
				ChangeChecks::new(&scene.mock).feed(&feed).await
			},
		)
		.await
		.unwrap();
	}
}
