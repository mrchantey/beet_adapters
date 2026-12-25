//! [`Twitch`], the tag.
use crate::prelude::*;
use crate::socket::TwitchSocket;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The chat rooms a [`TwitchAccount`] is in, as [`VendorThreads`], and its
/// channel, its schedule and what there is to watch, as verbs of Twitch's own.
///
/// ```bsx
/// <Twitch account=$entity:stage chats=["beetmania"]
/// 	verbs=["twitch", "vendor-threads/send"] watch=["posts"] {PostArrivals}/>
/// ```
///
/// Watching `posts` beneath a `<ChangeServer/>` holds a connection open that
/// tells of each message as it is said. What was said while it was closed is
/// lost.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Twitch>)]
pub struct Twitch {
	#[entities]
	pub account: Entity,
	/// The channels whose chat rooms it is in, by what their addresses end
	/// with, ie `beetmania`. The user's own is always one.
	#[reflect(default)]
	pub chats: Vec<SmolStr>,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `posts` for what is said in each room, `live` for each channel followed
	/// that goes live, `followers` for whoever starts to follow the user's own.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to ask who is live, two minutes by default, and who follows,
	/// five.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl ProductTag for Twitch {
	const ID: &'static str = "twitch";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }

	/// The [scopes](https://dev.twitch.tv/docs/authentication/scopes) each
	/// request lists. What anybody may see needs none.
	fn scopes() -> Vec<ScopeNeed> {
		const BROADCAST: &str = "channel:manage:broadcast";
		const SCHEDULE: &str = "channel:manage:schedule";
		const FOLLOWS: &str = "user:read:follows";
		const FOLLOWERS: &str = "moderator:read:followers";
		[
			("vendor-threads/send", vec!["user:write:chat"]),
			("vendor-threads/actors", vec!["moderator:read:chatters"]),
			("watch/posts", vec!["user:read:chat"]),
			("twitch/live", vec![FOLLOWS]),
			("watch/live", vec![FOLLOWS]),
			("twitch/following", vec![FOLLOWS]),
			("twitch/followers", vec![FOLLOWERS]),
			("watch/followers", vec![FOLLOWERS]),
			("twitch/update-channel", vec![BROADCAST]),
			("twitch/schedule-stream", vec![SCHEDULE]),
			("twitch/reschedule-stream", vec![SCHEDULE]),
			("twitch/cancel-stream", vec![SCHEDULE]),
			("twitch/unschedule-stream", vec![SCHEDULE]),
			("twitch/create-clip", vec!["clips:edit"]),
			("twitch/markers", vec!["user:read:broadcast", BROADCAST]),
			("twitch/mark-stream", vec![BROADCAST]),
			("twitch/announce", vec!["moderator:manage:announcements"]),
			("twitch/delete-message", vec![
				"moderator:manage:chat_messages",
			]),
		]
		.into_iter()
		.map(|(used_by, any_of)| ScopeNeed {
			used_by,
			any_of: any_of
				.into_iter()
				.map(|scope| ScopeSet::parse(scope))
				.collect(),
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		// 1. one client, and the same at the pace of a chat
		let client_id = mount.vendor::<TwitchAccount>()?.client_id;
		let api = mount
			.api(
				Url::parse(TwitchAccount::BASE)?,
				Audience::Account,
				TwitchReader,
			)?
			.with_header("client-id", client_id.as_str());
		let chat = mount.paced(api.clone(), TwitchThreads::PACE)?;
		let client = TwitchClient::new(api, chat, mount.account()?.clone());
		mount.own(client.clone());

		// 2. what anybody may see, and whom the user follows
		mount.verb(Verb::read::<TwitchGetChannel>("twitch/channel"));
		mount.verb(Verb::read::<TwitchLive>("twitch/live"));
		mount.verb(Verb::read::<TwitchStreams>("twitch/streams"));
		mount.verb(Verb::read::<TwitchFollowing>("twitch/following"));
		mount.verb(Verb::read::<TwitchFollowers>("twitch/followers"));
		mount.verb(Verb::read::<TwitchSearch>("twitch/search"));
		mount.verb(Verb::read::<TwitchCategories>("twitch/categories"));
		mount.verb(Verb::read::<TwitchVideos>("twitch/videos"));
		mount.verb(Verb::read::<TwitchClips>("twitch/clips"));
		mount.verb(Verb::read::<TwitchGetClip>("twitch/clip"));
		mount.verb(Verb::read::<TwitchMarkers>("twitch/markers"));

		// 3. the user's own channel, and what is cut from any
		mount.verb(
			Verb::shared::<TwitchUpdateChannel>("twitch/update-channel")
				.shows(TwitchClient::describe_update_channel),
		);
		mount.verb(
			Verb::shared::<TwitchCreateClip>("twitch/create-clip")
				.shows(TwitchClient::describe_create_clip),
		);
		mount.verb(Verb::write::<TwitchMarkStream>("twitch/mark-stream"));

		// 4. the streams to come
		mount.verb(Verb::read::<TwitchGetSchedule>("twitch/schedule"));
		mount.verb(
			Verb::shared::<TwitchScheduleStream>("twitch/schedule-stream")
				.shows(TwitchClient::describe_schedule_stream),
		);
		mount.verb(
			Verb::shared::<TwitchRescheduleStream>("twitch/reschedule-stream")
				.shows(TwitchClient::describe_series),
		);
		mount.verb(
			Verb::shared::<TwitchCancelStream>("twitch/cancel-stream")
				.shows(TwitchClient::describe_segment),
		);
		mount.verb(
			Verb::shared::<TwitchUnscheduleStream>("twitch/unschedule-stream")
				.and(VerbLabel::Permanent)
				.shows(TwitchClient::describe_series),
		);

		// 5. moderating a chat
		mount.verb(
			Verb::shared::<TwitchAnnounce>("twitch/announce")
				.shows(TwitchClient::describe_announce),
		);
		mount.verb(
			Verb::shared::<TwitchDeleteMessage>("twitch/delete-message")
				.and(VerbLabel::Permanent)
				.shows(TwitchClient::describe_delete_message),
		);

		// 6. what is said there, and what else is told of
		mount.feed(client.goes_live());
		mount.feed(client.is_followed());
		let threads = TwitchThreads::new(client, &self.chats)?;
		mount.socket(TwitchSocket::new(threads.clone()));
		mount.contract(VendorThreads::new(threads))
	}
}
