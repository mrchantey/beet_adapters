//! [`SpotifyMock`], Spotify as its documentation has it, and the suites run
//! over it.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;

/// One user's player, library and playlists in memory, by the OpenAPI document
/// of the [reference](https://developer.spotify.com/personal/documentation/web-api/reference).
///
/// What the reference leaves unsaid is assumed as follows: a history is told
/// the last heard first and its next page is linked by `before`, a player's
/// request naming a device that is not the user's is a `404` as one with no
/// [active device](https://developer.spotify.com/personal/documentation/web-api/tutorials/control-playback)
/// is, one of a playlist that is not theirs to change a `403`, removing takes
/// an item from every place it is in and removing what a playlist does not hold
/// is a `400`, saving what is saved and removing what is not are successes, and
/// an episode's address answers `404` for a chapter. The link to a playlist's next
/// page leaves `additional_types` out, no page saying it is kept.
#[derive(Clone)]
struct SpotifyMock(Arc<Mutex<SpotifyState>>);

struct SpotifyState {
	playlists: Vec<StoredPlaylist>,
	/// The uris saved and followed, each with when.
	saved: Vec<(String, Timestamp)>,
	/// The tracks heard, the first heard first.
	heard: Vec<(Timestamp, String)>,
	player: Option<StoredPlayer>,
	queue: Vec<String>,
	/// What each device was asked to skip, by its id.
	skipped: Vec<(String, &'static str)>,
	/// Whether the app's [allowlist](https://developer.spotify.com/personal/documentation/web-api/concepts/user-management)
	/// leaves the user out.
	is_unlisted: bool,
}

#[derive(Clone)]
struct StoredPlayer {
	device: String,
	item: Option<String>,
	context: Option<String>,
	is_playing: bool,
	progress: u64,
	volume: u64,
	is_shuffled: bool,
	repeat: String,
}

#[derive(Clone)]
struct StoredPlaylist {
	id: String,
	name: String,
	description: String,
	is_public: bool,
	is_collaborative: bool,
	/// `spotify` for one of Spotify's own.
	owner: String,
	/// The uri of each, `None` for one no longer to be had.
	items: Vec<Option<String>>,
	version: u64,
}

/// A refusal by its status and message, as
/// [API calls](https://developer.spotify.com/personal/documentation/web-api/concepts/api-calls)
/// has them.
#[derive(Debug, Clone, Copy)]
struct SpotifyRefusal(u16, &'static str);

impl SpotifyRefusal {
	const INVALID: Self = Self(400, "invalid id");
	const FORBIDDEN: Self = Self(403, "Forbidden");
	const NOT_FOUND: Self = Self(404, "Resource not found");

	fn respond(&self) -> Response {
		let Self(status, message) = self;
		Response::with_json(
			&json!({"error": {"status": status, "message": message}}),
		)
		.unwrap()
		.with_status(StatusCode::new(*status))
	}
}

/// What a request comes to: a status, and a body where there is one.
type Answered = Result<(u16, Option<Json>), SpotifyRefusal>;

impl SpotifyMock {
	const USER: &'static str = "ann";
	/// Items on a page, however many more are asked for.
	const PAGE: usize = 3;
	const MIX: &'static str = "spotify:playlist:mix1";
	/// One of Spotify's own.
	const HITS: &'static str = "spotify:playlist:hits1";
	const LOCAL: &'static str = "spotify:local:Ann:Songs:One:120";

	fn new() -> Self {
		let track = |index: usize| Some(format!("spotify:track:track{index}"));
		let playlist = |id: &str, owner: &str, items| StoredPlaylist {
			id: id.into(),
			name: format!("The {id}"),
			description: String::new(),
			is_public: false,
			is_collaborative: false,
			owner: owner.into(),
			items,
			version: 1,
		};
		let time = |index: i64| Timestamp::from_secs(1_790_000_000 + index);
		Self(Arc::new(Mutex::new(SpotifyState {
			playlists: vec![
				playlist("mix1", Self::USER, vec![
					track(0),
					track(1),
					Some("spotify:episode:episode1".into()),
					// a whole page of what is no longer to be had
					None,
					None,
					None,
					track(2),
					Some(Self::LOCAL.into()),
					Some("spotify:episode:episode1".into()),
				]),
				playlist("hits1", "spotify", vec![track(5)]),
				playlist("empty1", "wren", vec![]),
				playlist("road1", Self::USER, vec![track(3)]),
			],
			saved: (0..7)
				.map(|index| format!("spotify:track:track{index}"))
				.chain(
					["album:album1", "artist:artist1", "audiobook:book1"]
						.map(|uri| format!("spotify:{uri}")),
				)
				.enumerate()
				.map(|(index, uri)| (uri, time(index as i64)))
				.collect(),
			heard: (0..7)
				.map(|index| {
					let uri = format!("spotify:track:track{index}");
					(time(index as i64 * 200), uri)
				})
				.collect(),
			player: Some(StoredPlayer {
				device: "device1".into(),
				item: track(0),
				context: Some(Self::MIX.into()),
				is_playing: true,
				progress: 1_500,
				volume: 40,
				is_shuffled: false,
				repeat: "off".into(),
			}),
			queue: vec!["spotify:track:track1".into()],
			skipped: default(),
			is_unlisted: false,
		})))
	}

	fn state(&self) -> std::sync::MutexGuard<'_, SpotifyState> {
		self.0.lock().unwrap()
	}

	/// What there is in the catalog by that uri, whose tracks, episodes and
	/// chapters are numbered.
	fn thing(uri: &str) -> Option<Json> {
		let mut parts = uri.split(':').skip(1);
		let (kind, id) = (parts.next()?, parts.next()?);
		if uri == Self::LOCAL {
			return json!({
				"type": "track", "uri": uri, "name": "One", "id": null,
				"href": null, "is_local": true, "duration_ms": 120_000,
				"external_urls": {}, "album": {
					"type": "album", "name": "Songs", "id": null, "uri": null,
					"images": [], "release_date": null,
				},
				"artists": [
					{"type": "artist", "name": "Ann", "id": null, "uri": null},
				],
			})
			.xsome();
		}
		let number = |word: &str| id.strip_prefix(word)?.parse::<u32>().ok();
		let artists = json!([Self::named("artist", "artist1", "Robin Reed")]);
		let more = match kind {
			"track" => {
				number("track")?;
				let mut album = Self::named("album", "album1", "The Pond");
				album["artists"] = artists.clone();
				json!({
					"artists": artists, "duration_ms": 200_000, "album": album,
					"explicit": false, "is_local": false,
				})
			}
			"album" if id == "album1" => json!({
				"artists": artists, "release_date": "2019-05",
				"release_date_precision": "month", "total_tracks": 5,
				"album_type": "album", "tracks": {"items": []},
			}),
			"artist" if id == "artist1" => json!({"images": []}),
			"show" if id == "show1" => {
				json!({"publisher": "Wren Radio", "total_episodes": 5})
			}
			"episode" => {
				number("episode")?;
				let show = Self::named("show", "show1", "Out of doors");
				json!({
					"show": show, "duration_ms": 1_800_000,
					"release_date": "2026-11-30",
					"release_date_precision": "day", "is_playable": true,
				})
			}
			"audiobook" if id == "book1" => json!({
				"authors": [{"name": "Kit Moss"}], "publisher": "Moss House",
				"total_chapters": 5,
			}),
			"chapter" => {
				number("chapter")?;
				json!({"duration_ms": 600_000, "is_playable": true})
			}
			// a kind no page documents yet
			"hologram" => json!({}),
			_ => return None,
		};
		let mut thing = Self::named(kind, id, &format!("The {id}"));
		// the reference's chapter is named by an episode's uri
		if kind == "chapter" {
			thing["uri"] = format!("spotify:episode:{id}").into();
		}
		for (field, value) in more.as_object().unwrap() {
			thing[field] = value.clone();
		}
		thing.xsome()
	}

	fn named(kind: &str, id: &str, name: &str) -> Json {
		json!({
			"type": kind, "id": id, "uri": format!("spotify:{kind}:{id}"),
			"name": name, "href": format!("{}{kind}s/{id}", SpotifyAccount::BASE),
			"external_urls": {
				"spotify": format!("https://open.spotify.com/{kind}/{id}"),
			},
		})
	}

	/// Five of a kind.
	fn five(kind: &str) -> Vec<Json> {
		(0..5)
			.map(|index| {
				Self::thing(&format!("spotify:{kind}:{kind}{index}")).unwrap()
			})
			.collect()
	}

	fn reply(&self, parts: &RequestParts, body: &str) -> Answered {
		let mut state = self.state();
		let state = &mut *state;
		let path = parts
			.url()
			.path()
			.iter()
			.map(SmolStr::as_str)
			.collect::<Vec<_>>();
		let ["v1", path @ ..] = path.as_slice() else {
			return Err(SpotifyRefusal::NOT_FOUND);
		};
		let json = || {
			serde_json::from_str::<Json>(body)
				.ok()
				.filter(Json::is_object)
				.ok_or(SpotifyRefusal::INVALID)
		};
		let read = |json: Json| Ok((200, Some(json)));
		let method = *parts.method();
		match (method, path) {
			(HttpMethod::Get, ["me"]) => read(json!({
				"type": "user", "id": Self::USER, "display_name": "Ann Finch",
				"account_id": "aB3dE5fG7h",
			})),
			(HttpMethod::Get, ["search"]) => Self::search(parts).and_then(read),
			(_, ["me", "library", ..]) => state.library(parts, path),
			(_, ["me", "player", path @ ..]) => state.player(parts, path, body),
			(HttpMethod::Get, ["me", "following"]) => {
				if parts.get_param("type") != Some("artist") {
					return Err(SpotifyRefusal::INVALID);
				}
				let artists = state.saved_of("artist", false);
				let mut page = Self::page(parts, artists, 50)?;
				// a cursor's page says nothing of an offset
				page.as_object_mut().unwrap().remove("offset");
				read(json!({"artists": page}))
			}
			(HttpMethod::Get, ["me", "audiobooks"]) => {
				let books = state.saved_of("audiobook", false);
				Self::page(parts, books, 50).and_then(read)
			}
			(
				HttpMethod::Get,
				["me", kind @ ("tracks" | "albums" | "shows" | "episodes")],
			) => {
				let saved = state.saved_of(kind.trim_end_matches('s'), true);
				Self::page(parts, saved, 50).and_then(read)
			}
			(HttpMethod::Get, ["me", "top", kind @ ("tracks" | "artists")]) => {
				let spans = ["short_term", "medium_term", "long_term"];
				let span = parts.get_param("time_range");
				if !span.is_none_or(|span| spans.contains(&span)) {
					return Err(SpotifyRefusal::INVALID);
				}
				let top = match *kind {
					"tracks" => Self::five("track"),
					_ => vec![Self::thing("spotify:artist:artist1").unwrap()],
				};
				Self::page(parts, top, 50).and_then(read)
			}
			(HttpMethod::Get, ["me", "playlists"]) => {
				let playlists = state
					.playlists
					.iter()
					.map(StoredPlaylist::json)
					.collect::<Vec<_>>();
				Self::page(parts, playlists, 50).and_then(read)
			}
			(HttpMethod::Post, ["me", "playlists"]) => {
				state.create(&json()?).map(|made| (201, Some(made)))
			}
			(_, ["playlists", id, path @ ..]) => {
				let playlist = state
					.playlists
					.iter_mut()
					.find(|playlist| playlist.id == *id)
					.ok_or(SpotifyRefusal::NOT_FOUND)?;
				let is_own = playlist.owner == Self::USER;
				match (method, path) {
					(HttpMethod::Get, []) => read(playlist.json()),
					(HttpMethod::Get, ["items"]) => {
						playlist.list(parts).and_then(read)
					}
					// only the owner renames, and whoever may open a
					// collaborative one changes what is in it
					(_, []) if !is_own => Err(SpotifyRefusal::FORBIDDEN),
					(_, ["items"]) if !is_own && !playlist.is_collaborative => {
						Err(SpotifyRefusal::FORBIDDEN)
					}
					(HttpMethod::Put, []) => {
						playlist.update(&json()?).map(|()| (200, None))
					}
					(HttpMethod::Post, ["items"]) => playlist
						.add(&json()?)
						.map(|snapshot| (201, Some(snapshot))),
					(HttpMethod::Put, ["items"]) => {
						playlist.reorder(&json()?).and_then(read)
					}
					(HttpMethod::Delete, ["items"]) => {
						playlist.remove(&json()?).and_then(read)
					}
					_ => Err(SpotifyRefusal::NOT_FOUND),
				}
			}
			(HttpMethod::Get, [kinds, id]) => {
				let kind = kinds.trim_end_matches('s');
				Self::thing(&format!("spotify:{kind}:{id}"))
					.ok_or(SpotifyRefusal::NOT_FOUND)
					.and_then(read)
			}
			(HttpMethod::Get, [kinds, id, part]) => {
				let kind = kinds.trim_end_matches('s');
				if Self::thing(&format!("spotify:{kind}:{id}")).is_none() {
					return Err(SpotifyRefusal::NOT_FOUND);
				}
				let (items, most) = match (kind, *part) {
					("album", "tracks") => (Self::five("track"), 50),
					("show", "episodes") => (Self::five("episode"), 50),
					("audiobook", "chapters") => (Self::five("chapter"), 50),
					("artist", "albums") => {
						(vec![Self::thing("spotify:album:album1").unwrap()], 10)
					}
					_ => return Err(SpotifyRefusal::NOT_FOUND),
				};
				Self::page(parts, items, most).and_then(read)
			}
			_ => Err(SpotifyRefusal::NOT_FOUND),
		}
	}

	/// One page for each kind asked for, ten items at the most.
	fn search(parts: &RequestParts) -> Result<Json, SpotifyRefusal> {
		let words = parts.get_param("q").filter(|query| !query.is_empty());
		let (Some(words), Some(kinds)) = (words, parts.get_param("type"))
		else {
			return Err(SpotifyRefusal::INVALID);
		};
		// "Maximum length: 250", and "the sum of offset and limit cannot
		// exceed 1000"
		let number = |name: &str, other: usize| {
			parts
				.get_param(name)
				.and_then(|text| text.parse::<usize>().ok())
				.unwrap_or(other)
		};
		if words.chars().count() > 250
			|| number("offset", 0) + number("limit", 5) > 1000
		{
			return Err(SpotifyRefusal::INVALID);
		}
		let mut found = json!({});
		for kind in kinds.split(',') {
			let items = match kind {
				// more than a search tells
				"track" if words == "rain" => {
					(0..1200).map(|_| Self::five(kind)[0].clone()).collect()
				}
				"track" | "episode" => Self::five(kind),
				"album" | "artist" | "show" => {
					vec![
						Self::thing(&format!("spotify:{kind}:{kind}1"))
							.unwrap(),
					]
				}
				"audiobook" => {
					vec![Self::thing("spotify:audiobook:book1").unwrap()]
				}
				"playlist" => vec![Json::Null],
				_ => return Err(SpotifyRefusal::INVALID),
			};
			found[format!("{kind}s")] = Self::page(parts, items, 10)?;
		}
		Ok(found)
	}

	/// A page of `items`, its `next` the address asked but for the offset.
	fn page(
		parts: &RequestParts,
		items: Vec<Json>,
		most: usize,
	) -> Result<Json, SpotifyRefusal> {
		let number = |name: &str, other: usize| match parts.get_param(name) {
			Some(text) => {
				text.parse::<usize>().map_err(|_| SpotifyRefusal::INVALID)
			}
			None => Ok(other),
		};
		let (limit, offset) = (number("limit", 5)?, number("offset", 0)?);
		if limit > most || limit == 0 {
			return Err(SpotifyRefusal(400, "Invalid limit"));
		}
		let start = offset.min(items.len());
		let end = (start + limit.min(Self::PAGE)).min(items.len());
		let next = (end < items.len())
			.then(|| Self::linked(parts, "offset", &end.to_string()));
		Ok(json!({
			"href": format!("{}page", SpotifyAccount::BASE),
			"items": items[start..end], "limit": limit, "next": next,
			"offset": offset, "previous": null, "total": items.len(),
		}))
	}

	/// The address `parts` asked, `name` being `value` in it.
	fn linked(parts: &RequestParts, name: &str, value: &str) -> String {
		let mut url = parts.url().clone();
		url.params_mut().remove(name);
		url.with_param(name, value).to_string()
	}
}

impl SpotifyState {
	/// What is saved of a kind, and when where the listing says.
	fn saved_of(&self, kind: &str, says_when: bool) -> Vec<Json> {
		let prefix = format!("spotify:{kind}:");
		self.saved
			.iter()
			.filter(|(uri, _)| uri.starts_with(&prefix))
			.map(|(uri, saved)| {
				let thing = SpotifyMock::thing(uri).unwrap();
				match says_when {
					true => json!({
						"added_at": saved.format_iso8601_secs(), kind: thing,
					}),
					false => thing,
				}
			})
			.collect()
	}

