//! [`SpotifyItem`], a thing in Spotify as the verbs answer it.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;

/// A track, an episode, or what holds some.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpotifyItem {
	/// What every other verb names it by.
	pub uri: SpotifyUri,
	pub kind: SpotifyKind,
	/// Empty where Spotify gives none, ie an album taken down.
	pub name: String,
	/// Its artists, else its authors, publisher or owner.
	pub by: Vec<String>,
	/// The album or show it is of.
	pub part_of: Option<SpotifySource>,
	pub length_ms: Option<u64>,
	/// To the day, the month or the year.
	pub released: Option<PrecisionDate>,
	/// Whether the user's country has it, `None` where Spotify does not say.
	pub is_playable: Option<bool>,
	/// Where it opens in Spotify, `None` for a file of the user's own.
	pub url: Option<Url>,
}

/// The album or show an item is of.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpotifySource {
	/// `None` for that of a file of the user's own.
	pub uri: Option<SpotifyUri>,
	pub name: String,
}

impl From<WireItem> for SpotifyItem {
	fn from(item: WireItem) -> Self {
		let mut by = item
			.artists
			.into_iter()
			.chain(item.authors)
			.filter_map(|name| name.name)
			.collect::<Vec<_>>();
		if by.is_empty() {
			let owner = item.owner.and_then(|owner| owner.display_name);
			by.extend(item.publisher.or(owner));
		}
		Self {
			uri: item.uri,
			kind: item.r#type,
			name: item.name.unwrap_or_default(),
			by,
			part_of: item.album.or(item.show).map(|source| SpotifySource {
				uri: source.uri,
				name: source.name.unwrap_or_default(),
			}),
			length_ms: item.duration_ms,
			released: item
				.release_date
				.and_then(|date| PrecisionDate::parse(&date).ok()),
			is_playable: item.is_playable,
			url: item
				.external_urls
				.spotify
				.and_then(|url| Url::parse(url.as_str()).ok()),
		}
	}
}

impl SpotifyItem {
	/// The time Spotify writes as `text`, ie `2026-11-30T14:05:00Z`.
	pub(crate) fn time(text: &str) -> Result<Timestamp> {
		Timestamp::parse_rfc3339(text)
			.ok_or_else(|| bevyhow!("Spotify gives a time that is not one"))
	}
}
