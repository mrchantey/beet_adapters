//! [`WatchEnded`], an answer that asking again cannot help.
use beet::prelude::*;

/// A vendor's answer that ends what asked for it, ie its app turned off,
/// where any other failure is asked again after a longer pause.
///
/// Answered by a feed, a hook or a socket, whose [`ChangeServer`] then asks no
/// more until somebody asks for `changes/poll` and is answered. `402 Payment
/// Required` ends a watch without this, whoever the vendor.
///
/// A refused credential is none, since a new one is read as soon as it is
/// kept, nor is a day's calls spent, since they come back.
///
/// [`ChangeServer`]: crate::prelude::ChangeServer
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct WatchEnded(pub String);

impl WatchEnded {
	/// `err`, as the end of a watch where it is a refusal `is_final` tells for
	/// one, ie by its vendor's code.
	pub fn by(
		err: BevyError,
		is_final: impl FnOnce(&ApiFailure) -> bool,
	) -> BevyError {
		match err.downcast_ref::<ApiError>() {
			Some(refusal) if is_final(&refusal.failure) => {
				Self(refusal.to_string()).into()
			}
			_ => err,
		}
	}

	/// Whether `err` ends what it was answered to.
	pub fn is(err: &BevyError) -> bool {
		err.downcast_ref::<Self>().is_some()
			|| err.downcast_ref::<ApiError>().is_some_and(|err| {
				err.failure.status == StatusCode::PAYMENT_REQUIRED.as_u16()
			})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn refused(status: u16, kind: ApiFailureKind) -> BevyError {
		ApiError {
			product: "shop".into(),
			action: "list orders".into(),
			failure: ApiFailure {
				kind,
				status,
				code: "why".into(),
				..default()
			},
		}
		.into()
	}

	/// Nothing that may pass by itself, nor a credential to be renewed, ends
	/// a watch.
	#[beet::test]
	fn ends_by_what_does_not_pass() {
		for kind in [ApiFailureKind::QuotaSpent, ApiFailureKind::Forbidden] {
			WatchEnded::is(&refused(402, kind)).xpect_true();
		}
		for (status, kind) in [
			(401, ApiFailureKind::Unauthorized),
			(403, ApiFailureKind::Forbidden),
			(429, ApiFailureKind::QuotaSpent),
			(429, ApiFailureKind::Throttled),
			(503, ApiFailureKind::Unavailable),
			(0, ApiFailureKind::Unavailable),
		] {
			WatchEnded::is(&refused(status, kind)).xpect_false();
		}
		WatchEnded::is(&bevyhow!("the connection was lost")).xpect_false();
	}

	#[beet::test]
	fn ends_by_a_vendors_code() {
		let by = |code: &'static str| {
			let err = refused(403, ApiFailureKind::Forbidden);
			WatchEnded::by(err, move |failure| failure.code == code)
		};
		let ended = by("why");
		WatchEnded::is(&ended).xpect_true();
		ended.to_string().xpect_contains("list orders");
		WatchEnded::is(&by("other")).xpect_false();
	}
}
