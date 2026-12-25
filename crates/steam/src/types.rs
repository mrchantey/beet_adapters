//! What Steam answers, an object that holds one named object with the result.
//!
//! The fields are as Valve's
//! [wiki](https://developer.valvesoftware.com/wiki/Steam_Web_API) lists them.
//! Neither it nor the
//! [reference](https://partner.steamgames.com/doc/webapi) names the outer
//! object of most, so those are as published clients have them:
//! [`steamapi`](https://www.npmjs.com/package/steamapi),
//! [`steam-webapi-ts`](https://www.npmjs.com/package/@j4ckofalltrades/steam-webapi-ts)
//! and [`steam-rs`](https://crates.io/crates/steam-rs).
use crate::prelude::*;
use beet::prelude::*;
use serde::Deserializer;
use serde_json::Value as Json;

/// By `response`, which is a client's word but for [`WirePlayers`].
#[derive(Debug, Deserialize)]
pub(crate) struct WireAnswer<T> {
	pub response: T,
}

/// Of `GetOwnedGames` and `GetRecentlyPlayedGames`. It is assumed that both a
/// count and the games are missing where they are hidden, and the games alone
/// where there are none.
#[derive(Debug, Deserialize)]
pub(crate) struct WireGames {
	#[serde(alias = "total_count")]
	pub game_count: Option<u32>,
	pub games: Option<Vec<WireGame>>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct WireGame {
	pub appid: u32,
	pub name: Option<String>,
	#[serde(default)]
	pub playtime_forever: u64,
	/// Missing for one not played lately.
	#[serde(default)]
	pub playtime_2weeks: u64,
	/// A hash.
	pub img_icon_url: Option<String>,
	/// A client's word, unix seconds.
	pub rtime_last_played: Option<i64>,
}

/// Of `GetPlayerAchievements`, `playerstats` and all of it but the rows being a
/// client's word.
#[derive(Debug, Deserialize)]
pub(crate) struct WireAchievementsAnswer {
	pub playerstats: WireAchievements,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireAchievements {
	pub success: bool,
	/// Why not, which one client reads as `error` and another as `message`.
	pub error: Option<String>,
	pub message: Option<String>,
	pub game_name: Option<String>,
	pub achievements: Option<Vec<WireAchievement>>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct WireAchievement {
	pub apiname: String,
	/// 1 where it is unlocked.
	pub achieved: u8,
	/// Unix seconds, 0 where there is none.
	#[serde(default)]
	pub unlocktime: i64,
	pub name: Option<String>,
	pub description: Option<String>,
}

/// Of `GetFriendList`, whose outer names are a client's word.
#[derive(Debug, Deserialize)]
pub(crate) struct WireFriendsAnswer {
	/// Missing where there are none to tell, which published clients say of a
	/// hidden list and of an empty one.
	pub friendslist: Option<WireFriends>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct WireFriends {
	#[serde(default)]
	pub friends: Vec<WireFriend>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct WireFriend {
	#[serde(deserialize_with = "text")]
	pub steamid: SmolStr,
	#[serde(default)]
	pub friend_since: i64,
}

/// By the example of
/// [`GetPlayerSummaries`](https://partner.steamgames.com/doc/webapi/ISteamUser#GetPlayerSummaries).
#[derive(Debug, Deserialize)]
pub(crate) struct WirePlayers {
	pub players: Vec<WirePlayer>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct WirePlayer {
	#[serde(deserialize_with = "text")]
	pub steamid: SmolStr,
	pub personaname: String,
	pub profileurl: Option<String>,
	pub avatarfull: Option<String>,
	/// 3 where it is visible to whoever asks, 1 where it is not.
	#[serde(default)]
	pub communityvisibilitystate: u8,
	pub personastate: Option<u8>,
	pub lastlogoff: Option<i64>,
	/// This and those after it are a client's word.
	pub realname: Option<String>,
	pub timecreated: Option<i64>,
	pub loccountrycode: Option<SmolStr>,
	#[serde(default, deserialize_with = "text")]
	pub gameid: SmolStr,
	pub gameextrainfo: Option<String>,
}

/// Of `ResolveVanityURL`, all of it a client's word.
#[derive(Debug, Deserialize)]
pub(crate) struct WireResolved {
	/// 1 where somebody has the name, 42 where nobody does.
	pub success: u32,
	#[serde(default, deserialize_with = "text")]
	pub steamid: SmolStr,
}

/// By the example of
/// [`GetNewsForApp`](https://partner.steamgames.com/doc/webapi_overview/responses).
#[derive(Debug, Deserialize)]
pub(crate) struct WireNewsAnswer {
	pub appnews: WireNews,
}

#[derive(Debug, Deserialize)]
pub(crate) struct WireNews {
	#[serde(default)]
	pub newsitems: Vec<WirePost>,
	/// More than it holds, where there is more.
	pub count: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct WirePost {
	#[serde(deserialize_with = "text")]
	pub gid: SmolStr,
	pub title: String,
	pub url: Option<String>,
	pub author: Option<String>,
	#[serde(default)]
	pub contents: String,
	#[serde(default)]
	pub feedlabel: String,
	/// Unix seconds.
	pub date: i64,
	pub appid: u32,
}

/// A long number, which is written as text and is read either way.
fn text<'de, D: Deserializer<'de>>(
	deserializer: D,
) -> std::result::Result<SmolStr, D::Error> {
	match Json::deserialize(deserializer)? {
		Json::String(text) => text.into(),
		Json::Null => SmolStr::default(),
		value => value.to_string().into(),
	}
	.xmap(Ok)
}

/// Seconds that are 0 where there is no such time.
fn time(secs: i64) -> Option<Timestamp> {
	(secs > 0).then(|| Timestamp::from_secs(secs))
}

/// What is written, of a text Steam may leave empty.
fn written(text: Option<String>) -> Option<String> {
	text.filter(|text| !text.trim().is_empty())
}

fn url(text: Option<String>) -> Option<Url> {
	written(text).and_then(|text| Url::parse(text).ok())
}

impl WireGame {
	pub fn read(self) -> SteamGame {
		// by the wiki, "GetOwnedGames"
		let icon = written(self.img_icon_url).map(|hash| {
			format!(
				"https://media.steampowered.com/steamcommunity/public/images/apps/{}/{hash}.jpg",
				self.appid
			)
		});
		SteamGame {
			id: self.appid,
			name: written(self.name),
			minutes: self.playtime_forever,
			recent_minutes: self.playtime_2weeks,
			last_played: self.rtime_last_played.and_then(time),
			icon: url(icon),
		}
	}
}

impl WireAchievements {
	/// Why there are none to read, `None` where there are.
	pub fn reason(&self) -> Option<String> {
		(!self.success).then(|| {
			written(self.error.clone())
				.or_else(|| written(self.message.clone()))
				.unwrap_or_else(|| "Steam did not say why not".into())
		})
	}

	pub fn read(self, game: u32) -> SteamAchievements {
		let mut achievements = self
			.achievements
			.unwrap_or_default()
			.into_iter()
			.map(|row| SteamAchievement {
				id: row.apiname,
				name: written(row.name),
				description: written(row.description),
				is_unlocked: row.achieved != 0,
				unlocked: time(row.unlocktime).filter(|_| row.achieved != 0),
			})
			.collect::<Vec<_>>();
		achievements.sort_by_key(|row| {
			core::cmp::Reverse((row.is_unlocked, row.unlocked))
		});
		SteamAchievements {
			game,
			name: written(self.game_name),
			unlocked: achievements.iter().filter(|row| row.is_unlocked).count()
				as u32,
			total: achievements.len() as u32,
			achievements,
		}
	}
}

impl WirePlayer {
	/// Three, by the wiki, "communityvisibilitystate".
	const VISIBLE: u8 = 3;

	pub fn read(self) -> SteamProfile {
		let is_visible = self.communityvisibilitystate == Self::VISIBLE;
		// published clients say a hidden profile is answered as offline,
		// whatever is so, and name the states
		let state =
			self.personastate
				.filter(|_| is_visible)
				.map(|state| match state {
					0 => "offline".into(),
					1 => "online".into(),
					2 => "busy".into(),
					3 => "away".into(),
					4 => "snooze".into(),
					5 => "looking to trade".into(),
					6 => "looking to play".into(),
					other => SmolStr::from(other.to_string()),
				});
		let playing = (!self.gameid.is_empty()).then(|| SteamPlaying {
			id: self.gameid,
			name: written(self.gameextrainfo),
		});
		SteamProfile {
			id: self.steamid,
			name: self.personaname,
			url: url(self.profileurl),
			avatar: url(self.avatarfull),
			is_visible,
			state,
			playing,
			last_online: self.lastlogoff.and_then(time),
			real_name: written(self.realname),
			country: self.loccountrycode,
			created: self.timecreated.and_then(time),
		}
	}
}

impl WirePost {
	pub fn read(self) -> SteamPost {
		SteamPost {
			id: self.gid,
			game: self.appid,
			title: self.title.trim().into(),
			url: url(self.url),
			author: written(self.author),
			text: self.contents,
			feed: self.feedlabel,
			posted: Timestamp::from_secs(self.date),
		}
	}
}

impl WireFriend {
	/// Taking who they are from `profiles`.
	pub fn read(
		self,
		profiles: &mut HashMap<SmolStr, SteamProfile>,
	) -> SteamFriend {
		SteamFriend {
			since: time(self.friend_since),
			profile: profiles.remove(&self.steamid),
			id: self.steamid,
		}
	}
}
