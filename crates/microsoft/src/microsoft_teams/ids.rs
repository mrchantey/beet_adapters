//! [`TeamsPlace`], where something is said and what it is called there.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Where something is said: a chat, a channel, or beneath a post of a channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum TeamsPlace {
	Chat(SmolStr),
	Channel {
		team: SmolStr,
		channel: SmolStr,
		/// The post it is beneath.
		beneath: Option<SmolStr>,
	},
}

impl TeamsPlace {
	/// The place `thread` names, as [`thread`](Self::thread) wrote it.
	pub fn parse(thread: &VendorThreadId) -> Result<Self> {
		match thread.parts().as_slice() {
			[chat] => Self::Chat(chat.clone()),
			[team, channel] => Self::Channel {
				team: team.clone(),
				channel: channel.clone(),
				beneath: None,
			},
			[team, channel, post] => Self::Channel {
				team: team.clone(),
				channel: channel.clone(),
				beneath: Some(post.clone()),
			},
			_ => bevybail!(
				"`{thread}` is no thread of Teams: a chat is its id, and a \
				 channel its team's id and its own, as `vendor-threads/list` \
				 has them"
			),
		}
		.xok()
	}

	pub fn thread(&self) -> Result<VendorThreadId> {
		match self {
			Self::Chat(chat) => VendorThreadId::from_parts(&[chat]),
			Self::Channel {
				team,
				channel,
				beneath: None,
			} => VendorThreadId::from_parts(&[team, channel]),
			Self::Channel {
				team,
				channel,
				beneath: Some(post),
			} => VendorThreadId::from_parts(&[team, channel, post]),
		}
	}

	/// The place beneath `post` of this channel.
	pub fn below(&self, post: &str) -> Option<Self> {
		match self {
			Self::Chat(_) => None,
			Self::Channel { team, channel, .. } => Self::Channel {
				team: team.clone(),
				channel: channel.clone(),
				beneath: Some(post.into()),
			}
			.xsome(),
		}
	}

	/// The chat, or the channel however deep in it this is.
	pub fn base(&self) -> Url {
		match self {
			Self::Chat(chat) => Url::coerce("chats").push(chat.clone()),
			Self::Channel { team, channel, .. } => Url::coerce("teams")
				.push(team.clone())
				.push("channels")
				.push(channel.clone()),
		}
	}

	/// What is said here is listed there and sent there.
	pub fn messages(&self) -> Url {
		let messages = self.base().push("messages");
		match self {
			Self::Channel {
				beneath: Some(post),
				..
			} => messages.push(post.clone()).push("replies"),
			_ => messages,
		}
	}

	/// The path of `post`: in a channel an answer beneath one of its posts
	/// goes by both ids, and beneath a post that post is the first said.
	pub fn message(&self, post: &VendorPostId) -> Url {
		let messages = self.base().push("messages");
		let (parent, id) = match self {
			Self::Channel {
				beneath: Some(parent),
				..
			} => (Some(parent.as_str()), post.as_str()),
			Self::Channel { beneath: None, .. } => post
				.as_str()
				.split_once(':')
				.map_or((None, post.as_str()), |(parent, id)| {
					(Some(parent), id)
				}),
			Self::Chat(_) => (None, post.as_str()),
		};
		match parent.filter(|parent| *parent != id) {
			Some(parent) => messages.push(parent).push("replies").push(id),
			None => messages.push(id),
		}
	}
}

/// What a person and a post are called.
pub(super) struct TeamsIds;

impl TeamsIds {
	pub fn actor(id: &str) -> Result<ActorId> {
		VendorActor::id(MicrosoftTeams::ID, id)
	}

	pub fn user(actor: &ActorId) -> Result<SmolStr> {
		VendorActor::vendor_id(MicrosoftTeams::ID, actor)
	}

	pub fn post(id: &str) -> Result<VendorPostId> { VendorPostId::parse(id) }
}

#[cfg(test)]
mod test {
	use super::*;

	const TEAM: &str = "fbe2bf47-16c8-47cf-b4a5-4b9b187c508b";
	const CHANNEL: &str = "19:4a95f7d8db4c4e7fae857bcebe0623e6@thread.tacv2";

	fn channel(beneath: Option<&str>) -> TeamsPlace {
		TeamsPlace::Channel {
			team: TEAM.into(),
			channel: CHANNEL.into(),
			beneath: beneath.map(SmolStr::new),
		}
	}

	#[beet::test]
	fn a_place_is_a_thread_and_back() {
		for place in [
			TeamsPlace::Chat("19:2da4c29f@thread.v2".into()),
			channel(None),
			channel(Some("1616990032035")),
		] {
			let thread = place.thread().unwrap();
			TeamsPlace::parse(&thread).unwrap().xpect_eq(place);
		}
		VendorThreadId::from_parts(&["a", "b", "c", "d"])
			.unwrap()
			.xmap(|thread| TeamsPlace::parse(&thread))
			.unwrap_err();
	}

	/// The paths of
	/// <https://learn.microsoft.com/en-us/graph/api/chatmessage-get>.
	#[beet::test]
	fn a_post_has_one_path() {
		let path = |place: TeamsPlace, post: &str| {
			place
				.message(&VendorPostId::parse(post).unwrap())
				.path()
				.join("/")
		};
		let base = format!("teams/{TEAM}/channels/{CHANNEL}/messages");
		path(TeamsPlace::Chat("19:a@thread.v2".into()), "1")
			.xpect_eq("chats/19:a@thread.v2/messages/1");
		path(channel(None), "1").xpect_eq(format!("{base}/1"));
		path(channel(None), "1:2").xpect_eq(format!("{base}/1/replies/2"));
		path(channel(Some("1")), "2").xpect_eq(format!("{base}/1/replies/2"));
		path(channel(Some("1")), "1").xpect_eq(format!("{base}/1"));
	}
}
