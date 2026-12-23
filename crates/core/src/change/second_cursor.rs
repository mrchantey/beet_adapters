//! [`SecondCursor`], a feed's place where its vendor tells times in seconds.
use crate::prelude::*;
use beet::prelude::*;

/// A cursor that is a second, everything in it or after being read again: for a
/// listing whose times are whole seconds, several of its items sharing one. An
/// item read twice is dropped by its id.
pub struct SecondCursor;

impl SecondCursor {
	/// How long an item may take to show, so a poll begins no nearer to now
	/// than this.
	const OVERLAP: i64 = 10;

	/// From now.
	pub fn start() -> ChangeCursor { Self::write(Timestamp::now()) }

	pub fn read(cursor: &ChangeCursor) -> Result<Timestamp> {
		cursor
			.as_str()
			.parse::<i64>()
			.map(Timestamp::from_secs)
			.map_err(|_| bevyhow!("`{}` is no time", cursor.as_str()))
	}

	pub fn write(time: Timestamp) -> ChangeCursor {
		ChangeCursor::new(time.secs().to_string())
	}

	/// Where the poll after one from `cursor` begins, `newest` being the time of
	/// the last item there was: past it once nothing before it is still to show.
	/// `now` is taken before anything is read, so nothing made meanwhile is
	/// passed over.
	pub fn next(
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
}

#[cfg(test)]
mod test {
	use super::*;

	/// The last item is read again while others may yet show, and never once
	/// they have.
	#[beet::test]
	fn a_quiet_feed_is_read_no_more() {
		let now = Timestamp::from_secs(1_700_000_000);
		let ago = |secs: i64| Timestamp::from_secs(1_700_000_000 - secs);
		let next =
			|cursor, newest| SecondCursor::next(ago(cursor), newest, now);
		next(60, Some(ago(1))).xpect_eq(ago(10));
		next(60, Some(ago(30))).xpect_eq(ago(29));
		next(29, None).xpect_eq(ago(29));
		// nor does it ever go back
		next(2, Some(ago(1))).xpect_eq(ago(2));
	}
}
