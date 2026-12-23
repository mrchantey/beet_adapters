//! [`ChatPosts`], what is said to the account.
use super::api::*;
use super::product::*;
use super::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// What happened to the messages of every space the account is in, asked for
/// ([List space events](https://developers.google.com/workspace/chat/list-space-events)).
///
/// Google tells of it at once only through a
/// [Pub/Sub topic](https://developers.google.com/workspace/events/guides/events-chat)
/// in a project of the person's own, which this does without.
#[derive(Clone)]
pub(super) struct ChatPosts {
	api: ChatApi,
}

impl ChatPosts {
	/// The word `watch` names it by.
	pub const RESOURCE: &'static str = "posts";
	/// "You can list events up to 28 days before the time of the request."
	const KEPT: Duration = Duration::from_secs(28 * 24 * 60 * 60);
	/// How long an event may take to show, so a poll begins no nearer to now
	/// than this. One read twice is dropped by its id.
	const OVERLAP: Duration = Duration::from_secs(10);
	/// How far short of [`KEPT`](Self::KEPT) a poll begins at its oldest, so
	/// that none of its requests asks past it.
	const MARGIN: Duration = Duration::from_secs(60 * 60);

	pub fn new(api: ChatApi) -> Self { Self { api } }

	/// Where the poll after one from `cursor` begins, `newest` being when the
	/// last event was: past it once it is old enough that none before it is
	/// still to show.
	fn next(
		cursor: Timestamp,
		newest: Option<Timestamp>,
		now: Timestamp,
	) -> Timestamp {
		let shown = now.millis() - Self::OVERLAP.as_millis() as i64;
		let next = newest
			.map_or(cursor.millis(), |newest| shown.min(newest.millis() + 1));
		Timestamp::from_millis(next.max(cursor.millis()))
	}

	/// Where a poll from `cursor` asks from, Google listing nothing older than
	/// [`KEPT`](Self::KEPT) and a quiet account's cursor not moving of itself.
	fn within_kept(cursor: Timestamp, now: Timestamp) -> Timestamp {
		let kept = Self::KEPT.as_millis() as i64;
		let oldest = now.millis() - kept + Self::MARGIN.as_millis() as i64;
		Timestamp::from_millis(cursor.millis().max(oldest))
	}

	/// Whether nothing was said in `space` for as long as Google tells of.
	fn is_quiet(space: &ChatSpace, now: Timestamp) -> bool {
		space
			.last_active_time
			.as_deref()
			.and_then(Timestamp::parse_iso8601)
			.is_some_and(|last| {
				now.millis() - last.millis() > Self::KEPT.as_millis() as i64
			})
	}

	/// What `event` landed as, and when each was.
	async fn changes(
		&self,
		space: &ChatSpace,
		event: ChatEvent,
	) -> Result<Vec<Change>> {
		let time = event.event_time.clone();
		let mut changes = Vec::new();
		for (kind, told) in event.into_messages() {
			if kind == ChatEventKind::Deleted {
				changes.push(self.api.deletion(space, &told).await?);
				continue;
			}
			// read again, since only that can be asked for in Markdown
			let message = match self.api.message(space.id(), told.id()).await {
				Ok(message) => message,
				// deleted since, as an event of its own says
				Err(err) if ChatApi::is_closed(&err) => continue,
				Err(err) => return Err(err),
			};
			let edited = (kind == ChatEventKind::Updated).then_some(&*time);
			changes.extend(self.api.change(space, &message, edited).await?);
		}
		changes.xok()
	}
}

impl ProductProvider for ChatPosts {
	fn id(&self) -> &'static str { GoogleChat::ID }
	fn describe(&self) -> String {
		format!("google_chat `{}` posts", self.api.account())
	}
}

impl ChangeFeedProvider for ChatPosts {
	fn lacks(&self, ability: ChangeAbility) -> Option<&'static str> {
		match ability {
			ChangeAbility::Lists => Some(
				"every message of every space is no list to read in a sweep",
			),
			ChangeAbility::Acknowledges => {
				Some("a space's events are no queue, and are read from a time")
			}
			ChangeAbility::Waits => {
				Some("`spaceEvents.list` is answered at once")
			}
			ChangeAbility::Removals | ChangeAbility::PollsBesideHook => None,
		}
	}

	fn resource(&self) -> SmolStr { Self::RESOURCE.into() }

	fn scope(&self) -> Reply<SmolStr> {
		let this = self.clone();
		Box::pin(async move { this.api.me().await?.id.xok() })
	}

	/// Each poll asks after every space.
	fn interval(&self) -> Duration { Duration::from_secs(60) }

	fn retention(&self) -> Option<Duration> { Self::KEPT.xsome() }

	fn start(&self) -> Reply<ChangeCursor> {
		Box::pin(async move {
			ChangeCursor::new(Timestamp::now().format_iso8601()).xok()
		})
	}

	fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
		let this = self.clone();
		Box::pin(async move {
			let cursor = ChatIds::time(cursor.as_str())?;
			// settled before anything is read, so nothing said meanwhile is
			// passed over
			let now = Timestamp::now();
			let cursor = Self::within_kept(cursor, now);
			let mut newest = None;
			let mut changes = Vec::new();
			let mut page = None;
			loop {
				let held = this.api.spaces(page, 1000).await?;
				for space in &held.items {
					// a bot's own is never answered
					if space.single_user_bot_dm || Self::is_quiet(space, now) {
						continue;
					}
					let events = match this.api.events(space.id(), cursor).await
					{
						Ok(events) => events,
						// one it may not read, or gone since, stops no other
						Err(err) if ChatApi::is_closed(&err) => {
							debug!("{} was not read: {err}", space.name);
							continue;
						}
						Err(err) => return Err(err),
					};
					for event in events {
						let time = ChatIds::time(&event.event_time)?;
						newest = newest.max(Some(time));
						for change in this.changes(space, event).await? {
							changes.push((time, change));
						}
					}
				}
				page = held.next;
				if page.is_none() {
					break;
				}
			}
			// in the order it happened, whichever space it was in
			changes.sort_by_key(|(time, _)| *time);
			ChangePoll::last(
				changes.into_iter().map(|(_, change)| change).collect(),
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

	/// The last event is read again while others may yet show, and never once
	/// they have.
	#[beet::test]
	fn a_quiet_account_is_read_no_more() {
		let now = Timestamp::from_millis(1_700_000_000_000);
		let ago = |millis: i64| Timestamp::from_millis(now.millis() - millis);
		let next = |cursor, newest| ChatPosts::next(cursor, newest, now);
		next(ago(60_000), Some(ago(1_000))).xpect_eq(ago(10_000));
		next(ago(60_000), Some(ago(30_000))).xpect_eq(ago(29_999));
		next(ago(60_000), None).xpect_eq(ago(60_000));
		// nor does it ever go back
		next(ago(2_000), Some(ago(1_000))).xpect_eq(ago(2_000));
	}
}
