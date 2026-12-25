//! [`Spotify`], the tag.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// What a [`SpotifyAccount`] is hearing, has saved and keeps in playlists, each
/// a verb of Spotify's own.
///
/// ```bsx
/// <Spotify account=$entity:home
/// 	verbs=["spotify", "spotify/play", "spotify/pause"] watch=["history"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Spotify>)]
pub struct Spotify {
	#[entities]
	pub account: Entity,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `history` for each track the user hears.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to ask what was heard, five minutes by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl ProductTag for Spotify {
	const ID: &'static str = "spotify";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }

	/// The [scopes](https://developer.spotify.com/personal/documentation/web-api/concepts/scopes)
	/// each request lists. A search and most of what there is to read of the
	/// catalog need none.
	fn scopes() -> Vec<ScopeNeed> {
		const STATE: &str = "user-read-playback-state";
		const CONTROL: &str = "user-modify-playback-state";
		const HEARD: &str = "user-read-recently-played";
		const LISTS: &str = "playlist-read-private";
		// which one is needed goes by whether the playlist is public
		const EDIT: &str = "playlist-modify-public playlist-modify-private";
		const EDIT_READ: &str = "playlist-modify-public \
			playlist-modify-private playlist-read-private";
		const KEEP: &str =
			"user-library-modify user-follow-modify playlist-modify-public";
		[
			("spotify/playing", STATE),
			("spotify/devices", STATE),
			("spotify/queue", STATE),
			("spotify/play", CONTROL),
			("spotify/pause", CONTROL),
			("spotify/next", CONTROL),
			("spotify/previous", CONTROL),
			("spotify/seek", CONTROL),
			("spotify/volume", CONTROL),
			("spotify/shuffle", CONTROL),
			("spotify/repeat", CONTROL),
			("spotify/enqueue", CONTROL),
			("spotify/transfer", CONTROL),
			("spotify/contents", LISTS),
			("spotify/library", "user-library-read user-follow-read"),
			(
				"spotify/is-saved",
				"user-library-read user-follow-read playlist-read-private",
			),
			("spotify/save", KEEP),
			("spotify/unsave", KEEP),
			("spotify/history", HEARD),
			("spotify/top", "user-top-read"),
			// without the second those shared to be edited are left out
			(
				"spotify/playlists",
				"playlist-read-private playlist-read-collaborative",
			),
			("spotify/create-playlist", EDIT),
			// each names the playlist before it is asked for
			("spotify/update-playlist", EDIT_READ),
			("spotify/add-to-playlist", EDIT_READ),
			("spotify/remove-from-playlist", EDIT_READ),
			("spotify/move-in-playlist", EDIT_READ),
			("watch/history", HEARD),
		]
		.into_iter()
		.map(|(used_by, scopes)| ScopeNeed {
			used_by,
			any_of: vec![ScopeSet::parse(scopes)],
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		mount.vendor::<SpotifyAccount>()?;
		// 1. the one client everything here is asked through, held to no pace
		// since Spotify publishes none
		let client = SpotifyClient {
			api: mount.api(
				Url::parse(SpotifyAccount::BASE)?,
				Audience::Account,
				SpotifyReader,
			)?,
			account: mount.account()?.clone(),
		};
		mount.own(client.clone());

		// 2. what there is, and what the user has of it
		mount.verb(Verb::read::<SpotifySearch>("spotify/search"));
		mount.verb(Verb::read::<SpotifyGetItem>("spotify/item"));
		mount.verb(Verb::read::<SpotifyContents>("spotify/contents"));
		mount.verb(Verb::read::<SpotifyLibrary>("spotify/library"));
		mount.verb(Verb::read::<SpotifyIsSaved>("spotify/is-saved"));
		mount.verb(Verb::read::<SpotifyHistory>("spotify/history"));
		mount.verb(Verb::read::<SpotifyTop>("spotify/top"));
		mount.verb(Verb::write::<SpotifySave>("spotify/save"));
		mount.verb(Verb::write::<SpotifyUnsave>("spotify/unsave"));

		// 3. what they are hearing
		mount.verb(Verb::read::<SpotifyNowPlaying>("spotify/playing"));
		mount.verb(Verb::read::<SpotifyDevices>("spotify/devices"));
		mount.verb(Verb::read::<SpotifyGetQueue>("spotify/queue"));
		mount.verb(Verb::write::<SpotifyPlay>("spotify/play"));
		mount.verb(Verb::write::<SpotifyPause>("spotify/pause"));
		mount.verb(Verb::write::<SpotifyNext>("spotify/next"));
		mount.verb(Verb::write::<SpotifyPrevious>("spotify/previous"));
		mount.verb(Verb::write::<SpotifySeek>("spotify/seek"));
		mount.verb(Verb::write::<SpotifyVolume>("spotify/volume"));
		mount.verb(Verb::write::<SpotifyShuffle>("spotify/shuffle"));
		mount.verb(Verb::write::<SpotifySetRepeat>("spotify/repeat"));
		mount.verb(Verb::write::<SpotifyEnqueue>("spotify/enqueue"));
		mount.verb(Verb::write::<SpotifyTransfer>("spotify/transfer"));

		// 4. their playlists, which others may follow
		mount.verb(Verb::read::<SpotifyPlaylists>("spotify/playlists"));
		mount.verb(Verb::read::<SpotifyGetPlaylist>("spotify/playlist"));
		mount.verb(
			Verb::shared::<SpotifyCreatePlaylist>("spotify/create-playlist")
				.shows(SpotifyClient::describe_create),
		);
		mount.verb(
			Verb::shared::<SpotifyUpdatePlaylist>("spotify/update-playlist")
				.shows(SpotifyClient::describe_change),
		);
		mount.verb(
			Verb::shared::<SpotifyAddToPlaylist>("spotify/add-to-playlist")
				.shows(SpotifyClient::describe_change),
		);
		mount.verb(
			Verb::shared::<SpotifyRemoveFromPlaylist>(
				"spotify/remove-from-playlist",
			)
			.shows(SpotifyClient::describe_change),
		);
		mount.verb(
			Verb::shared::<SpotifyMoveInPlaylist>("spotify/move-in-playlist")
				.shows(SpotifyClient::describe_change),
		);

		// 5. what they hear, as they hear it
		mount.feed(client.heard());
		OK
	}
}
