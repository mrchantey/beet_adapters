//! The plugin registering this crate's tags and routes, so an entry resolves
//! them by tag.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// This crate's types, registered so an entry resolves them by tag.
#[derive(Default)]
pub struct SpotifyPlugin;

impl Plugin for SpotifyPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<SpotifyAccount>()
			.register_type::<Spotify>()
			.register_type::<SpotifySearch>()
			.register_type::<SpotifyGetItem>()
			.register_type::<SpotifyContents>()
			.register_type::<SpotifyLibrary>()
			.register_type::<SpotifyIsSaved>()
			.register_type::<SpotifySave>()
			.register_type::<SpotifyUnsave>()
			.register_type::<SpotifyHistory>()
			.register_type::<SpotifyTop>()
			.register_type::<SpotifyNowPlaying>()
			.register_type::<SpotifyDevices>()
			.register_type::<SpotifyGetQueue>()
			.register_type::<SpotifyPlay>()
			.register_type::<SpotifyPause>()
			.register_type::<SpotifyNext>()
			.register_type::<SpotifyPrevious>()
			.register_type::<SpotifySeek>()
			.register_type::<SpotifyVolume>()
			.register_type::<SpotifyShuffle>()
			.register_type::<SpotifySetRepeat>()
			.register_type::<SpotifyEnqueue>()
			.register_type::<SpotifyTransfer>()
			.register_type::<SpotifyPlaylists>()
			.register_type::<SpotifyGetPlaylist>()
			.register_type::<SpotifyCreatePlaylist>()
			.register_type::<SpotifyUpdatePlaylist>()
			.register_type::<SpotifyAddToPlaylist>()
			.register_type::<SpotifyRemoveFromPlaylist>()
			.register_type::<SpotifyMoveInPlaylist>();
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Every tag and prop of an example resolves.
	#[beet::test]
	fn examples_load() {
		for example in [
			include_str!("../examples/player.bsx"),
			include_str!("../examples/playlists.bsx"),
		] {
			let mut app = App::new();
			app.add_plugins((BeetPlugins, SpotifyPlugin));
			BsxParser::spawn_checked(app.world_mut(), example).unwrap();
		}
	}
}