	/// Those of forty uris, in the query and never the body.
	fn library(&mut self, parts: &RequestParts, path: &[&str]) -> Answered {
		const KINDS: [&str; 7] = [
			"track",
			"album",
			"episode",
			"show",
			"audiobook",
			"artist",
			"playlist",
		];
		let uris = parts
			.get_param("uris")
			.ok_or(SpotifyRefusal::INVALID)?
			.split(',')
			.map(ToString::to_string)
			.collect::<Vec<_>>();
		let is_known = |uri: &String| {
			uri.split(':')
				.nth(1)
				.is_some_and(|kind| KINDS.contains(&kind))
		};
		if uris.len() > 40 || !uris.iter().all(is_known) {
			return Err(SpotifyRefusal::INVALID);
		}
		let is_saved = |state: &Self, uri: &String| {
			state.saved.iter().any(|(saved, _)| saved == uri)
		};
		match (*parts.method(), path) {
			(HttpMethod::Get, ["me", "library", "contains"]) => {
				let saved = uris
					.iter()
					.map(|uri| is_saved(self, uri))
					.collect::<Vec<_>>();
				Ok((200, Some(json!(saved))))
			}
			(HttpMethod::Put, ["me", "library"]) => {
				for uri in uris {
					if !is_saved(self, &uri) {
						self.saved.push((uri, Timestamp::now()));
					}
				}
				Ok((200, None))
			}
			(HttpMethod::Delete, ["me", "library"]) => {
				self.saved.retain(|(uri, _)| !uris.contains(uri));
				Ok((200, None))
			}
			_ => Err(SpotifyRefusal::NOT_FOUND),
		}
	}

