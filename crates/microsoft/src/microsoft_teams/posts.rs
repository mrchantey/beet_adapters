//! [`TeamsPosts`], what is said to a person as it is asked for.
use super::ids::*;
use super::link::*;
use super::types::*;
use crate::graph::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The messages of every chat the person is in, and of the channels named.
///
/// The chats are listed by when each was last spoken in, so only those spoken
/// in since are asked what changed. That list does not move for an edit or a
/// deletion, so one spoken in within the hour is asked again.
#[derive(Clone)]
pub(super) struct TeamsPosts {
	pub link: TeamsLink,
	/// The channels asked too, none being told of by the list of chats.
	pub channels: Vec<TeamsPlace>,
}

/// What came of one message since a time.
struct TeamsPostChange {
	/// When, which orders them.
	changed: Timestamp,
	event: PostEvent,
}

impl TeamsPosts {
	/// The word `watch` names it by.
	pub const RESOURCE: &'static str = "posts";
	/// How long a message may take to show in its chat, so a poll begins no
	/// nearer to now than this. One read twice is dropped by its id.
	const OVERLAP: Duration = Duration::from_secs(10);
	/// For how long after a chat was last spoken in a change to what was said
	/// there is told.
	const REVISED: Duration = Duration::from_secs(60 * 60);

	/// Where the poll after one from `cursor` begins, `newest` being the last
	/// change there was: at it once it is old enough that none before it is
	/// still to show.
	fn next(cursor: Timestamp, newest: Timestamp, now: Timestamp) -> Timestamp {
		cursor.max(newest.min(Self::before(now, Self::OVERLAP)))
	}

	fn before(time: Timestamp, by: Duration) -> Timestamp {
		Timestamp::from_millis(time.millis() - by.as_millis() as i64)
	}

	/// The chats last spoken in after `since`
	/// ([List chats](https://learn.microsoft.com/en-us/graph/api/chat-list)).
	async fn chats(&self, since: Timestamp) -> Result<Vec<TeamsChat>> {
		let mut request = Request::get("me/chats")
			.with_param("$expand", "lastMessagePreview")
			.with_param("$orderby", "lastMessagePreview/createdDateTime desc")
			.with_param("$top", TeamsLink::PAGE);
		let mut spoken = Vec::new();
		loop {
			let page = self
				.link
				.api
				.read::<GraphPage<TeamsChat>>("list chats", request)
				.await?;
			let mut is_past = false;
			for chat in page.value {
				match chat.spoken() > Some(since) {
					true => spoken.push(chat),
					false => is_past = true,
				}
			}
			match page.next.filter(|_| !is_past) {
				Some(next) => request = GraphApi::follow(&next)?,
				None => return spoken.xok(),
			}
		}
	}

	/// What changed in `place`, a chat, after `cursor`.
	async fn changed(
		&self,
		place: &TeamsPlace,
		cursor: Timestamp,
	) -> Result<Vec<TeamsMessage>> {
		self.link
			.api
			.all(
				"list messages",
				Request::get(place.messages())
					.with_param("$top", TeamsLink::PAGE)
					.with_param("$orderby", "lastModifiedDateTime desc")
					.with_param(
						"$filter",
						&format!(
							"lastModifiedDateTime gt {}",
							cursor.format_iso8601()
						),
					),
			)
			.await
	}

	/// The posts of `channel` after which something changed, each with what is
	/// beneath it, told by when the last of that did
	/// ([List channel messages](https://learn.microsoft.com/en-us/graph/api/channel-list-messages)).
	async fn chains(
		&self,
		channel: &TeamsPlace,
		cursor: Timestamp,
	) -> Result<Vec<TeamsMessage>> {
		let api = &self.link.api;
		let mut request = Request::get(channel.messages())
			.with_param("$expand", "replies")
			.with_param("$top", TeamsLink::PAGE);
		let mut chains = Vec::new();
		loop {
			let page = api
				.read::<GraphPage<TeamsMessage>>("list messages", request)
				.await?;
			let mut is_past = false;
			for mut chain in page.value {
				if chain.more_replies.is_some()
					&& let Some(below) = channel.below(&chain.id)
				{
					let request = Request::get(below.messages())
						.with_param("$top", TeamsLink::PAGE);
					chain.replies =
						Some(api.all("list replies", request).await?);
				}
				match chain.chain_modified() > Some(cursor) {
					true => chains.push(chain),
					false => is_past = true,
				}
			}
			match page.next.filter(|_| !is_past) {
				Some(next) => request = GraphApi::follow(&next)?,
				None => return chains.xok(),
			}
		}
	}

