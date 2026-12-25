//! [`SpotifyUri`], what names a thing in Spotify.
use beet::prelude::*;

/// What names a thing in Spotify, ie `spotify:track:6rqhFgbbKwnb9MLmUQDhG6`, by
/// [Spotify URIs and IDs](https://developer.spotify.com/personal/documentation/web-api/concepts/spotify-uris-ids).
///
/// ```
/// # use beet::prelude::*;
/// # use beet_adapters_spotify::prelude::*;
/// let url = "https://open.spotify.com/track/6rqhFgbbKwnb9MLmUQDhG6?si=12";
/// SpotifyUri::parse(url)
/// 	.unwrap()
/// 	.as_str()
/// 	.xpect_eq("spotify:track:6rqhFgbbKwnb9MLmUQDhG6");
/// ```
#[derive(
	Debug,
	Clone,
	PartialEq,
	Eq,
	Hash,
	Reflect,
	Serialize,
	Deserialize,
	StringPrimitive,
)]
#[serde(try_from = "SmolStr", into = "SmolStr")]
pub struct SpotifyUri(SmolStr);

impl SpotifyUri {
	const URL: &'static str = "https://open.spotify.com/";

	/// A uri, or the address a thing is shared by.
	///
	/// # Errors
	/// Errors where it is neither. One of a kind that is not known here is
	/// kept, and refused where a kind is asked for.
	pub fn parse(text: &str) -> Result<Self> {
		// 1. an address as the uri it stands for
		let uri = match text.strip_prefix(Self::URL) {
			Some(path) => {
				let path = path.split(['?', '#']).next().unwrap_or_default();
				SmolStr::from(format!("spotify:{}", path.replace('/', ":")))
			}
			None => text.into(),
		};
		// 2. a kind and what names one of it
		let is_uri = uri
			.strip_prefix("spotify:")
			.and_then(|rest| rest.split_once(':'))
			.is_some_and(|(kind, rest)| !kind.is_empty() && !rest.is_empty());
		if !is_uri {
			bevybail!(
				"`{text}` is no Spotify uri, ie `spotify:track:<id>`, nor the \
				 address a thing in Spotify is shared by"
			);
		}
		Self(uri).xok()
	}

	/// What it names, `None` for a file of the user's own and for a kind that
	/// is not known here.
	pub fn kind(&self) -> Option<SpotifyKind> {
		SpotifyKind::parse(self.0.split(':').nth(1)?).ok()
	}

	/// Its kind and id, for a request about one of `kinds`.
	///
	/// # Errors
	/// Errors where it is of none of them, or its id is not base 62.
	pub(crate) fn among(
		&self,
		kinds: &[SpotifyKind],
	) -> Result<(SpotifyKind, &str)> {
		let id = self.0.splitn(3, ':').nth(2).unwrap_or_default();
		let is_id = !id.is_empty()
			&& id.bytes().all(|byte| byte.is_ascii_alphanumeric());
		match self.kind().filter(|kind| kinds.contains(kind) && is_id) {
			Some(kind) => (kind, id).xok(),
			None => bevybail!(
				"`{self}` is not one of what this takes: {}",
				kinds
					.iter()
					.map(ToString::to_string)
					.collect::<Vec<_>>()
					.join(", ")
			),
		}
	}
}

/// What a thing in Spotify is.
#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, Reflect, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum SpotifyKind {
	Track,
	Album,
	Artist,
	Playlist,
	Show,
	Episode,
	Audiobook,
	Chapter,
	/// A kind read from Spotify that is not known here, which no request is
	/// about.
	Unknown,
}

impl SpotifyKind {
	pub(crate) const ALL: [Self; 8] = [
		Self::Track,
		Self::Album,
		Self::Artist,
		Self::Playlist,
		Self::Show,
		Self::Episode,
		Self::Audiobook,
		Self::Chapter,
	];

	pub fn as_str(&self) -> &'static str {
		match self {
			Self::Track => "track",
			Self::Album => "album",
			Self::Artist => "artist",
			Self::Playlist => "playlist",
			Self::Show => "show",
			Self::Episode => "episode",
			Self::Audiobook => "audiobook",
			Self::Chapter => "chapter",
			Self::Unknown => "unknown",
		}
	}

	/// The word an address has for several of it, ie `tracks`.
	pub(crate) fn plural(&self) -> SmolStr { format!("{self}s").into() }

	/// # Errors
	/// Errors where `kind` is none, listing those there are.
	pub fn parse(kind: &str) -> Result<Self> { Self::one_of(kind, &Self::ALL) }

	/// The one of `kinds` that `kind` names.
	pub(crate) fn one_of(kind: &str, kinds: &[Self]) -> Result<Self> {
		kinds
			.iter()
			.copied()
			.find(|known| known.as_str() == kind)
			.ok_or_else(|| {
				bevyhow!(
					"`{kind}` is none of {}",
					kinds
						.iter()
						.map(|kind| format!("`{kind}`"))
						.collect::<Vec<_>>()
						.join(", ")
				)
			})
	}
}

impl core::fmt::Display for SpotifyKind {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		f.write_str(self.as_str())
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn takes_what_names_a_thing() {
		let kinds = [SpotifyKind::Track];
		let uri = SpotifyUri::parse("spotify:track:4iV5W9uYEdYUVa79Axb7Rh");
		uri.unwrap()
			.among(&kinds)
			.unwrap()
			.xpect_eq((SpotifyKind::Track, "4iV5W9uYEdYUVa79Axb7Rh"));
		// known, and not one a request can be about
		for other in [
			"spotify:album:4iV5W9uYEdYUVa79Axb7Rh",
			"spotify:local:Ann:Songs:One:120",
			"spotify:track:../me",
			"spotify:collection:tracks",
		] {
			SpotifyUri::parse(other).unwrap().among(&kinds).xpect_err();
		}
		for wrong in ["", "track", "spotify:track:", "https://example.com/a/b"]
		{
			SpotifyUri::parse(wrong).xpect_err();
		}
	}
}
