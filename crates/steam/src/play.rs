//! What a person plays on Steam, as its verbs answer it.
use beet::prelude::*;

/// Games somebody has or played.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct SteamLibrary {
	/// How many there are, [`games`](Self::games) being those asked for.
	pub total: u32,
	pub games: Vec<SteamGame>,
}

impl SteamLibrary {
	/// Those with `search` in their name, in any case, no more than `limit`.
	pub(crate) fn find(
		mut self,
		search: Option<&str>,
		limit: Option<usize>,
	) -> Self {
		if let Some(search) = search.map(str::to_lowercase) {
			self.games.retain(|game| {
				game.name
					.as_ref()
					.is_some_and(|name| name.to_lowercase().contains(&search))
			});
		}
		self.games.truncate(limit.unwrap_or(usize::MAX));
		self
	}
}

/// A game as somebody played it.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct SteamGame {
	/// The number Steam knows the game by.
	pub id: u32,
	pub name: Option<String>,
	/// Played in all, as counted since early 2009.
	pub minutes: u64,
	/// Played in the last two weeks.
	pub recent_minutes: u64,
	/// `None` for one never played, or where Steam does not say.
	pub last_played: Option<Timestamp>,
	pub icon: Option<Url>,
}

/// How far somebody is in a game.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct SteamAchievements {
	/// The game's number.
	pub game: u32,
	pub name: Option<String>,
	/// How many are unlocked, of [`total`](Self::total).
	pub unlocked: u32,
	pub total: u32,
	/// The last unlocked first, then those still locked.
	pub achievements: Vec<SteamAchievement>,
}

#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct SteamAchievement {
	/// As the game itself names it, ie `ACH_WIN_ONE_GAME`.
	pub id: String,
	pub name: Option<String>,
	pub description: Option<String>,
	pub is_unlocked: bool,
	/// `None` while it is locked, or where Steam kept no time.
	pub unlocked: Option<Timestamp>,
}

/// Something posted about a game, by its makers or by the press.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct SteamPost {
	pub id: SmolStr,
	/// The game's number.
	pub game: u32,
	pub title: String,
	pub url: Option<Url>,
	pub author: Option<String>,
	/// As its feed wrote it, HTML for one, or a blurb of it where less was
	/// asked for.
	pub text: String,
	/// Where it was posted, ie `TF2 Blog`.
	pub feed: String,
	pub posted: Timestamp,
}
