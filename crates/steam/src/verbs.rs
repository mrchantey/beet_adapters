//! What can be asked of Steam.
use crate::client::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The games somebody has, with how long each was played, the most played
/// first.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SteamGames(
	/// Whose, by their Steam id or the name in the address of their profile. The
	/// account's own where left out.
	#[param]
	person: Option<SmolStr>,
	/// Words a game's name must have, in any case.
	#[param]
	search: Option<String>,
	/// How many to answer at most.
	#[param]
	limit: Option<usize>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let library = ProductMount::own_of::<SteamClient>(&cx.caller)
		.await?
		.games(person.as_deref())
		.await?
		.find(search.as_deref(), limit);
	MediaBytes::serialize(MediaType::Json, &library)
}

/// What somebody played in the last two weeks, the most played first.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SteamRecentGames(
	/// Whose, by their Steam id or the name in the address of their profile. The
	/// account's own where left out.
	#[param]
	person: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let library = ProductMount::own_of::<SteamClient>(&cx.caller)
		.await?
		.recent(person.as_deref())
		.await?;
	MediaBytes::serialize(MediaType::Json, &library)
}

/// The achievements of a game, and which of them somebody unlocked, the last
/// first.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SteamReadAchievements(
	/// The game's number, as `steam/games` tells it.
	#[param(path)]
	game: u32,
	/// Whose, by their Steam id or the name in the address of their profile. The
	/// account's own where left out.
	#[param]
	person: Option<SmolStr>,
	/// The language of their names, `english` by default.
	#[param]
	language: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let achievements = ProductMount::own_of::<SteamClient>(&cx.caller)
		.await?
		.achievements(
			game,
			person.as_deref(),
			language.as_deref().unwrap_or("english"),
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &achievements)
}

/// The friends of somebody, by name, and what each is playing now.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SteamFriends(
	/// Whose, by their Steam id or the name in the address of their profile. The
	/// account's own where left out.
	#[param]
	person: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let friends = ProductMount::own_of::<SteamClient>(&cx.caller)
		.await?
		.friends(person.as_deref())
		.await?;
	MediaBytes::serialize(MediaType::Json, &friends)
}

/// Somebody's profile, whether they are online and what they are playing.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SteamReadProfile(
	/// Whose, by their Steam id or the name in the address of their profile. The
	/// account's own where left out.
	#[param]
	person: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let profile = ProductMount::own_of::<SteamClient>(&cx.caller)
		.await?
		.profile(person.as_deref())
		.await?;
	MediaBytes::serialize(MediaType::Json, &profile)
}

/// What was posted about a game, by its makers or by the press, the latest
/// first, twenty at a time.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SteamNews(
	/// The game's number, as `steam/games` tells it.
	#[param(path)]
	game: u32,
	/// The most characters of each text, a longer one being cut down to a
	/// blurb. The whole where left out.
	#[param]
	length: Option<u32>,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let posts = ProductMount::own_of::<SteamClient>(&cx.caller)
		.await?
		.news(game, length, page.map(PageCursor::new).as_ref())
		.await?;
	MediaBytes::serialize(MediaType::Json, &posts)
}
