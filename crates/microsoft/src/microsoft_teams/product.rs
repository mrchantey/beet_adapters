//! [`MicrosoftTeams`], the tag.
use super::ids::*;
use super::link::*;
use super::posts::*;
use super::threads::*;
use crate::graph::*;
use crate::graph_hook::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The chats and channels of the person a [`MicrosoftAccount`] signs in, on
/// [`VendorThreads`], what is sent being said by that person.
///
/// ```bsx
/// <MicrosoftTeams account=$entity:office verbs=["vendor-threads"]
/// 	watch=["posts"] {PostArrivals}/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<MicrosoftTeams>)]
pub struct MicrosoftTeams {
	/// The [`MicrosoftAccount`] of an organization, no personal one having
	/// chats in Graph.
	#[entities]
	pub account: Entity,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `posts` for what is said in every chat, and in each of `channels`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// The channels watched, each an id as `vendor-threads/list` has it. An
	/// administrator consents to reading one.
	#[reflect(default)]
	pub channels: Vec<SmolStr>,
	/// How often to ask what was said beside being told, by default the daily
	/// that Microsoft's terms allow.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl MicrosoftTeams {
	const CHATS: &'static str = "Chat.ReadBasic";
	const READ: &'static str = "Chat.Read";
	const WRITE: &'static str = "Chat.ReadWrite";
	const TEAMS: &'static str = "Team.ReadBasic.All";
	const CHANNELS: &'static str = "Channel.ReadBasic.All";
	const OPEN: &'static str = "Chat.Create";
	const SEND: &'static str = "ChatMessage.Send";
	const POST: &'static str = "ChannelMessage.Send";
	/// How long a subscription to messages may stand, 4,320 minutes
	/// ([Subscription lifetime](https://learn.microsoft.com/en-us/graph/api/resources/subscription#subscription-lifetime)),
	/// counted short.
	const WATCHED_FOR: Duration = Duration::from_secs(4_200 * 60);
}

impl ProductTag for MicrosoftTeams {
	const ID: &'static str = "microsoft_teams";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }

	/// As the page of each method lists them for a chat, and no more than a
	/// person may consent to alone. What reads or changes a channel's messages
	/// an administrator consents to, and a file that is no picture takes the
	/// whole of a person's files, so each is asked for by the account's own
	/// [`scopes`](MicrosoftAccount::scopes).
	fn scopes() -> Vec<ScopeNeed> {
		let reads: &[&[&str]] = &[&[Self::READ], &[Self::WRITE]];
		let write: &[&[&str]] = &[&[Self::WRITE]];
		[
			(
				"vendor-threads/list",
				&[
					&[Self::CHATS, Self::TEAMS, Self::CHANNELS][..],
					&[Self::READ, Self::TEAMS, Self::CHANNELS],
					&[Self::WRITE, Self::TEAMS, Self::CHANNELS],
				][..],
			),
			("vendor-threads/history", reads),
			("vendor-threads/actors", &[
				&[Self::CHATS],
				&[Self::READ],
				&[Self::WRITE],
			]),
			("vendor-threads/file", reads),
			// a file is let be read by those in the chat, who are asked for.
			// A reply in a chat takes `ChatMessage.Send`, no broader scope
			// standing in (api/chatmessage-replywithquote)
			("vendor-threads/send", &[
				&[Self::SEND, Self::POST, Self::CHATS],
				&[Self::SEND, Self::POST, Self::READ],
				&[Self::SEND, Self::POST, Self::WRITE],
			]),
			("vendor-threads/edit", write),
			("vendor-threads/delete", write),
			("vendor-threads/open", &[
				&[Self::OPEN, Self::CHATS],
				&[Self::OPEN, Self::READ],
				&[Self::WRITE],
			]),
			("vendor-threads/mark-read", write),
			("watch/posts", reads),
		]
		.into_iter()
		.map(|(used_by, any_of)| MicrosoftAccount::need(used_by, any_of))
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		let account = mount.vendor::<MicrosoftAccount>()?;
		let api = GraphApi::teams(mount)?;
		let link = TeamsLink::new(api.clone(), mount.account()?.name());
		mount.contract(VendorThreads::new(TeamsThreads::new(
			link.clone(),
			&account,
		)))?;
		let channels = self
			.channels
			.iter()
			.map(|channel| {
				match TeamsPlace::parse(&VendorThreadId::parse(channel)?)? {
					place @ TeamsPlace::Channel { beneath: None, .. } => {
						place.xok()
					}
					_ => bevybail!(
						"`{channel}` is no channel: every chat is watched, and \
						 what is beneath a post with its channel"
					),
				}
			})
			.collect::<Result<Vec<_>>>()?;
		let watched = (link.clone(), channels.clone());
		mount.hook(GraphHook {
			api,
			product: Self::ID,
			resource: TeamsPosts::RESOURCE,
			watched: GraphWatched::new(move || {
				let (link, channels) = watched.clone();
				Box::pin(async move {
					// not to be had under `me`
					let me = link.me().await?.id;
					[format!("/users/{me}/chats/getAllMessages")]
						.into_iter()
						.chain(
							channels.iter().map(|channel| {
								format!("/{}", channel.messages())
							}),
						)
						.collect::<Vec<_>>()
						.xok()
				})
			}),
			change_type: "created,updated,deleted",
			longest: Self::WATCHED_FOR,
		});
		mount.feed(TeamsPosts { link, channels });
		OK
	}
}