	/// What came of `message` after `cursor`: it was said, its words changed,
	/// or it is gone. Nothing for one the person or an app said, neither being
	/// answered.
	async fn events(
		&self,
		place: &TeamsPlace,
		message: &TeamsMessage,
		cursor: Timestamp,
	) -> Result<Vec<TeamsPostChange>> {
		let me = self.link.me().await?;
		let Some(user) = message
			.user()
			.filter(|user| message.is_message() && **user != me.id)
		else {
			return Vec::new().xok();
		};
		let after =
			|time: Option<Timestamp>| time.filter(|time| *time > cursor);
		if message.deleted_date_time.is_some() {
			return after(TeamsMessage::time(&message.deleted_date_time))
				.map(|changed| {
					TeamsPostChange {
						changed,
						event: PostEvent::Deleted {
							author: Some(TeamsIds::actor(user)?),
							post: TeamsIds::post(&message.id)?,
						},
					}
					.xok()
				})
				.into_iter()
				.collect();
		}
		let said = after(message.created());
		let edited = after(TeamsMessage::time(&message.last_edited_date_time));
		if said.is_none() && edited.is_none() {
			return Vec::new().xok();
		}
		// one said and edited since tells of both, the first being known
		// already where it was told before the edit
		let post = self.link.post(place, message).await?;
		[
			said.map(|changed| TeamsPostChange {
				changed,
				event: PostEvent::Posted(post.clone()),
			}),
			edited.map(|changed| TeamsPostChange {
				changed,
				event: PostEvent::Edited(post),
			}),
		]
		.into_iter()
		.flatten()
		.collect::<Vec<_>>()
		.xok()
	}

	/// Whether `message` speaks to the person: it names them, or answers their
	/// own words.
	fn is_to(me: &TeamsMe, message: &TeamsMessage) -> bool {
		let is_me = |from: Option<&TeamsFrom>| {
			from.and_then(|from| from.user.as_ref())
				.and_then(|user| user.id.as_ref())
				== Some(&me.id)
		};
		message
			.mentions
			.iter()
			.flatten()
			.any(|mention| is_me(mention.mentioned.as_ref()))
			|| message
				.attached()
				.filter_map(|held| held.quoted())
				.any(|quoted| is_me(quoted.message_sender.as_ref()))
	}

	/// A message goes by its thread and its id, an edit by its time too.
	fn change(
		&self,
		thread: VendorThread,
		addressed: bool,
		TeamsPostChange { changed, event }: TeamsPostChange,
	) -> Change {
		let id = match &event {
			PostEvent::Posted(post) => format!("{}:{}", thread.id, post.id),
			PostEvent::Edited(post) => {
				format!("{}:{}@{}", thread.id, post.id, changed.millis())
			}
			PostEvent::Deleted { post, .. } => {
				format!("{}:{post}@deleted", thread.id)
			}
		};
		PostArrival {
			product: MicrosoftTeams::ID.into(),
			account: self.link.account().clone(),
			thread,
			event,
			addressed,
		}
		.into_change(id.into())
	}

	/// What was said in `chat` after `cursor`, and when any of it last changed.
	async fn poll_chat(
		&self,
		chat: &TeamsChat,
		cursor: Timestamp,
		told: &mut TeamsTold,
	) -> Result {
		let me = self.link.me().await?;
		let place = TeamsPlace::Chat(chat.id.clone());
		for message in self.changed(&place, cursor).await? {
			told.newest = told.newest.max(message.modified());
			for event in self.events(&place, &message, cursor).await? {
				let thread = VendorThread {
					id: place.thread()?,
					// a chat of two goes by the other's name
					name: chat.topic.clone().or_else(|| match &event.event {
						PostEvent::Posted(post) | PostEvent::Edited(post)
							if chat.is_direct() =>
						{
							Some(post.author.name().into())
						}
						_ => None,
					}),
					kind: chat.kind(),
				};
				let addressed = chat.is_direct() || Self::is_to(&me, &message);
				told.push(event.changed, self.change(thread, addressed, event));
			}
		}
		OK
	}

	/// As [`poll_chat`](Self::poll_chat), a channel's posts and what is beneath
	/// each.
	async fn poll_channel(
		&self,
		channel: &TeamsPlace,
		cursor: Timestamp,
		told: &mut TeamsTold,
	) -> Result {
		let me = self.link.me().await?;
		for mut chain in self.chains(channel, cursor).await? {
			told.newest = told.newest.max(chain.chain_modified());
			// 1. the post itself
			let thread = VendorThread {
				id: channel.thread()?,
				name: None,
				kind: VendorThreadKind::Channel,
			};
			for event in self.events(channel, &chain, cursor).await? {
				let addressed = Self::is_to(&me, &chain);
				told.push(
					event.changed,
					self.change(thread.clone(), addressed, event),
				);
			}
			// 2. what is beneath it, one beneath the person's own being to them
			let Some(below) = channel.below(&chain.id) else {
				continue;
			};
			let is_own = chain.user() == Some(&me.id);
			let beneath = VendorThread {
				id: below.thread()?,
				name: None,
				kind: VendorThreadKind::Subthread {
					parent: thread.id,
					beneath: Some(TeamsIds::post(&chain.id)?),
				},
			};
			for reply in chain.replies.take().unwrap_or_default() {
				for event in self.events(&below, &reply, cursor).await? {
					let addressed = is_own || Self::is_to(&me, &reply);
					told.push(
						event.changed,
						self.change(beneath.clone(), addressed, event),
					);
				}
			}
		}
		OK
	}

