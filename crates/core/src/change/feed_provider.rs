//! [`ChangeFeedProvider`], a resource whose changes are asked for.
use crate::prelude::*;
use beet::prelude::*;

/// The changes of one resource, asked for rather than sent.
pub trait ChangeFeedProvider: ProductProvider {
	/// What was tried for an ability the feed has not got.
	fn lacks(&self, ability: ChangeAbility) -> Option<&'static str>;
	/// The word `watch` names it by.
	fn resource(&self) -> SmolStr;
	/// The vendor's id for what it covers, ie an inbox, a tenant, or the bot a
	/// key belongs to, so a key swapped for another account's starts afresh.
	/// Asked once a run, its rows kept under the account, resource and scope.
	fn scope(&self) -> Reply<SmolStr>;
	/// How often to poll where the tag does not say and it cannot wait.
	fn interval(&self) -> Duration;
	/// How long the vendor keeps a change, `None` where it says itself that a
	/// cursor lapsed, or where none does.
	fn retention(&self) -> Option<Duration> { None }
	/// A cursor from now, or from the oldest thing waiting in a queue.
	fn start(&self) -> Reply<ChangeCursor>;
	/// The changes after `cursor`, confirming nothing past it.
	///
	/// Where a vendor lists newest first, read to its last page before
	/// answering, since a cursor never passes what has not landed. An item
	/// that will not parse is a [`Change::unread`], so it stops no other. A
	/// refusal that asking again cannot help is a [`WatchEnded`].
	fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll>;

	// ---- by ability ----

	/// The ids of every item now present. Needs [`ChangeAbility::Lists`].
	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<SmolStr>> {
		let _ = page;
		Unsupported::reply(self, ChangeAbility::Lists)
	}
	/// Tell a queue these have landed, `cursor` with them. Needs
	/// [`ChangeAbility::Acknowledges`].
	fn acknowledge(&self, cursor: ChangeCursor, changes: Vec<Change>) -> Reply {
		let _ = (cursor, changes);
		Unsupported::reply(self, ChangeAbility::Acknowledges)
	}
	/// Answers once something may have changed, and within a minute whether or
	/// not it has. Needs [`ChangeAbility::Waits`].
	fn wait(&self, cursor: ChangeCursor) -> Reply {
		let _ = cursor;
		Unsupported::reply(self, ChangeAbility::Waits)
	}
}

#[derive(Debug, Clone, PartialEq)]
pub enum ChangePoll {
	/// `cursor` is where to read from once `changes` have landed.
	Changes {
		changes: Vec<Change>,
		cursor: ChangeCursor,
		more: bool,
	},
	/// Only a resync catches up, or a fresh
	/// [`start`](ChangeFeedProvider::start) and a `Lost` where the feed cannot
	/// list.
	Expired,
}

impl ChangePoll {
	/// The last page there is for now.
	pub fn last(changes: Vec<Change>, cursor: ChangeCursor) -> Self {
		Self::Changes {
			changes,
			cursor,
			more: false,
		}
	}
}

#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, Reflect, Serialize, Deserialize,
)]
pub enum ChangeAbility {
	/// Reports removals, so a copy needs no sweep.
	Removals,
	Lists,
	/// Wants telling. A queue its next poll confirms does not.
	Acknowledges,
	Waits,
	/// Goes on answering `poll` while a hook is registered, as all but
	/// telegram do.
	PollsBesideHook,
}