	fn player(
		&mut self,
		parts: &RequestParts,
		path: &[&str],
		body: &str,
	) -> Answered {
		let done = Ok((204, None));
		// 1. what is read
		if *parts.method() == HttpMethod::Get {
			let episodes = parts
				.get_param("additional_types")
				.is_some_and(|types| types.contains("episode"));
			return match path {
				[] => match &self.player {
					Some(player) => Ok((200, Some(player.json(episodes)))),
					None => done,
				},
				["devices"] => {
					Ok((200, Some(json!({"devices": self.devices()}))))
				}
				["queue"] => {
					let playing = self.player.as_ref().and_then(|player| {
						SpotifyMock::thing(player.item.as_ref()?)
					});
					let queue = self
						.queue
						.iter()
						.map(|uri| SpotifyMock::thing(uri))
						.collect::<Vec<_>>();
					Ok((
						200,
						Some(json!({
							"currently_playing": playing, "queue": queue,
						})),
					))
				}
				["recently-played"] => {
					self.history(parts).map(|page| (200, Some(page)))
				}
				_ => Err(SpotifyRefusal::NOT_FOUND),
			};
		}
		// 2. what is asked of a device, the active one where none is named
		let body = match body.is_empty() {
			true => json!({}),
			false => serde_json::from_str::<Json>(body)
				.map_err(|_| SpotifyRefusal::INVALID)?,
		};
		let device = match (path, parts.get_param("device_id")) {
			([], _) => {
				let ids = body["device_ids"].as_array();
				match ids.map(Vec::as_slice) {
					Some([id]) => id.as_str().map(ToString::to_string),
					_ => return Err(SpotifyRefusal::INVALID),
				}
			}
			(_, Some(device)) => Some(device.to_string()),
			(_, None) => {
				self.player.as_ref().map(|player| player.device.clone())
			}
		}
		.filter(|device| device.starts_with("device"))
		.ok_or(SpotifyRefusal::NOT_FOUND)?;
		let text =
			|name: &str| parts.get_param(name).ok_or(SpotifyRefusal::INVALID);
		let player = self.player.get_or_insert_with(|| StoredPlayer {
			device: device.clone(),
			item: None,
			context: None,
			is_playing: false,
			progress: 0,
			volume: 40,
			is_shuffled: false,
			repeat: "off".into(),
		});
		match (*parts.method(), path) {
			(HttpMethod::Put, []) => {
				player.device = device;
				player.is_playing |= body["play"] == true;
			}
			(HttpMethod::Put, ["play"]) => player.play(&body)?,
			(HttpMethod::Put, ["pause"]) => player.is_playing = false,
			(HttpMethod::Put, ["seek"]) => {
				player.progress = text("position_ms")?
					.parse()
					.map_err(|_| SpotifyRefusal::INVALID)?;
			}
			(HttpMethod::Put, ["volume"]) => {
				player.volume = text("volume_percent")?
					.parse()
					.ok()
					.filter(|volume| *volume <= 100)
					.ok_or(SpotifyRefusal::INVALID)?;
			}
			(HttpMethod::Put, ["shuffle"]) => {
				player.is_shuffled = text("state")?
					.parse()
					.map_err(|_| SpotifyRefusal::INVALID)?;
			}
			(HttpMethod::Put, ["repeat"]) => {
				let repeat = text("state")?;
				if !["track", "context", "off"].contains(&repeat) {
					return Err(SpotifyRefusal::INVALID);
				}
				player.repeat = repeat.into();
			}
			(HttpMethod::Post, ["next"]) => self.skipped.push((device, "next")),
			(HttpMethod::Post, ["previous"]) => {
				self.skipped.push((device, "previous"));
			}
			(HttpMethod::Post, ["queue"]) => {
				let uri = text("uri")?;
				if !StoredPlaylist::takes(uri) {
					return Err(SpotifyRefusal::INVALID);
				}
				self.queue.push(uri.into());
			}
			_ => return Err(SpotifyRefusal::NOT_FOUND),
		}
		done
	}

