//! [`TelegramPosts`], what is said, asked for as it is.
use crate::link::*;
use crate::prelude::*;
use beet::exports::futures_lite::future;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// The bot's queue of [updates](https://core.telegram.org/bots/api#getting-updates),
/// which asking past one confirms, so none is asked past until it has landed.
#[derive(Clone)]
pub(crate) struct TelegramPosts(pub TelegramLink);

/// Where to read the queue from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TelegramCursor {
	/// The one after the last update there was, zero before there was one.
	next: i64,
	/// When that came.
	heard: Timestamp,
}

impl TelegramCursor {
	/// How long Telegram keeps an update.
	const KEPT: Duration = Duration::from_secs(24 * 60 * 60);

	fn parse(cursor: &ChangeCursor) -> Result<Self> {
		cursor
			.as_str()
			.split_once('@')
			.and_then(|(next, heard)| {
				Self {
					next: next.parse().ok()?,
					heard: Timestamp::from_secs(heard.parse().ok()?),
				}
				.xsome()
			})
			.ok_or_else(|| {
				bevyhow!("`{}` is no place in a bot's queue", cursor.as_str())
			})
	}

	fn write(&self) -> ChangeCursor {
		ChangeCursor::new(format!(
			"{}@{}",
			self.next,
			self.heard.millis() / 1000
		))
	}

	/// The update to ask from, `None` for the oldest that waits.
	///
	/// "If there are no new updates for at least a week, then the identifier of
	/// the next update will be chosen randomly", from
	/// <https://core.telegram.org/bots/api#update>, and one below the number
	/// asked from would be confirmed unread. So after two days with none the
	/// number is left out, when the queue has long let go of all that were read.
	fn offset(&self, now: Timestamp) -> Option<i64> {
		let quiet = now.millis() - self.heard.millis();
		(self.next > 0 && quiet < 2 * Self::KEPT.as_millis() as i64)
			.then_some(self.next)
	}
}

impl TelegramPosts {
	/// The word `watch` names it by.
	pub const RESOURCE: &'static str = "posts";
	/// The kinds of update asked for, a button, a reaction and the rest being
	/// nothing said.
	pub const UPDATES: [&'static str; 4] = [
		"message",
		"edited_message",
		"channel_post",
		"edited_channel_post",
	];
	/// The most updates one request answers.
	const PAGE: usize = 100;
	/// How long Telegram holds a request with nothing to answer, and how long
	/// until the connection is given up on.
	const HELD: Duration = Duration::from_secs(50);
	const LONGEST: Duration = Duration::from_secs(58);

	/// What waits from `cursor`, `held` until something does, by
	/// <https://core.telegram.org/bots/api#getupdates>.
	async fn updates(
		&self,
		cursor: TelegramCursor,
		limit: usize,
		held: Duration,
	) -> Result<Vec<Json>> {
		let mut arguments = json!({
			"limit": limit,
			"timeout": held.as_secs(),
			"allowed_updates": Self::UPDATES,
		});
		if let Some(offset) = cursor.offset(Timestamp::now()) {
			arguments["offset"] = offset.into();
		}
		self.0
			.client()
			.call("getUpdates", &arguments, Resend::Safe)
			.await
	}

	/// The future `Send` on every target, a js timer being polled only on the
	/// thread that made it.
	async fn sleep(duration: Duration) {
		let wait = time_ext::sleep(duration);
		cfg_if! {
			if #[cfg(target_arch = "wasm32")] {
				beet::exports::SendWrapper::new(wait).await;
			} else {
				wait.await;
			}
		}
	}
}

impl ProductProvider for TelegramPosts {
	fn id(&self) -> &'static str { Telegram::ID }
	fn describe(&self) -> String { format!("{} posts", self.0.describe()) }
}

impl ChangeFeedProvider for TelegramPosts {
	fn lacks(&self, ability: ChangeAbility) -> Option<&'static str> {
		match ability {
			ChangeAbility::Removals => {
				Some("no update tells of a message somebody deleted")
			}
			ChangeAbility::Lists => {
				Some("a queue forgets what was read, and no call reads a chat")
			}
			ChangeAbility::Acknowledges => {
				Some("asking past an update is what confirms it")
			}
			ChangeAbility::Waits => None,
			ChangeAbility::PollsBesideHook => Some(
				"`getUpdates` \"will not work if an outgoing webhook is set up\"",
			),
		}
	}

	fn resource(&self) -> SmolStr { Self::RESOURCE.into() }

	fn scope(&self) -> Reply<SmolStr> {
		let link = self.0.clone();
		Box::pin(
			async move { SmolStr::from(link.me().await?.id.to_string()).xok() },
		)
	}

	fn interval(&self) -> Duration { Duration::from_secs(60) }

	fn retention(&self) -> Option<Duration> { Some(TelegramCursor::KEPT) }

	/// From the oldest that waits: the queue is this bot's alone, so nobody has
	/// answered what is in it.
	fn start(&self) -> Reply<ChangeCursor> {
		Box::pin(async move {
			TelegramCursor {
				next: 0,
				heard: Timestamp::now(),
			}
			.write()
			.xok()
		})
	}

	fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
		let this = self.clone();
		Box::pin(async move {
			let from = TelegramCursor::parse(&cursor)?;
			let updates =
				this.updates(from, Self::PAGE, Duration::ZERO).await?;
			let last = updates.iter().filter_map(TelegramLink::number).max();
			let more = updates.len() == Self::PAGE;
			let cursor = match last {
				Some(last) => TelegramCursor {
					next: last + 1,
					heard: Timestamp::now(),
				}
				.write(),
				None => cursor,
			};
			ChangePoll::Changes {
				changes: this.0.changes(updates).await?,
				cursor,
				more,
			}
			.xok()
		})
	}

	/// The one it answers with is asked for again by the next poll, being
	/// confirmed by neither.
	fn wait(&self, cursor: ChangeCursor) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let from = TelegramCursor::parse(&cursor)?;
			let told = async {
				this.updates(from, 1, Self::HELD).await?;
				OK
			};
			let given_up = async {
				Self::sleep(Self::LONGEST).await;
				OK
			};
			future::or(told, given_up).await
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// An update numbered below the one asked from is never confirmed unread.
	#[beet::test]
	fn a_quiet_queue_is_read_from_its_start() {
		let day = 24 * 60 * 60;
		let cursor = TelegramCursor::parse(&ChangeCursor::new(format!(
			"10001@{}",
			10 * day
		)))
		.unwrap();
		cursor.write().as_str().xpect_eq("10001@864000");
		cursor
			.offset(Timestamp::from_secs(11 * day))
			.xpect_eq(Some(10_001));
		cursor.offset(Timestamp::from_secs(12 * day)).xpect_none();
		// nor is one asked from before there was any
		TelegramCursor { next: 0, ..cursor }
			.offset(Timestamp::from_secs(10 * day))
			.xpect_none();
		TelegramCursor::parse(&ChangeCursor::new("10001")).xpect_err();
	}
}
