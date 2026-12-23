//! [`MessengerPosts`], what people write to a Page.
use super::link::*;
use super::types::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Every message to the Page, asked for: the conversations written in since the
/// last time, and what was said in each.
///
/// A cursor is a second and every message in it or after is read, times being
/// told in whole ones. A message read twice is dropped by its id.
#[derive(Clone)]
pub(super) struct MessengerPosts(pub MessengerLink);

impl MessengerPosts {
	/// The word `watch` names it by.
	pub const RESOURCE: &'static str = "posts";
	/// How long a message may take to show, so a poll begins no nearer to now
	/// than this.
	const OVERLAP: i64 = 10;

	/// Where the poll after one from `cursor` begins, `newest` being when the
	/// last message there was came: past it once nothing before it is still to
	/// show.
	fn next(
		cursor: Timestamp,
		newest: Option<Timestamp>,
		now: Timestamp,
	) -> Timestamp {
		let shown = Timestamp::from_secs(now.secs() - Self::OVERLAP);
		newest.map_or(cursor, |newest| {
			let past = Timestamp::from_secs(newest.secs() + 1);
			cursor.max(past.min(shown))
		})
	}

	fn read(cursor: &ChangeCursor) -> Result<Timestamp> {
		cursor
			.as_str()
			.parse::<i64>()
			.map(Timestamp::from_secs)
			.map_err(|_| bevyhow!("`{}` is no time", cursor.as_str()))
	}

	fn write(time: Timestamp) -> ChangeCursor {
		ChangeCursor::new(time.secs().to_string())
	}

	/// What was said in a conversation since `cursor`, each with when, and a
	/// `Lost` where more was than Meta tells of.
	async fn since(
		&self,
		id: &str,
		cursor: Timestamp,
	) -> Result<Vec<(Timestamp, Change)>> {
		let link = &self.0;
		let mut changes = Vec::new();
		let mut held = link.conversation(id).await?;
		let Some(thread) = link.thread(&mut held).await? else {
			return changes.xok();
		};
		let Some(messages) = held.messages else {
			return changes.xok();
		};
		let messages = messages.paged(Ok)?;
		// 1. whether one before the last few told of is as new
		if let Some(oldest) = messages.items.last()
			&& oldest.created_time >= cursor
			&& let Some(next) = &messages.next
			&& link
				.said_before(id, next)
				.await?
				.is_some_and(|said| said >= cursor)
		{
			changes.push((oldest.created_time, Change {
				id: format!("lost@{}", oldest.id).into(),
				resource: Self::RESOURCE.into(),
				event: ChangeEvent::Lost { since: cursor },
				body: None,
			}));
		}
		// 2. those that are
		let said = messages
			.items
			.into_iter()
			.filter(|message| message.created_time >= cursor)
			.collect::<Vec<_>>();
		for post in link.posts(said).await? {
			let sent = post.sent;
			changes.extend(
				link.change(&thread, post)
					.await?
					.map(|change| (sent, change)),
			);
		}
		changes.xok()
	}

	/// Whether `err` is of one conversation, rather than of the Page or the
	/// moment.
	fn is_closed(err: &BevyError) -> bool {
		err.downcast_ref::<ApiError>().is_some_and(|err| {
			matches!(
				err.failure.kind,
				ApiFailureKind::Forbidden | ApiFailureKind::NotFound
			)
		})
	}
}

impl ProductProvider for MessengerPosts {
	fn id(&self) -> &'static str { Messenger::ID }
	fn describe(&self) -> String { format!("{} posts", self.0.describe()) }
}

impl ChangeFeedProvider for MessengerPosts {
	fn lacks(&self, ability: ChangeAbility) -> Option<&'static str> {
		match ability {
			ChangeAbility::Removals => Some(
				"a conversation is read as it stands, telling of no message \
				 unsent",
			),
			ChangeAbility::Lists => Some(
				"only the last 20 messages of a conversation are told of, so \
				 no list holds every one",
			),
			ChangeAbility::Acknowledges => {
				Some("a conversation is no queue, and is read from a time")
			}
			ChangeAbility::Waits => {
				Some("the webhook says when, and a request is answered at once")
			}
			ChangeAbility::PollsBesideHook => None,
		}
	}

	fn resource(&self) -> SmolStr { Self::RESOURCE.into() }

	fn scope(&self) -> Reply<SmolStr> {
		let link = self.0.clone();
		Box::pin(async move { link.page().await?.id.xok() })
	}

	/// A Page has 200 calls a day for each person it may message, so asked
	/// more often one with a single such person would run out, and could send
	/// nothing either
	/// ([Rate limits](https://developers.facebook.com/documentation/business-messaging/messenger-platform/overview/rate-limiting#messenger-api)).
	fn interval(&self) -> Duration { Duration::from_secs(10 * 60) }

	fn start(&self) -> Reply<ChangeCursor> {
		Box::pin(async { Self::write(Timestamp::now()).xok() })
	}

	/// Read back to the first page of conversations none of which was written
	/// in since. No page says they come the last written in first, as they do.
	fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
		let this = self.clone();
		Box::pin(async move {
			let link = &this.0;
			let cursor = Self::read(&cursor)?;
			// settled before anything is read, so nothing said meanwhile is
			// passed over
			let now = Timestamp::now();
			let mut newest = None;
			let mut changes = Vec::new();
			let mut page = None;
			loop {
				let held = link.conversations(page).await?;
				let is_past = !held.items.is_empty()
					&& held
						.items
						.iter()
						.all(|conversation| conversation.updated_time < cursor);
				for Conversation {
					id, updated_time, ..
				} in held.items
				{
					if updated_time < cursor {
						continue;
					}
					newest = newest.max(Some(updated_time));
					match this.since(&id, cursor).await {
						Ok(said) => changes.extend(said),
						// one gone since stops no other
						Err(err) if Self::is_closed(&err) => {
							debug!("a conversation was not read: {err}");
						}
						Err(err) => return Err(err),
					}
				}
				page = held.next.filter(|_| !is_past);
				if page.is_none() {
					break;
				}
			}
			// by when it was said, those of one second as they came
			changes.sort_by_key(|(said, _)| *said);
			ChangePoll::last(
				changes.into_iter().map(|(_, change)| change).collect(),
				Self::write(Self::next(cursor, newest, now)),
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
	fn a_quiet_page_is_read_no_more() {
		let now = Timestamp::from_secs(1_700_000_000);
		let ago = |secs: i64| Timestamp::from_secs(1_700_000_000 - secs);
		let next =
			|cursor, newest| MessengerPosts::next(ago(cursor), newest, now);
		next(60, Some(ago(1))).xpect_eq(ago(10));
		next(60, Some(ago(30))).xpect_eq(ago(29));
		next(29, None).xpect_eq(ago(29));
		// nor does it ever go back
		next(2, Some(ago(1))).xpect_eq(ago(2));
	}
}
