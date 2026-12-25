//! [`ChangeSocket`], a connection the vendor sends changes over.
use crate::prelude::*;
use beet::prelude::*;
use std::sync::Arc;

/// A connection the vendor sends over, ie Slack's Socket Mode.
///
/// It lands a change only under the id its feed gives it, and else wakes the
/// feed ([`ChangeFeed::wake`]), since a change told under two ids would be
/// handled twice.
pub trait ChangeSocket: ProductProvider {
	fn resource(&self) -> SmolStr;
	/// Land what arrives until the connection closes. Reopened by `Backoff`,
	/// the feed polled once each time to fill the gap, until it answers a
	/// [`WatchEnded`].
	fn run(&self, feed: ChangeFeed) -> Reply;
}

/// A socket and the feed it lands in, landed by a product on a child of its
/// tag.
#[derive(Clone, Component)]
pub struct ProductSocket {
	pub socket: Arc<dyn ChangeSocket>,
	pub feed: ChangeFeed,
}

impl ProductSocket {
	/// Which socket this is, the same for every clone.
	pub(super) fn identity(&self) -> usize {
		Arc::as_ptr(&self.socket).cast::<()>() as usize
	}
}

impl core::fmt::Debug for ProductSocket {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		write!(f, "ProductSocket({})", self.socket.describe())
	}
}