	/// One that plays, one that takes nothing and so has no id.
	fn devices(&self) -> Json {
		let active = self.player.as_ref().map(|player| player.device.as_str());
		json!([
			{
				"id": "device1", "name": "Kitchen", "type": "speaker",
				"is_active": active == Some("device1"),
				"is_private_session": false, "is_restricted": false,
				"volume_percent": 40, "supports_volume": true,
			},
			{
				"id": null, "name": "Car", "type": "automobile",
				"is_active": false, "is_private_session": false,
				"is_restricted": true, "volume_percent": null,
				"supports_volume": false,
			},
		])
	}

	/// "If `after` is specified, `before` must not be".
	fn history(&self, parts: &RequestParts) -> Result<Json, SpotifyRefusal> {
		let time = |name: &str| match parts.get_param(name) {
			Some(text) => match text.parse::<i64>() {
				Ok(millis) => Ok(Some(millis)),
				Err(_) => Err(SpotifyRefusal::INVALID),
			},
			None => Ok(None),
		};
		let (after, before) = (time("after")?, time("before")?);
		if after.is_some() && before.is_some() {
			return Err(SpotifyRefusal::INVALID);
		}
		let heard = self
			.heard
			.iter()
			.rev()
			.filter(|(time, _)| {
				after.is_none_or(|after| time.millis() > after)
					&& before.is_none_or(|before| time.millis() < before)
			})
			.collect::<Vec<_>>();
		let page = &heard[..heard.len().min(SpotifyMock::PAGE)];
		let next = (heard.len() > page.len()).then(|| {
			let last = page.last().unwrap().0.millis().to_string();
			let mut url = parts.url().clone();
			url.params_mut().remove("after");
			SpotifyMock::linked(
				&RequestParts::new(HttpMethod::Get, url),
				"before",
				&last,
			)
		});
		let items = page
			.iter()
			.map(|(time, uri)| {
				json!({
					"track": SpotifyMock::thing(uri),
					"played_at": time.format_iso8601(), "context": null,
				})
			})
			.collect::<Vec<_>>();
		Ok(json!({"items": items, "next": next, "limit": 50, "cursors": null}))
	}

	/// "Defaults to `true`" of `public`.
	fn create(&mut self, asked: &Json) -> Result<Json, SpotifyRefusal> {
		let name = asked["name"].as_str().ok_or(SpotifyRefusal::INVALID)?;
		let mut playlist = StoredPlaylist {
			id: format!("made{}", self.playlists.len()),
			name: name.into(),
			description: String::new(),
			is_public: true,
			is_collaborative: false,
			owner: SpotifyMock::USER.into(),
			items: default(),
			version: 0,
		};
		playlist.update(asked)?;
		let made = playlist.json();
		self.playlists.push(playlist);
		Ok(made)
	}

	fn count(&self, playlist: &str) -> usize {
		self.playlists
			.iter()
			.filter(|stored| stored.name == playlist)
			.count()
	}
}

impl StoredPlayer {
	/// An episode is told of only to who says they know of them.
	fn json(&self, episodes: bool) -> Json {
		let item = self
			.item
			.as_ref()
			.filter(|uri| episodes || !uri.contains(":episode:"));
		let context = self
			.context
			.as_ref()
			.map(|uri| json!({"uri": uri, "type": uri.split(':').nth(1)}));
		json!({
			"device": {
				"id": self.device, "name": "Kitchen", "type": "speaker",
				"is_active": true, "is_private_session": false,
				"is_restricted": false, "volume_percent": self.volume,
				"supports_volume": true,
			},
			"repeat_state": self.repeat, "shuffle_state": self.is_shuffled,
			"context": context, "timestamp": 1_796_036_697_023_u64,
			"progress_ms": self.progress, "is_playing": self.is_playing,
			"item": item.and_then(|uri| SpotifyMock::thing(uri)),
			"currently_playing_type": match item {
				Some(uri) => uri.split(':').nth(1).unwrap(),
				None => "unknown",
			},
		})
	}

	/// "Only available when context_uri corresponds to an album or playlist", of
	/// an `offset`.
	fn play(&mut self, body: &Json) -> Result<(), SpotifyRefusal> {
		let is_known = body.as_object().is_some_and(|body| {
			body.keys().all(|key| {
				["context_uri", "uris", "offset", "position_ms"]
					.contains(&key.as_str())
			})
		});
		if !is_known {
			return Err(SpotifyRefusal::INVALID);
		}
		match (body["context_uri"].as_str(), body["uris"].as_array()) {
			(Some(_), Some(_)) => return Err(SpotifyRefusal::INVALID),
			(Some(context), None) => {
				let holds = context.contains(":album:")
					|| context.contains(":playlist:");
				if !holds && !body["offset"].is_null() {
					return Err(SpotifyRefusal::INVALID);
				}
				self.context = Some(context.into());
				self.item = body["offset"]["uri"]
					.as_str()
					.unwrap_or("spotify:track:track0")
					.to_string()
					.xsome();
			}
			(None, Some(uris)) => {
				let first = uris.first().and_then(Json::as_str);
				self.item =
					Some(first.ok_or(SpotifyRefusal::INVALID)?.to_string());
				self.context = None;
			}
			(None, None) => {}
		}
		if let Some(progress) = body["position_ms"].as_u64() {
			self.progress = progress;
		}
		self.is_playing = true;
		Ok(())
	}
}

impl StoredPlaylist {
	/// "You can't add local files", nor anything that holds others.
	fn takes(uri: &str) -> bool {
		["spotify:track:", "spotify:episode:"]
			.iter()
			.any(|prefix| uri.starts_with(prefix))
	}

	fn snapshot(&self) -> String { format!("{}v{}", self.id, self.version) }

	/// The answer of a change, whose version is another.
	fn changed(&mut self) -> Json {
		self.version += 1;
		json!({"snapshot_id": self.snapshot()})
	}

	fn json(&self) -> Json {
		let mut json = SpotifyMock::named("playlist", &self.id, &self.name);
		json["description"] = match self.description.as_str() {
			"" => Json::Null,
			description => description.into(),
		};
		json["public"] = self.is_public.into();
		json["collaborative"] = self.is_collaborative.into();
		json["snapshot_id"] = self.snapshot().into();
		json["owner"] = json!({
			"type": "user", "id": self.owner, "display_name": null,
		});
		// "omitted for Spotify-owned editorial playlists"
		if self.owner != "spotify" {
			json["items"] = json!({"href": "", "total": self.items.len()});
		}
		json
	}

	fn list(&self, parts: &RequestParts) -> Result<Json, SpotifyRefusal> {
		// "return `404` for their items"
		if self.owner == "spotify" {
			return Err(SpotifyRefusal::NOT_FOUND);
		}
		let types = parts.get_param("additional_types").unwrap_or("track");
		let items = self
			.items
			.iter()
			.map(|uri| {
				let item = uri
					.as_ref()
					.filter(|uri| {
						types.contains("episode") || !uri.contains(":episode:")
					})
					.and_then(|uri| SpotifyMock::thing(uri));
				json!({
					"added_at": "2026-11-30T14:05:00Z", "item": item,
					"is_local": uri.as_deref() == Some(SpotifyMock::LOCAL),
				})
			})
			.collect::<Vec<_>>();
		let mut page = SpotifyMock::page(parts, items, 100)?;
		if let Some(next) = page["next"].as_str() {
			let mut next = Url::parse(next).unwrap();
			next.params_mut().remove("additional_types");
			page["next"] = next.to_string().into();
		}
		Ok(page)
	}

