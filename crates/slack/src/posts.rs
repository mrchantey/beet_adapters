//! [`SlackPosts`], what was said while no connection was open.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The messages of every channel the app is in, asked for.
///
/// A message is named by when it was said, so one time is where every channel
/// was read to. Slack does not say which channel holds something new, so each is
/// asked for its newest page, which also says when a thread beneath any of them
/// was last written in.
#[derive(Clone)]
pub(crate) struct SlackPosts {
	link: SlackLink,
	/// Whether a connection tells of most of it.
	is_told: bool,
}

impl SlackPosts {
	/// The word `watch` names it by.
	pub const RESOURCE: &'static str = "posts";
	/// How long a message may take to show in its history, so a poll begins no
	/// nearer to now than this. One read twice is dropped by its id.
	const OVERLAP: Duration = Duration::from_secs(10);

	pub fn new(link: SlackLink, is_told: bool) -> Self {
		Self { link, is_told }
	}

	/// Where the poll after one from `cursor` begins, `newest` being the last
	/// message there was: at it once it is old enough that none before it is
	/// still to show.
	fn next(cursor: SlackTime, newest: SlackTime, now: Timestamp) -> SlackTime {
		let overlap = Self::OVERLAP.as_millis() as i64;
		let shown = Timestamp::from_millis(now.millis() - overlap);
		cursor.max(newest.min(SlackTime::new(shown)))
	}

	/// What was said in `channel` after `cursor`, its threads among it.
	async fn after(
		&self,
		channel: &SlackChannel,
		cursor: SlackTime,
	) -> Result<Vec<SlackMessage>> {
		let link = &self.link;
		let mut said = Vec::new();
		let mut page = None;
		loop {
			let held = link.messages(&channel.id, page).await?;
			let mut is_past = false;
			for message in held.items {
				let is_answered = message
					.latest_reply
					.as_deref()
					.and_then(SlackTime::parse)
					.is_some_and(|replied| replied > cursor);
				if is_answered {
					said.extend(
						link.replies(&channel.id, &message.ts, Some(cursor))
							.await?,
					);
				}
				match message.time() > cursor {
					true => said.push(message),
					false => is_past = true,
				}
			}
			page = held.next.filter(|_| !is_past);
			if page.is_none() {
				return said.xok();
			}
		}
	}
}

impl ProductProvider for SlackPosts {
	fn id(&self) -> &'static str { Slack::ID }
	fn describe(&self) -> String {
		format!("slack `{}` posts", self.link.account())
	}
}

impl ChangeFeedProvider for SlackPosts {
	fn lacks(&self, ability: ChangeAbility) -> Option<&'static str> {
		match ability {
			ChangeAbility::Removals => {
				Some("a channel is read as it stands, telling of no deletion")
			}
			ChangeAbility::Lists => Some(
				"every message of every channel is no list to read in a sweep",
			),
			ChangeAbility::Acknowledges => {
				Some("a channel is no queue, and is read from a time")
			}
			ChangeAbility::Waits => {
				Some("the socket says when, and a request is answered at once")
			}
			ChangeAbility::PollsBesideHook => None,
		}
	}

	fn resource(&self) -> SmolStr { Self::RESOURCE.into() }

	fn scope(&self) -> Reply<SmolStr> {
		let this = self.clone();
		Box::pin(async move {
			let me = this.link.me().await?;
			SmolStr::from(format!("{}-{}", me.team_id, me.user_id)).xok()
		})
	}

	/// Each poll asks after every channel, of which Slack answers fifty or so a
	/// minute.
	fn interval(&self) -> Duration {
		match self.is_told {
			true => Duration::from_secs(5 * 60),
			false => Duration::from_secs(60),
		}
	}

	fn start(&self) -> Reply<ChangeCursor> {
		let this = self.clone();
		Box::pin(async move {
			let now = this.link.client().clock().await?;
			ChangeCursor::new(SlackTime::new(now).to_string()).xok()
		})
	}

	fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
		let this = self.clone();
		Box::pin(async move {
			let link = &this.link;
			let cursor =
				SlackTime::parse(cursor.as_str()).ok_or_else(|| {
					bevyhow!("`{}` is no time of Slack's", cursor.as_str())
				})?;
			// settled before anything is read, so nothing said meanwhile is
			// passed over
			let now = Timestamp::now();
			let mut newest = cursor;
			// by when it was said, and once where a reply was shown to all
			let mut changes = BTreeMap::new();
			let mut page = None;
			loop {
				let held = link.channels(page).await?;
				for channel in &held.items {
					let said = match this.after(channel, cursor).await {
						Ok(said) => said,
						// one it may not read, or gone since, stops no other
						Err(err) if SlackLink::is_closed(&err) => {
							debug!("{} was not read: {err}", channel.id);
							continue;
						}
						Err(err) => return Err(err),
					};
					for message in said {
						newest = newest.max(message.time());
						let change = link
							.change(channel, &message, PostEvent::Posted)
							.await?;
						if let Some(change) = change {
							changes.insert(
								(message.time(), change.id.clone()),
								change,
							);
						}
					}
				}
				page = held.next;
				if page.is_none() {
					break;
				}
			}
			ChangePoll::last(
				changes.into_values().collect(),
				ChangeCursor::new(Self::next(cursor, newest, now).to_string()),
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
	fn a_quiet_workspace_is_read_no_more() {
		let now = Timestamp::from_secs(1_700_000_000);
		let ago = |secs: i64| {
			SlackTime::new(Timestamp::from_secs(1_700_000_000 - secs))
		};
		SlackPosts::next(ago(60), ago(1), now).xpect_eq(ago(10));
		SlackPosts::next(ago(60), ago(30), now).xpect_eq(ago(30));
		// nor does it ever go back
		SlackPosts::next(ago(2), ago(1), now).xpect_eq(ago(2));
	}
}
