//! [`TwilioPosts`], what people write to an account.
use crate::link::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Every message of every conversation, asked for: those written in since the
/// last time come first, so a quiet account is two short requests. Read by a
/// [`SecondCursor`], times being told in whole seconds.
#[derive(Clone)]
pub(crate) struct TwilioPosts(pub TwilioLink);

impl TwilioPosts {
	/// The word `watch` names it by.
	pub const RESOURCE: &'static str = "posts";
	/// How many conversations are asked for at once.
	const PAGE: usize = 20;

	/// What was said in a conversation since `cursor`, the newest first, and
	/// when anything last was.
	async fn since(
		&self,
		conversation: &TwilioConversation,
		cursor: Timestamp,
	) -> Result<(Vec<TwilioMessage>, Timestamp)> {
		let mut said = Vec::new();
		// one nobody has written in is as new as it is
		let mut last = None;
		let mut page = None;
		loop {
			let held = self.0.messages(&conversation.sid, page).await?;
			last = last.or(held.items.first().map(|said| said.date_created));
			let count = held.items.len();
			let new = held
				.items
				.into_iter()
				.take_while(|said| said.date_created >= cursor)
				.collect::<Vec<_>>();
			let is_past = new.len() < count;
			said.extend(new);
			page = held.next.filter(|_| !is_past);
			if page.is_none() {
				break;
			}
		}
		(said, last.unwrap_or(conversation.date_created)).xok()
	}

	fn is_gone(err: &BevyError) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.kind == ApiFailureKind::NotFound)
	}
}

impl ProductProvider for TwilioPosts {
	fn id(&self) -> &'static str { Twilio::ID }
	fn describe(&self) -> String { format!("{} posts", self.0.describe()) }
}

impl ChangeFeedProvider for TwilioPosts {
	fn lacks(&self, ability: ChangeAbility) -> Option<&'static str> {
		match ability {
			ChangeAbility::Removals => {
				Some("a conversation no longer holds what was removed from it")
			}
			ChangeAbility::Lists => Some(
				"each message is listed beneath its conversation, and no call \
				 lists them all",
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
		Box::pin(async move { link.service().await })
	}

	/// "Read actions are not limited under APS", from
	/// <https://www.twilio.com/docs/conversations-classic/conversations-limits>.
	fn interval(&self) -> Duration { Duration::from_secs(10) }

	fn start(&self) -> Reply<ChangeCursor> {
		Box::pin(async { SecondCursor::start().xok() })
	}

	/// Read back to the first conversation nobody wrote in since.
	fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
		let this = self.clone();
		Box::pin(async move {
			let link = &this.0;
			let cursor = SecondCursor::read(&cursor)?;
			let now = Timestamp::now();
			let mut newest = None;
			let mut said = Vec::new();
			let mut page = None;
			'pages: loop {
				let held = link.conversations(Self::PAGE, page).await?;
				for conversation in held.items {
					let sid = conversation.sid.clone();
					let (messages, last) =
						match this.since(&conversation, cursor).await {
							Ok(held) => held,
							// removed since it was listed
							Err(err) if Self::is_gone(&err) => continue,
							Err(err) => return Err(err),
						};
					if last < cursor {
						break 'pages;
					}
					newest = newest.max(Some(last));
					let posts = messages
						.into_iter()
						.map(|message| link.post(message))
						.collect::<Result<Vec<_>>>()?;
					// who is there is only asked where somebody spoke
					if posts.iter().all(|post| {
						post.author.kind() == ThreadActorKind::Agent
					}) {
						continue;
					}
					let thread = match link
						.thread(&sid, conversation.friendly_name)
						.await
					{
						Ok(thread) => thread,
						Err(err) if Self::is_gone(&err) => continue,
						Err(err) => return Err(err),
					};
					for post in posts.into_iter().rev() {
						let sent = post.sent;
						let change = link.change(&thread, post);
						said.extend(change.map(|change| (sent, change)));
					}
				}
				page = held.next;
				if page.is_none() {
					break;
				}
			}
			// by when it was said, those of one second as they came
			said.sort_by_key(|(sent, _)| *sent);
			ChangePoll::last(
				said.into_iter().map(|(_, change)| change).collect(),
				SecondCursor::write(SecondCursor::next(cursor, newest, now)),
			)
			.xok()
		})
	}
}
