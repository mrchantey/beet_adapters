//! [`InboxPosts`], what people write to a Page or an Instagram account.
use super::link::*;
use super::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Every message to its owner, asked for: the conversations written in since the
/// last time, and what was said in each.
///
/// Read by a [`SecondCursor`], times being told in whole seconds.
#[derive(Clone)]
pub(crate) struct InboxPosts(pub MetaInbox);

impl InboxPosts {
	/// The word `watch` names it by.
	pub const RESOURCE: &'static str = "posts";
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

	/// Whether `err` is of one conversation, rather than of the whole inbox or
	/// the moment.
	fn is_closed(err: &BevyError) -> bool {
		err.downcast_ref::<ApiError>().is_some_and(|err| {
			matches!(
				err.failure.kind,
				ApiFailureKind::Forbidden | ApiFailureKind::NotFound
			)
		})
	}
}

impl ProductProvider for InboxPosts {
	fn id(&self) -> &'static str { self.0.platform().product }
	fn describe(&self) -> String { format!("{} posts", self.0.describe()) }
}

impl ChangeFeedProvider for InboxPosts {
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
				Some("a request is answered at once, with what there is")
			}
			ChangeAbility::PollsBesideHook => None,
		}
	}

	fn resource(&self) -> SmolStr { Self::RESOURCE.into() }

	fn scope(&self) -> Reply<SmolStr> {
		let link = self.0.clone();
		Box::pin(async move { link.owner().await?.id.xok() })
	}

	fn interval(&self) -> Duration { self.0.platform().interval }

	fn start(&self) -> Reply<ChangeCursor> {
		Box::pin(async { SecondCursor::start().xok() })
	}

	/// Read back to the first page of conversations none of which was written
	/// in since. No page says they come the last written in first, as they do.
	fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
		let this = self.clone();
		Box::pin(async move {
			let link = &this.0;
			let cursor = SecondCursor::read(&cursor)?;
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
				SecondCursor::write(SecondCursor::next(cursor, newest, now)),
			)
			.xok()
		})
	}
}