	/// Whether `err` is of a place that is closed to the person or gone, which
	/// stops no other.
	fn is_closed(err: &BevyError) -> bool {
		err.downcast_ref::<ApiError>().is_some_and(|err| {
			matches!(
				err.failure.kind,
				ApiFailureKind::Forbidden | ApiFailureKind::NotFound
			)
		})
	}
}

/// What a poll came to.
#[derive(Default)]
struct TeamsTold {
	/// By when each happened.
	changes: BTreeMap<(Timestamp, SmolStr), Change>,
	newest: Option<Timestamp>,
}

impl TeamsTold {
	fn push(&mut self, changed: Timestamp, change: Change) {
		self.changes.insert((changed, change.id.clone()), change);
	}
}

impl ProductProvider for TeamsPosts {
	fn id(&self) -> &'static str { MicrosoftTeams::ID }
	fn describe(&self) -> String {
		format!("microsoft teams `{}` posts", self.link.account())
	}
}

impl ChangeFeedProvider for TeamsPosts {
	fn lacks(&self, ability: ChangeAbility) -> Option<&'static str> {
		match ability {
			ChangeAbility::Lists => Some(
				"every message of every chat is no list to read in a sweep",
			),
			ChangeAbility::Acknowledges => {
				Some("a chat is no queue, and is read from a time")
			}
			ChangeAbility::Waits => Some(
				"Graph answers at once: it posts to a public address instead",
			),
			ChangeAbility::Removals => Some(
				"a deletion moves no list of chats, so it is told only where \
				 the chat was spoken in within the hour",
			),
			ChangeAbility::PollsBesideHook => None,
		}
	}

	fn resource(&self) -> SmolStr { Self::RESOURCE.into() }

	fn scope(&self) -> Reply<SmolStr> {
		let link = self.link.clone();
		Box::pin(async move { link.me().await?.id.xok() })
	}

	/// As often as an app may ask for the same messages
	/// ([Polling requirements](https://learn.microsoft.com/en-us/graph/api/resources/teams-api-overview#polling-requirements)).
	fn interval(&self) -> Duration { Duration::from_secs(24 * 60 * 60) }

	/// By Graph's clock, to the second before, else by this one.
	fn start(&self) -> Reply<ChangeCursor> {
		let api = self.link.api.clone();
		Box::pin(async move {
			let now = api
				.ask("get user", Request::get("me").with_param("$select", "id"))
				.await?
				.headers
				.first_raw("date")
				.and_then(Timestamp::parse_http_date)
				.unwrap_or_else(Timestamp::now);
			ChangeCursor::new(now.format_iso8601()).xok()
		})
	}

	fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
		let this = self.clone();
		Box::pin(async move {
			let cursor = Timestamp::parse_iso8601(cursor.as_str())
				.ok_or_else(|| bevyhow!("`{}` is no time", cursor.as_str()))?;
			// settled before anything is read, so nothing said meanwhile is
			// passed over
			let now = Timestamp::now();
			let mut told = TeamsTold::default();
			let since = Self::before(cursor, Self::REVISED);
			for chat in this.chats(since).await? {
				match this.poll_chat(&chat, cursor, &mut told).await {
					Err(err) if Self::is_closed(&err) => {
						warn!(
							"a chat of `{}` was not read: {err}",
							this.link.account()
						);
					}
					answer => answer?,
				}
			}
			// one named is wanted, so what is wrong with it is said
			for channel in &this.channels {
				this.poll_channel(channel, cursor, &mut told).await?;
			}
			let newest = told.newest.unwrap_or(cursor);
			ChangePoll::last(
				told.changes.into_values().collect(),
				ChangeCursor::new(
					Self::next(cursor, newest, now).format_iso8601(),
				),
			)
			.xok()
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// The last message is read again while others may yet show, and never once
	/// they have.
	#[beet::test]
	fn a_quiet_chat_is_read_no_more() {
		let ago = |secs: i64| Timestamp::from_secs(1_700_000_000 - secs);
		let now = ago(0);
		TeamsPosts::next(ago(60), ago(1), now).xpect_eq(ago(10));
		TeamsPosts::next(ago(60), ago(30), now).xpect_eq(ago(30));
		// nor does it ever go back
		TeamsPosts::next(ago(2), ago(1), now).xpect_eq(ago(2));
	}
}
