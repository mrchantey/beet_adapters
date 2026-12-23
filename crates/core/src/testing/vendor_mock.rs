//! [`VendorMock`], a vendor written from its documentation.
use beet::prelude::*;

/// A vendor's API answered in memory, from its documentation, each reply's
/// page cited above it. Holds what was written, so a read answers it.
///
/// Its token endpoint is answered for it, by [`MockTransport`].
///
/// [`MockTransport`]: crate::testing::MockTransport
pub trait VendorMock: 'static + Send + Sync {
	/// Add the adapter's own plugin, so a scene finds its tags.
	fn install(&self, app: &mut App);
	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>>;
	/// The vendor's own reply for a refusal, in its own shape. `None` for one it
	/// never gives, whose check is skipped.
	fn refuse(
		&self,
		request: &Request,
		refusal: MockRefusal,
	) -> Option<Response>;
	/// Something happens at the vendor that nobody asked for through its API.
	fn happen(&self, event: MockEvent);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MockRefusal {
	LapsedToken,
	RefusedScope,
	Forbidden,
	/// Until `wait` from now, where the vendor says for how long.
	Throttled {
		wait: Duration,
	},
	QuotaSpent,
	NotFound,
	CursorExpired,
	Unavailable,
}

/// `resource` is a feed's word, ie a person writing for `posts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MockEvent {
	Arrives { resource: SmolStr },
	Changes { resource: SmolStr },
	Vanishes { resource: SmolStr },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MockFault {
	Refuse(MockRefusal),
	/// Do as asked, then lose the reply.
	LoseReply,
	/// Do as asked, then answer what the vendor does not document.
	Malformed,
}