	/// A collaborative playlist "can't be public".
	fn update(&mut self, asked: &Json) -> Result<(), SpotifyRefusal> {
		let is_public = asked["public"].as_bool().unwrap_or(self.is_public);
		let is_collaborative = asked["collaborative"]
			.as_bool()
			.unwrap_or(self.is_collaborative);
		if is_public && is_collaborative {
			return Err(SpotifyRefusal::FORBIDDEN);
		}
		self.is_public = is_public;
		self.is_collaborative = is_collaborative;
		if let Some(name) = asked["name"].as_str() {
			self.name = name.into();
		}
		if let Some(description) = asked["description"].as_str() {
			self.description = description.into();
		}
		self.version += 1;
		Ok(())
	}

	fn add(&mut self, asked: &Json) -> Result<Json, SpotifyRefusal> {
		let uris = asked["uris"]
			.as_array()
			.filter(|uris| (1..=100).contains(&uris.len()))
			.ok_or(SpotifyRefusal::INVALID)?
			.iter()
			.map(|uri| {
				uri.as_str()
					.filter(|uri| Self::takes(uri))
					.map(|uri| Some(uri.to_string()))
					.ok_or(SpotifyRefusal::INVALID)
			})
			.collect::<Result<Vec<_>, _>>()?;
		let index = match asked["position"].as_u64() {
			Some(index) if index as usize > self.items.len() => {
				return Err(SpotifyRefusal::INVALID);
			}
			Some(index) => index as usize,
			None => self.items.len(),
		};
		self.items.splice(index..index, uris);
		Ok(self.changed())
	}

	fn remove(&mut self, asked: &Json) -> Result<Json, SpotifyRefusal> {
		let uris = asked["items"]
			.as_array()
			.filter(|items| (1..=100).contains(&items.len()))
			.ok_or(SpotifyRefusal::INVALID)?
			.iter()
			.map(|item| {
				item["uri"]
					.as_str()
					.filter(|uri| Self::takes(uri))
					.map(|uri| Some(uri.to_string()))
					.ok_or(SpotifyRefusal::INVALID)
			})
			.collect::<Result<Vec<_>, _>>()?;
		if !uris.iter().all(|uri| self.items.contains(uri)) {
			return Err(SpotifyRefusal::INVALID);
		}
		self.items.retain(|item| !uris.contains(item));
		Ok(self.changed())
	}

	/// Replacing what there is shares the address, by `uris`.
	fn reorder(&mut self, asked: &Json) -> Result<Json, SpotifyRefusal> {
		let number =
			|name: &str| asked[name].as_u64().map(|number| number as usize);
		let (Some(start), Some(before), None) = (
			number("range_start"),
			number("insert_before"),
			asked.get("uris"),
		) else {
			return Err(SpotifyRefusal::INVALID);
		};
		let end = start + number("range_length").unwrap_or(1);
		if end > self.items.len() || before > self.items.len() {
			return Err(SpotifyRefusal::INVALID);
		}
		let moved = self.items.drain(start..end).collect::<Vec<_>>();
		let index = match before > start {
			true => before - moved.len(),
			false => before,
		};
		self.items.splice(index..index, moved);
		Ok(self.changed())
	}
}

impl VendorMock for SpotifyMock {
	fn install(&self, app: &mut App) { app.add_plugins(SpotifyPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let is_known = parts
				.headers
				.first_raw("authorization")
				.and_then(|sent| sent.strip_prefix("Bearer "))
				.is_some_and(|sent| sent.contains(MockTransport::CREDENTIAL));
			if !is_known {
				return this
					.refuse(
						&Request::from_parts(parts, body),
						MockRefusal::LapsedToken,
					)
					.unwrap()
					.xok();
			}
			// refused in plain words, not in the shape of other refusals
			if this.state().is_unlisted {
				return Response::from_status(StatusCode::FORBIDDEN)
					.with_body(
						"Check settings on \
						 https://developer.spotify.com/dashboard, the user may \
						 not be registered.",
					)
					.xok();
			}
			let body = body.into_bytes().await?;
			match this.reply(&parts, core::str::from_utf8(&body)?) {
				Ok((status, body)) => match body {
					Some(body) => Response::with_json(&body)?,
					None => Response::from_status(StatusCode::OK),
				}
				.with_status(StatusCode::new(status))
				.xok(),
				Err(refusal) => refusal.respond().xok(),
			}
		})
	}

	/// By [API calls](https://developer.spotify.com/personal/documentation/web-api/concepts/api-calls)
	/// and [quotas and rate limits](https://developer.spotify.com/personal/documentation/web-api/concepts/rate-limits-personal).
	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		let limited = |wait: Duration, reason: Json| {
			let mut error =
				json!({"status": 429, "message": "Too many requests"});
			if !reason.is_null() {
				error["reason"] = reason;
			}
			Response::with_json(&json!({ "error": error }))
				.unwrap()
				.with_status(StatusCode::new(429))
				.with_header("retry-after", &wait.as_secs().to_string())
		};
		match refusal {
			MockRefusal::LapsedToken => {
				SpotifyRefusal(401, "The access token expired").respond()
			}
			MockRefusal::RefusedScope => {
				SpotifyRefusal(403, "Insufficient client scope").respond()
			}
			MockRefusal::Forbidden => SpotifyRefusal::FORBIDDEN.respond(),
			MockRefusal::Throttled { wait } => limited(wait, Json::Null),
			MockRefusal::QuotaSpent => limited(
				Duration::from_secs(24 * 60 * 60),
				"QUOTA_EXCEEDED".into(),
			),
			MockRefusal::NotFound => SpotifyRefusal::NOT_FOUND.respond(),
			// a listing's cursor is a time or a place, which none refuses
			MockRefusal::CursorExpired => return None,
			MockRefusal::Unavailable => {
				SpotifyRefusal(503, "Service Unavailable").respond()
			}
		}
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		let MockEvent::Arrives { .. } = event else {
			return;
		};
		let mut state = self.state();
		let (last, _) = state.heard.last().unwrap().clone();
		let heard = Timestamp::from_millis(
			Timestamp::now().millis().max(last.millis() + 1),
		);
		state.heard.push((heard, "spotify:track:track1".into()));
	}
}

const VERBS: &str = r#"verbs=["spotify", "spotify/save", "spotify/unsave",
	"spotify/play", "spotify/pause", "spotify/next", "spotify/previous",
	"spotify/seek", "spotify/volume", "spotify/shuffle", "spotify/repeat",
	"spotify/enqueue", "spotify/transfer", "spotify/create-playlist",
	"spotify/update-playlist", "spotify/add-to-playlist",
	"spotify/remove-from-playlist", "spotify/move-in-playlist"]"#;

/// Run `test` with the user signed in and their tag declaring `tag` too.
async fn with_scene<Fut>(
	mock: &SpotifyMock,
	tag: &str,
	test: impl 'static + FnOnce(MockScene) -> Fut,
) where
	Fut: 'static + Future<Output = Result>,
{
	let scene = format!(
		r#"
<SpotifyAccount bx:ref="home" name="home"
	client_id="AppClientId" secret="HOME_SPOTIFY"/>
<Router>
	<Spotify account=$entity:home {tag}/>
</Router>
"#
	);
	MockTransport::new(mock.clone())
		.run(&scene, test)
		.await
		.unwrap();
}

