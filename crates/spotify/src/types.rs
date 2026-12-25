//! What Spotify answers, as the OpenAPI document of its
//! [reference](https://developer.spotify.com/personal/documentation/web-api/reference)
//! has it.
use crate::prelude::*;
use beet::prelude::*;

/// `PrivateUserObject`.
#[derive(Deserialize)]
pub struct WireUser {
	/// "A public, immutable identifier for the user's account".
	pub account_id: SmolStr,
	pub display_name: Option<SmolStr>,
}

/// `PagingObject` and `CursorPagingObject`, an item of one being `null` where
/// it is no longer to be had.
#[derive(Deserialize)]
pub struct WirePage<T> {
	pub items: Vec<Option<T>>,
	/// The address of the next page, `null` on the last.
	pub next: Option<String>,
	/// Where in the listing it begins, which a cursor's page leaves out.
	#[serde(default)]
	pub offset: usize,
}

/// `SearchItems`, of which one kind is asked for at a time, and the
/// `CursorPagedArtists` of those followed.
#[derive(Deserialize)]
pub struct WireKinds {
	#[serde(
		alias = "tracks",
		alias = "albums",
		alias = "artists",
		alias = "playlists",
		alias = "shows",
		alias = "episodes",
		alias = "audiobooks"
	)]
	pub found: WirePage<WireItem>,
}

/// A track, an episode or anything that holds some, each object of them having
/// its own of the fields here.
#[derive(Deserialize)]
pub struct WireItem {
	pub uri: SpotifyUri,
	/// A client is to check it for
	/// [new types](https://developer.spotify.com/personal/documentation/web-api/reference/get-information-about-the-users-current-playback).
	#[serde(deserialize_with = "WireItem::kind")]
	pub r#type: SpotifyKind,
	/// `null` for some files of the user's own, and empty for an album that
	/// was taken down.
	pub name: Option<String>,
	#[serde(default)]
	pub artists: Vec<WireName>,
	#[serde(default)]
	pub authors: Vec<WireName>,
	pub publisher: Option<String>,
	pub album: Option<WireParent>,
	pub show: Option<WireParent>,
	pub duration_ms: Option<u64>,
	/// `YYYY`, `YYYY-MM` or `YYYY-MM-DD`.
	pub release_date: Option<SmolStr>,
	pub is_playable: Option<bool>,
	#[serde(default)]
	pub external_urls: WireUrls,

	// ---- a playlist's ----
	pub description: Option<String>,
	pub owner: Option<WireOwner>,
	pub public: Option<bool>,
	#[serde(default)]
	pub collaborative: bool,
	pub snapshot_id: Option<SmolStr>,
	pub items: Option<WireTotal>,
}

impl WireItem {
	/// A word that is not known fails no listing.
	fn kind<'de, D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> core::result::Result<SpotifyKind, D::Error> {
		let word = SmolStr::deserialize(deserializer)?;
		SpotifyKind::parse(&word)
			.unwrap_or(SpotifyKind::Unknown)
			.xok()
	}
}

/// An artist, or the author of an audiobook.
#[derive(Deserialize)]
pub struct WireName {
	pub name: Option<String>,
}

/// The album or show an item is of, whose uri a file of the user's own has not.
#[derive(Deserialize)]
pub struct WireParent {
	pub uri: Option<SpotifyUri>,
	pub name: Option<String>,
}

#[derive(Default, Deserialize)]
pub struct WireUrls {
	pub spotify: Option<SmolStr>,
}

/// `PlaylistOwnerObject`.
#[derive(Deserialize)]
pub struct WireOwner {
	pub id: Option<SmolStr>,
	pub display_name: Option<String>,
}

#[derive(Deserialize)]
pub struct WireTotal {
	pub total: Option<u64>,
}

/// `PlaylistTrackObject`.
#[derive(Deserialize)]
pub struct WirePlaylistItem {
	/// `null` in "some very old playlists".
	pub added_at: Option<SmolStr>,
	pub item: Option<WireItem>,
}

/// `SavedTrackObject` and those like it.
#[derive(Deserialize)]
pub struct WireSaved {
	pub added_at: Option<SmolStr>,
	#[serde(
		alias = "track",
		alias = "album",
		alias = "episode",
		alias = "show"
	)]
	pub saved: WireItem,
}

/// `PlayHistoryObject`.
#[derive(Deserialize)]
pub struct WirePlay {
	pub track: WireItem,
	pub played_at: SmolStr,
	pub context: Option<WireContext>,
}

/// `ContextObject`.
#[derive(Deserialize)]
pub struct WireContext {
	pub uri: SmolStr,
}

/// `CurrentlyPlayingContextObject`.
#[derive(Deserialize)]
pub struct WirePlaying {
	pub device: Option<WireDevice>,
	pub is_playing: bool,
	pub item: Option<WireItem>,
	/// `track`, `episode`, `ad` or `unknown`.
	pub currently_playing_type: Option<SmolStr>,
	pub progress_ms: Option<u64>,
	pub context: Option<WireContext>,
	#[serde(default)]
	pub shuffle_state: bool,
	/// `off`, `track` or `context`.
	pub repeat_state: Option<SmolStr>,
}

#[derive(Deserialize)]
pub struct WireDevices {
	pub devices: Vec<WireDevice>,
}

/// `DeviceObject`.
#[derive(Deserialize)]
pub struct WireDevice {
	pub id: Option<SmolStr>,
	pub name: String,
	pub r#type: SmolStr,
	pub is_active: bool,
	#[serde(default)]
	pub is_restricted: bool,
	pub volume_percent: Option<u8>,
	#[serde(default)]
	pub supports_volume: bool,
}

/// `QueueObject`.
#[derive(Deserialize)]
pub struct WireQueue {
	pub currently_playing: Option<WireItem>,
	pub queue: Vec<Option<WireItem>>,
}

/// `PlaylistSnapshotId`.
#[derive(Deserialize)]
pub struct WireSnapshot {
	pub snapshot_id: SmolStr,
}

#[cfg(test)]
mod test {
	use super::*;

	/// A file of the user's own by
	/// [Playlists](https://developer.spotify.com/personal/documentation/web-api/concepts/playlists),
	/// and an item that is gone.
	#[beet::test]
	fn reads_what_has_no_id() {
		let page = serde_json::from_str::<WirePage<WirePlaylistItem>>(
			r#"{"items": [
				{"added_at": null, "is_local": true, "item": {
					"type": "track", "uri": "spotify:local:Ann:Songs:One:120",
					"id": null, "href": null, "name": "One", "is_local": true,
					"duration_ms": 120000, "external_urls": {},
					"artists": [{"name": "Ann", "id": null, "uri": null}],
					"album": {"name": "Songs", "uri": null, "images": []}
				}},
				{"added_at": "2026-11-30T14:05:00Z", "item": null},
				null
			], "next": null, "offset": 0, "total": 3}"#,
		)
		.unwrap();
		page.items.len().xpect_eq(3);
		let item = page.items.into_iter().next().unwrap().unwrap().item;
		SpotifyItem::from(item.unwrap()).by.xpect_eq(vec!["Ann"]);
	}
}
