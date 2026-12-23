//! [`DiscordPosts`], what was said while the gateway was closed.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The messages of every channel the bot can read, asked for.
///
/// Every id of Discord's holds the time it was made, so one id is where every
/// channel was read to. A channel says the last message it holds, so only one
/// with something new is read.
#[derive(Clone)]
pub(crate) struct DiscordPosts {
	link: DiscordLink,
	/// Where [`DiscordCommands`] may stand.
	tag: AsyncEntity,
}

impl DiscordPosts {
	/// The word `watch` names it by.
	pub const RESOURCE: &'static str = "posts";
	const PAGE: u16 = 100;
	/// How long a message may take to be told of, so a poll begins no nearer to
	/// now than this. One read twice is dropped by its id.
	const OVERLAP: Duration = Duration::from_secs(10);

	pub fn new(link: DiscordLink, tag: AsyncEntity) -> Self {
		Self { link, tag }
	}

	/// Every channel of a guild somebody may have written in.
	async fn channels(&self) -> Result<Vec<Channel>> {
		let http = self.link.http();
		// 1. the guilds, however many
		let mut guilds = Vec::new();
		loop {
			let mut request = GetCurrentUserGuilds::new().limit(200);
			if let Some(last) = guilds.last() {
				request = request.after(*last);
			}
			let page = http.send(request).await?;
			let is_last = page.len() < 200;
			guilds.extend(page.into_iter().map(|guild| guild.id));
			if is_last {
				break;
			}
		}
		// 2. their channels, and the threads not archived
		let mut channels = Vec::new();
		for guild in guilds {
			let mut held = http.send(GetGuildChannels::new(guild)).await?;
			held.extend(http.send(GetActiveThreads::new(guild)).await?.threads);
			self.link.remember(Some(guild), held.iter().cloned());
			channels
				.extend(held.into_iter().filter(|channel| {
					DiscordLink::is_written_in(channel.kind)
				}));
		}
		channels.xok()
	}

	/// The last message any of `channels` says it holds.
	fn newest<'a>(channels: impl IntoIterator<Item = &'a Channel>) -> u64 {
		channels
			.into_iter()
			.filter_map(|channel| channel.last_message_id)
			.map(Id::get)
			.max()
			.unwrap_or_default()
	}

	/// Where the poll after one from `cursor` begins, `newest` being the last
	/// message there was: at it once it is old enough that none before it is
	/// still to be told of, so a message is not read for good in a quiet guild.
	fn next(cursor: u64, newest: u64, now: Timestamp) -> u64 {
		let overlap = Self::OVERLAP.as_millis() as i64;
		let told = Timestamp::from_millis(now.millis() - overlap);
		cursor.max(newest.min(DiscordIds::at(told)))
	}

	/// What was said in `channel` after `cursor`, to its end.
	async fn after(
		&self,
		channel: Id<ChannelMarker>,
		cursor: u64,
		prefix: Option<&str>,
	) -> Result<Vec<Change>> {
		let mut changes = Vec::new();
		let mut after = cursor.max(1);
		loop {
			let messages = self
				.link
				.http()
				.send(
					GetChannelMessages::new(channel)
						.after(Id::new(after))
						.limit(Self::PAGE),
				)
				.await;
			let messages = match messages {
				Ok(messages) => messages,
				// one it may not read, or gone since, stops no other
				Err(err) if Self::is_closed(&err) => {
					debug!("the channel {channel} was not read: {err}");
					break;
				}
				Err(err) => return Err(err),
			};
			// told newest first, and landed in the order they were said
			for message in messages.iter().rev() {
				changes.extend(
					self.link
						.change(message, prefix, PostEvent::Posted)
						.await?,
				);
			}
			let newest = messages.iter().map(|message| message.id.get()).max();
			match newest.filter(|_| messages.len() == Self::PAGE as usize) {
				Some(newest) if newest > after => after = newest,
				_ => break,
			}
		}
		changes.xok()
	}

	/// Whether `err` is of a channel the bot may not read, or one gone.
	pub fn is_closed(err: &BevyError) -> bool {
		err.downcast_ref::<ApiError>().is_some_and(|err| {
			matches!(
				err.failure.kind,
				ApiFailureKind::Forbidden | ApiFailureKind::NotFound
			)
		})
	}
}

impl ProductProvider for DiscordPosts {
	fn id(&self) -> &'static str { Discord::ID }
	fn describe(&self) -> String {
		format!("discord `{}` posts", self.link.account())
	}
}

impl ChangeFeedProvider for DiscordPosts {
	fn lacks(&self, ability: ChangeAbility) -> Option<&'static str> {
		match ability {
			ChangeAbility::Removals => {
				Some("a channel is read as it stands, telling of no deletion")
			}
			ChangeAbility::Lists => Some(
				"every message of every channel is no list to read in a sweep",
			),
			ChangeAbility::Acknowledges => {
				Some("a channel is no queue, and is read from an id")
			}
			ChangeAbility::Waits => {
				Some("the gateway says when, and a request is answered at once")
			}
			ChangeAbility::PollsBesideHook => None,
		}
	}

	fn resource(&self) -> SmolStr { Self::RESOURCE.into() }

	fn scope(&self) -> Reply<SmolStr> {
		let this = self.clone();
		Box::pin(async move {
			this.link
				.me()
				.await?
				.user_id()
				.to_string()
				.xmap(SmolStr::from)
				.xok()
		})
	}

	fn interval(&self) -> Duration { Duration::from_secs(60) }

	/// By Discord's clock where anything was ever said, else by this one.
	fn start(&self) -> Reply<ChangeCursor> {
		let this = self.clone();
		Box::pin(async move {
			let newest = match Self::newest(&this.channels().await?) {
				0 => DiscordIds::at(Timestamp::now()),
				newest => newest,
			};
			ChangeCursor::new(newest.to_string()).xok()
		})
	}

	fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
		let this = self.clone();
		Box::pin(async move {
			let cursor = cursor.as_str().parse::<u64>().map_err(|_| {
				bevyhow!("`{}` is no cursor of Discord's", cursor.as_str())
			})?;
			let prefix = DiscordCommands::prefix(&this.tag).await;
			// 1. where the next begins, settled by what was there before
			// anything is read, so nothing said meanwhile is passed over
			let channels = this.channels().await?;
			let directs = this.link.directs();
			let newest = Self::newest(&channels).max(Self::newest(&directs));
			let next = Self::next(cursor, newest, Timestamp::now());
			// 2. each channel with something new, and each direct one, of which
			// Discord says nothing
			let unread = channels
				.iter()
				.filter(|channel| Self::newest([*channel]) > cursor)
				.chain(&directs);
			let mut changes = Vec::new();
			for channel in unread {
				changes.extend(
					this.after(channel.id, cursor, prefix.as_deref()).await?,
				);
			}
			ChangePoll::last(changes, ChangeCursor::new(next.to_string())).xok()
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// The last message is read again while others may yet be told of, and
	/// never once they are.
	#[beet::test]
	fn a_quiet_guild_is_read_no_more() {
		let now = Timestamp::from_secs(1_700_000_000);
		let ago = |secs: i64| {
			DiscordIds::at(Timestamp::from_secs(1_700_000_000 - secs))
		};
		(DiscordPosts::next(ago(60), ago(1), now) < ago(1)).xpect_true();
		DiscordPosts::next(ago(60), ago(30), now).xpect_eq(ago(30));
		// nor does it ever go back
		DiscordPosts::next(ago(2), ago(1), now).xpect_eq(ago(2));
	}
}