fn uri(text: &str) -> SpotifyUri { SpotifyUri::parse(text).unwrap() }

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

#[beet::test(timeout_ms = 60_000)]
async fn reads_conform() {
	with_scene(&SpotifyMock::new(), "", |scene| async move {
		let checks = ContractChecks::new(&scene.mock);
		let spotify = scene.own::<SpotifyClient>().await?;
		let client = &spotify;
		// 1. each kind of answer, in every way it may be refused
		checks
			.read("playing", || {
				let client = client.clone();
				Box::pin(async move { client.playing().await })
			})
			.await?;
		checks
			.read("search", || {
				let client = client.clone();
				Box::pin(async move {
					client.search("pond", SpotifyKind::Track, None).await
				})
			})
			.await?;
		checks
			.read("history", || {
				let client = client.clone();
				Box::pin(async move { client.history(None, None).await })
			})
			.await?;
		// 2. what is not there
		checks
			.missing("item", || {
				let client = client.clone();
				Box::pin(async move {
					client.item(&uri("spotify:track:track1")).await
				})
			})
			.await?;
		checks
			.missing("playlist", || {
				let client = client.clone();
				Box::pin(async move {
					client.playlist(&uri(SpotifyMock::MIX)).await
				})
			})
			.await?;
		checks
			.missing_parent("contents", || {
				let client = client.clone();
				Box::pin(async move {
					client.contents(&uri(SpotifyMock::MIX), None).await
				})
			})
			.await?;
		OK
	})
	.await;
}

/// Every page of each listing, one of nothing among them, and each item by its
/// place.
#[beet::test(timeout_ms = 60_000)]
async fn lists_to_the_end() {
	with_scene(&SpotifyMock::new(), "", |scene| async move {
		let checks = ContractChecks::new(&scene.mock);
		let spotify = scene.own::<SpotifyClient>().await?;
		let client = &spotify;
		// 1. a playlist, a file of the user's own in it
		let entries = checks
			.pages("contents", |page| {
				let client = client.clone();
				Box::pin(async move {
					client.contents(&uri(SpotifyMock::MIX), page).await
				})
			})
			.await?;
		entries
			.iter()
			.map(|entry| (entry.index, entry.item.uri.as_str()))
			.collect::<Vec<_>>()
			.xpect_eq(vec![
				(0, "spotify:track:track0"),
				(1, "spotify:track:track1"),
				(2, "spotify:episode:episode1"),
				(6, "spotify:track:track2"),
				(7, SpotifyMock::LOCAL),
				(8, "spotify:episode:episode1"),
			]);
		entries[0].item.by.xpect_eq(vec!["Robin Reed"]);
		entries[2]
			.item
			.part_of
			.as_ref()
			.unwrap()
			.name
			.as_str()
			.xpect_eq("Out of doors");
		// 2. what else holds something
		for (holder, count) in [
			("spotify:album:album1", 5),
			("spotify:show:show1", 5),
			("spotify:audiobook:book1", 5),
			("spotify:artist:artist1", 1),
		] {
			checks
				.listing(holder, |page| {
					let client = client.clone();
					Box::pin(async move {
						client.contents(&uri(holder), page).await
					})
				})
				.await?
				.len()
				.xpect_eq(count);
		}
		// 3. what is the user's
		for (kind, count) in [
			(SpotifyKind::Track, 7),
			(SpotifyKind::Album, 1),
			(SpotifyKind::Episode, 0),
			(SpotifyKind::Show, 0),
			(SpotifyKind::Audiobook, 1),
			(SpotifyKind::Artist, 1),
		] {
			let saved = checks
				.listing("library", |page| {
					let client = client.clone();
					Box::pin(async move { client.library(kind, page).await })
				})
				.await?;
			saved.len().xpect_eq(count);
			saved.iter().all(|one| one.item.kind == kind).xpect_true();
		}
		checks
			.listing("playlists", |page| {
				let client = client.clone();
				Box::pin(async move { client.playlists(page).await })
			})
			.await?
			.len()
			.xpect_eq(4);
		let since = Timestamp::from_secs(1_790_000_400);
		for (since, count) in [(None, 7), (Some(since), 4)] {
			checks
				.listing("history", |page| {
					let client = client.clone();
					Box::pin(async move { client.history(since, page).await })
				})
				.await?
				.len()
				.xpect_eq(count);
		}
		OK
	})
	.await;
}

/// An act of a token happens once, and one whose answer is lost says so.
#[beet::test(timeout_ms = 60_000)]
async fn acts_conform() {
	let mock = SpotifyMock::new();
	let spotify = mock.clone();
	with_scene(&mock, "", |scene| async move {
		let checks = ContractChecks::new(&scene.mock);
		let client = scene.own::<SpotifyClient>().await?;
		let receipts =
			CallReceipts::new(scene.tables().await?, Spotify::ID, "home");
		let (client, receipts, spotify) = (&client, &receipts, &spotify);
		let told = |count: usize| -> Reply<usize> {
			Box::pin(async move { count.xok() })
		};
		// 1. by token
		checks
			.act(
				"create a playlist",
				false,
				|act, token| {
					let playlist = SpotifyNewPlaylist {
						name: format!("made {act}"),
						description: "Songs".into(),
						is_public: false,
					};
					client.create_playlist(receipts, playlist, token)
				},
				|act| told(spotify.state().count(&format!("made {act}"))),
			)
			.await?;
		let track = |act: usize| uri(&format!("spotify:track:track{act}"));
		let held = |act: usize| {
			let track = Some(track(act + 100).to_string());
			spotify.state().playlists[3]
				.items
				.iter()
				.filter(|item| **item == track)
				.count()
		};
		let road = uri("spotify:playlist:road1");
		checks
			.act(
				"add to a playlist",
				false,
				|act, token| {
					let items = vec![track(act + 100)];
					client.add_to_playlist(receipts, &road, items, None, token)
				},
				|act| told(held(act)),
			)
			.await?;
		// 2. what is never sent twice
		for skip in [SpotifyPlayerAct::Next, SpotifyPlayerAct::Previous] {
			checks
				.spoiled(
					"skip",
					false,
					|act, _| {
						let (client, skip) = (client.clone(), skip.clone());
						Box::pin(async move {
							let device = format!("device{act}");
							client.player(skip, Some(&device)).await
						})
					},
					|act| {
						let device = format!("device{act}");
						told(
							spotify
								.state()
								.skipped
								.iter()
								.filter(|(skipped, _)| *skipped == device)
								.count(),
						)
					},
				)
				.await?;
		}
		checks
			.spoiled(
				"enqueue",
				false,
				|act, _| {
					let client = client.clone();
					let act = SpotifyPlayerAct::Enqueue(track(act + 100));
					Box::pin(async move { client.player(act, None).await })
				},
				|act| {
					let track = track(act + 100);
					let state = spotify.state();
					told(
						state
							.queue
							.iter()
							.filter(|uri| **uri == track.as_str())
							.count(),
					)
				},
			)
			.await?;
		// 3. what ends the same however often it is asked
		checks
			.settles(
				"remove from a playlist",
				|act| {
					let items = vec![track(act + 100)];
					let added = client.add_to_playlist(
						receipts,
						&road,
						items,
						None,
						CallToken::mint(),
					);
					Box::pin(async move { added.await.map(drop) })
				},
				|act| {
					let (client, road) = (client.clone(), road.clone());
					let items = vec![track(act + 100)];
					Box::pin(async move {
						client.remove_from_playlist(&road, items).await
					})
				},
				|act| {
					let is_gone = held(act) == 0;
					Box::pin(async move { is_gone.xok() })
				},
			)
			.await?;
		checks
			.settles(
				"save",
				|_| Box::pin(async { OK }),
				|act| {
					let (client, track) = (client.clone(), track(act + 100));
					Box::pin(
						async move { client.save(vec![track], true).await },
					)
				},
				|act| {
					let track = track(act + 100);
					let is_saved = spotify
						.state()
						.saved
						.iter()
						.any(|(uri, _)| *uri == track.as_str());
					Box::pin(async move { is_saved.xok() })
				},
			)
			.await?;
		checks
			.settles(
				"play",
				|_| Box::pin(async { OK }),
				|act| {
					let client = client.clone();
					let track = track(act + 100).as_str().into();
					Box::pin(async move {
						let play =
							SpotifyPlayback::parse(&[track], None, None)?;
						client.play(play, None).await
					})
				},
				|act| {
					let track = track(act + 100).to_string();
					let player = spotify.state().player.clone().unwrap();
					Box::pin(async move { (player.item == Some(track)).xok() })
				},
			)
			.await?;
		OK
	})
	.await;
}

