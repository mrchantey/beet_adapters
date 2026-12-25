//! Who is on Steam, as its verbs answer it.
use beet::prelude::*;

/// A person's profile, with what of it the key's owner may see.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct SteamProfile {
	/// The 17 digits of a Steam id.
	pub id: SmolStr,
	/// The name they go by, which they change as they like.
	pub name: String,
	pub url: Option<Url>,
	pub avatar: Option<Url>,
	/// When they were last online, `None` where Steam does not say.
	pub last_online: Option<Timestamp>,
	/// Whether the profile is visible to the key's owner. What follows is
	/// `None` where it is not.
	pub is_visible: bool,
	/// `offline`, `online`, `busy`, `away`, `snooze`, `looking to trade` or
	/// `looking to play`.
	pub state: Option<SmolStr>,
	pub playing: Option<SteamPlaying>,
	pub real_name: Option<String>,
	/// Two letters, ie `AU`.
	pub country: Option<SmolStr>,
	pub created: Option<Timestamp>,
}

/// The game somebody is in now.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct SteamPlaying {
	/// The game's number, or a longer one for what is not of Steam's store.
	pub id: SmolStr,
	pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct SteamFriend {
	/// The 17 digits of a Steam id.
	pub id: SmolStr,
	pub since: Option<Timestamp>,
	/// `None` where Steam told nothing of them.
	pub profile: Option<SteamProfile>,
}