#[beet::test(timeout_ms = 60_000)]
async fn its_feed_conforms() {
	let watch = r#"watch=["history"]"#;
	with_scene(&SpotifyMock::new(), watch, |scene| async move {
		let feed = scene.feed("history").await?;
		ChangeChecks::new(&scene.mock).feed(&feed).await
	})
	.await;
}

/// The immutable id, and not the user's, till the session ends.
#[beet::test]
async fn names_its_user() {
	with_scene(&SpotifyMock::new(), "", |scene| async move {
		let client = scene.own::<SpotifyClient>().await?;
		client
			.account
			.check()
			.await?
			.id
			.unwrap()
			.as_str()
			.xpect_eq("aB3dE5fG7h");
		let VendorAccountState::SignedIn {
			signed_in_at,
			idle_until,
			ends_at,
			..
		} = client.account.state().await?
		else {
			bevybail!("the user is signed in");
		};
		idle_until.xpect_none();
		ends_at
			.unwrap()
			.xpect_eq(signed_in_at + Duration::from_secs(180 * 24 * 60 * 60));
		OK
	})
	.await;
}

/// A user the app does not list is told so in Spotify's words.
#[beet::test]
async fn says_who_is_not_listed() {
	let mock = SpotifyMock::new();
	mock.state().is_unlisted = true;
	with_scene(&mock, VERBS, |scene| async move {
		ask(&scene, "spotify/search?query=pond")
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("may not be registered");
		OK
	})
	.await;
}

/// A kind of thing Spotify has not documented fails no reading.
#[beet::test]
async fn reads_a_new_kind() {
	let mock = SpotifyMock::new();
	mock.state().queue.push("spotify:hologram:one".into());
	with_scene(&mock, VERBS, |scene| async move {
		let queue = ask(&scene, "spotify/queue").await?;
		queue["next"][1]["kind"].xpect_eq(json!("unknown"));
		queue["next"][0]["name"].xpect_eq(json!("The track1"));
		OK
	})
	.await;
}

/// Each verb of the player, as a command asks it.
#[beet::test]
async fn plays() {
	let mock = SpotifyMock::new();
	let spotify = mock.clone();
	with_scene(&mock, VERBS, |scene| async move {
		// 1. what is on
		let playing = ask(&scene, "spotify/playing").await?;
		playing["item"]["name"].xpect_eq(json!("The track0"));
		playing["context"].xpect_eq(json!(SpotifyMock::MIX));
		playing["repeat"].xpect_eq(json!("off"));
		let devices = ask(&scene, "spotify/devices").await?;
		devices[0]["is_active"].xpect_eq(json!(true));
		devices[1]["id"].xpect_eq(Json::Null);
		// 2. something else, from the middle
		ask(
			&scene,
			"spotify/play?item=https://open.spotify.com/album/album1\
			 &first=spotify:track:track3&progress=90s",
		)
		.await?;
		let player = || spotify.state().player.clone().unwrap();
		player().context.unwrap().xpect_eq("spotify:album:album1");
		player().item.unwrap().xpect_eq("spotify:track:track3");
		player().progress.xpect_eq(90_000);
		ask(
			&scene,
			"spotify/play?item=spotify:episode:episode2\
			 &item=spotify:track:track2",
		)
		.await?;
		let playing = ask(&scene, "spotify/playing").await?;
		playing["kind"].xpect_eq(json!("episode"));
		playing["item"]["part_of"]["name"].xpect_eq(json!("Out of doors"));
		// 3. everything else a player does
		for act in [
			"pause",
			"seek?progress=2s",
			"volume?percent=55",
			"shuffle",
			"repeat?repeat=context",
			"enqueue?item=spotify:track:track4",
			"next?device=device7",
			"previous",
			"transfer?device=device2",
		] {
			ask(&scene, &format!("spotify/{act}")).await?;
		}
		let left = player();
		(left.is_playing, left.progress, left.volume)
			.xpect_eq((false, 2_000, 55));
		(left.is_shuffled, left.repeat.as_str()).xpect_eq((true, "context"));
		left.device.as_str().xpect_eq("device2");
		spotify.state().skipped.clone().xpect_eq(vec![
			("device7".to_string(), "next"),
			("device1".to_string(), "previous"),
		]);
		ask(&scene, "spotify/shuffle?off").await?;
		player().is_shuffled.xpect_false();
		let queue = ask(&scene, "spotify/queue").await?;
		queue["next"][1]["name"].xpect_eq(json!("The track4"));
		// 4. go on, and then nothing at all
		ask(&scene, "spotify/play").await?;
		player().is_playing.xpect_true();
		spotify.state().player = None;
		ask(&scene, "spotify/playing").await?.xpect_eq(Json::Null);
		OK
	})
	.await;
}

/// Nothing is sent of what Spotify would not take.
#[beet::test]
async fn refuses_before_it_asks() {
	with_scene(&SpotifyMock::new(), VERBS, |scene| async move {
		let asked = scene.mock.calls().len();
		let long = format!("search?query={}", "a".repeat(251));
		for (path, said) in [
			("search?query=pond&kind=song", "`song` is none of"),
			("item?item=pond", "no Spotify uri"),
			("contents?item=spotify:track:track1", "not one of what"),
			(long.as_str(), "250 characters"),
			("save", "name an item"),
			("save?item=spotify:chapter:chapter1", "not one of what"),
			("play?item=spotify:chapter:chapter1", "not one of what"),
			(
				"play?item=spotify:track:track1&first=spotify:track:track2",
				"only an album or a playlist",
			),
			(
				"play?item=spotify:artist:artist1&first=spotify:track:track2",
				"not one of what",
			),
			(
				"play?item=spotify:album:album1&item=spotify:track:track1",
				"not one of what",
			),
			("volume?percent=101", "from 0 to 100"),
			("repeat?repeat=all", "none of `off`"),
			("top?during=week", "none of `month`"),
			(
				"update-playlist?playlist=spotify:playlist:mix1",
				"say what to change",
			),
			(
				"update-playlist?playlist=spotify:playlist:mix1&public\
				 &collaborative",
				"not both public",
			),
			(
				"add-to-playlist?playlist=spotify:playlist:mix1\
				 &item=spotify:local:Ann:Songs:One:120",
				"not one of what",
			),
			(
				"move-in-playlist?playlist=spotify:playlist:mix1&index=2\
				 &before=3&snapshot=mix1v1",
				"moves nothing",
			),
		] {
			ask(&scene, &format!("spotify/{path}"))
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains(said);
		}
		let many = "&item=spotify:track:track1".repeat(41);
		ask(&scene, &format!("spotify/save?{}", &many[1..]))
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("40 items at once");
		scene.mock.calls().len().xpect_eq(asked);
		OK
	})
	.await;
}

/// A playlist made, filled, put in order and let go of.
#[beet::test]
async fn keeps_playlists() {
	let mock = SpotifyMock::new();
	let spotify = mock.clone();
	with_scene(&mock, VERBS, |scene| async move {
		// 1. private unless it is said to be public
		let make = "spotify/create-playlist?name=Road%20trip&token=one";
		let made = ask(&scene, make).await?;
		made["is_public"].xpect_eq(json!(false));
		ask(&scene, make).await?["uri"].xpect_eq(made["uri"].clone());
		let made = made["uri"].as_str().unwrap().to_string();
		// 2. three in it, the first last
		let add = format!(
			"spotify/add-to-playlist?playlist={made}\
			 &item=spotify:track:track1&item=spotify:track:track2"
		);
		ask(&scene, &add).await?;
		let add = format!(
			"spotify/add-to-playlist?playlist={made}\
			 &item=spotify:episode:episode1&index=0"
		);
		let added = ask(&scene, &add).await?;
		let snapshot = added["snapshot"].as_str().unwrap();
		let shift = format!(
			"spotify/move-in-playlist?playlist={made}&index=0&before=3\
			 &snapshot={snapshot}"
		);
		ask(&scene, &shift).await?;
		let items = || spotify.state().playlists.last().unwrap().items.clone();
		let track = |index: usize| Some(format!("spotify:track:track{index}"));
		let episode = Some("spotify:episode:episode1".to_string());
		items().xpect_eq(vec![track(1), track(2), episode]);
		// 3. asked of the playlist as it no longer is
		ask(&scene, &shift)
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("changed since that snapshot");
		// 4. renamed, one taken out, and out of the library
		ask(
			&scene,
			&format!("spotify/update-playlist?playlist={made}&name=Home"),
		)
		.await?;
		ask(
			&scene,
			&format!(
				"spotify/remove-from-playlist?playlist={made}\
				 &item=spotify:episode:episode1"
			),
		)
		.await?;
		items().xpect_eq(vec![track(1), track(2)]);
		let found =
			ask(&scene, &format!("spotify/playlist?playlist={made}")).await?;
		found["name"].xpect_eq(json!("Home"));
		found["count"].xpect_eq(json!(2));
		for (act, is_saved) in [("save", true), ("unsave", false)] {
			ask(&scene, &format!("spotify/{act}?item={made}")).await?;
			let saved =
				ask(&scene, &format!("spotify/is-saved?item={made}")).await?;
			saved[0]["is_saved"].xpect_eq(json!(is_saved));
		}
		OK
	})
	.await;
}

/// The rest of what is read, as a command asks it.
#[beet::test]
async fn reads_by_command() {
	with_scene(&SpotifyMock::new(), VERBS, |scene| async move {
		// 1. a page, and the one after it
		let found = ask(&scene, "spotify/search?query=pond").await?;
		found["items"][0]["kind"].xpect_eq(json!("track"));
		let next = found["next"].as_str().unwrap();
		let mut url = Url::coerce("spotify/search");
		url = url.with_param("query", "pond").with_param("page", next);
		let found = ask(&scene, &url.to_string()).await?;
		found["items"].as_array().unwrap().len().xpect_eq(2);
		found["next"].xpect_eq(Json::Null);
		// 2. each kind there is, one that is gone left out
		for (kind, count) in [
			("album", 1),
			("artist", 1),
			("show", 1),
			("audiobook", 1),
			("playlist", 0),
		] {
			let path = format!("spotify/search?query=pond&kind={kind}");
			ask(&scene, &path).await?["items"]
				.as_array()
				.unwrap()
				.len()
				.xpect_eq(count);
		}
		// 3. one thing, by the address it is shared by
		let album = ask(
			&scene,
			"spotify/item?item=https://open.spotify.com/album/album1",
		)
		.await?;
		album["released"].xpect_eq(json!("2019-05"));
		album["by"].xpect_eq(json!(["Robin Reed"]));
		ask(&scene, "spotify/item?item=spotify:track:none")
			.await?
			.xpect_eq(Json::Null);
		// 4. a chapter, by the episode's uri it is listed with
		let chapters =
			ask(&scene, "spotify/contents?item=spotify:audiobook:book1")
				.await?;
		let chapter = chapters["items"][0]["item"]["uri"].as_str().unwrap();
		chapter.xpect_eq("spotify:episode:chapter0");
		ask(&scene, &format!("spotify/item?item={chapter}")).await?["kind"]
			.xpect_eq(json!("chapter"));
		// a search ends at its thousandth, whatever it links
		let url = Url::coerce("spotify/search")
			.with_param("query", "rain")
			.with_param("page", "q=rain&type=track&limit=10&offset=990");
		let found = ask(&scene, &url.to_string()).await?;
		found["items"].as_array().unwrap().len().xpect_eq(3);
		found["next"].xpect_eq(Json::Null);
		// 5. what Spotify keeps to itself
		let hits = SpotifyMock::HITS;
		ask(&scene, &format!("spotify/playlist?playlist={hits}")).await?
			["count"]
			.xpect_eq(Json::Null);
		ask(&scene, &format!("spotify/contents?item={hits}"))
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("not found");
		// 6. and the user's own
		let top = ask(&scene, "spotify/top?kind=artist&during=year").await?;
		top["items"][0]["name"].xpect_eq(json!("The artist1"));
		let heard = "spotify/history?since=2026-09-21";
		ask(&scene, heard).await?["items"][0]["item"]["kind"]
			.xpect_eq(json!("track"));
		OK
	})
	.await;
}

/// Whoever is asked sees which playlist, and that it would be public.
#[beet::test]
async fn shows_what_it_would_change() {
	with_scene(&SpotifyMock::new(), "", |scene| async move {
		let tag = scene
			.world()
			.with_state::<Query<Entity, With<SpotifyClient>>, _>(|query| {
				query.iter().next()
			})
			.await
			.unwrap();
		let tag = scene.world().entity(tag);
		for (call, said) in [
			("name=Home", "a new playlist called `Home`"),
			(
				"name=Home&public",
				"a new playlist called `Home`, which anybody may open",
			),
		] {
			tag.call_detached(
				SpotifyClient::describe_create.into_action(),
				Request::post(format!("create?{call}")),
			)
			.await?
			.xpect_eq(said);
		}
		for (call, said) in [
			("", "the playlist `The mix1`"),
			("&public=false", "the playlist `The mix1`"),
			(
				"&public=true",
				"the playlist `The mix1`, which anybody may then open",
			),
		] {
			let mix = SpotifyMock::MIX;
			tag.call_detached(
				SpotifyClient::describe_change.into_action(),
				Request::post(format!("update?playlist={mix}{call}")),
			)
			.await?
			.xpect_eq(said);
		}
		OK
	})
	.await;
}
