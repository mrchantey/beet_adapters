//! [`LettingPosts`], what guests write, watched for in the inbox.
use super::letting_threads::*;
use crate::prelude::*;
use beet::exports::futures_lite::StreamExt;
use beet::exports::futures_lite::future;
use beet::prelude::*;

/// The inbox watched, a thread whose row is not as it was being opened for what
/// is new in it.
#[derive(Clone)]
pub(super) struct LettingPosts(pub LettingSite);

/// How the inbox was, which is its cursor. It holds ids and digests, nothing of
/// what anybody said.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct InboxCursor {
	/// When the feed began, in milliseconds since the epoch.
	since: i64,
	/// When it last read everything, in the same.
	read: i64,
	/// The threads it knows, the last written in first.
	threads: Vec<ThreadMark>,
}

/// How far one thread was read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct ThreadMark {
	id: SmolStr,
	/// A digest of its row in the inbox.
	row: u32,
	/// The last thing there was in it, `None` until it is opened.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	last: Option<LastSaid>,
}

/// The last of what was said in a thread, which is read on from there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct LastSaid {
	/// When, in milliseconds since the epoch.
	sent: i64,
	/// Everything read of that time, a site telling none closer than its minute.
	keys: Vec<SmolStr>,
}

impl InboxCursor {
	/// The most threads remembered, one past them being read from when the feed
	/// began.
	const MOST: usize = 200;

	/// Times are shown to the minute, so one is as old as its minute.
	const MINUTE: i64 = 60_000;

	/// How far before the last read a thread not known is read from, the site's
	/// clock being another. What is told twice so lands once.
	const HOUR: i64 = 60 * Self::MINUTE;

	/// When what is new in the thread `id` was said, at the earliest.
	fn began(&self, id: &str) -> Timestamp {
		let since = match self.mark(id) {
			Some(ThreadMark {
				last: Some(last), ..
			}) => last.sent,
			Some(_) => self.since,
			// it was read to its end before it was forgotten, if ever it was
			None => self.read - Self::HOUR,
		}
		.max(self.since);
		Timestamp::from_millis(since - since.rem_euclid(Self::MINUTE))
	}

	fn mark(&self, id: &str) -> Option<&ThreadMark> {
		self.threads.iter().find(|mark| mark.id == id)
	}

	/// The rows that are not as they were.
	fn changed<'a>(
		&self,
		rows: &'a [(SmolStr, SiteRow)],
	) -> Vec<&'a (SmolStr, SiteRow)> {
		rows.iter()
			.filter(|(id, row)| {
				self.mark(id)
					.is_none_or(|mark| mark.row != ThreadMark::digest(row))
			})
			.collect()
	}

	/// These marks before those there were, everything having been read `now`.
	fn with(self, mut seen: Vec<ThreadMark>, now: Timestamp) -> Self {
		for mark in self.threads {
			if !seen.iter().any(|seen| seen.id == mark.id) {
				seen.push(mark);
			}
		}
		seen.truncate(Self::MOST);
		Self {
			threads: seen,
			read: now.millis(),
			..self
		}
	}

	fn read(cursor: &ChangeCursor) -> Option<Self> {
		serde_json::from_str(cursor.as_str()).ok()
	}
	fn write(&self) -> Result<ChangeCursor> {
		ChangeCursor::new(serde_json::to_string(self)?).xok()
	}
}

impl ThreadMark {
	fn new(id: &str, row: &SiteRow, last: Option<LastSaid>) -> Self {
		Self {
			id: id.into(),
			row: Self::digest(row),
			last,
		}
	}

	/// What was last said there and when. Never whether it was read, which
	/// opening it changes.
	fn digest(row: &SiteRow) -> u32 {
		let said = [row.text("preview"), row.text("time")].join("\u{1f}");
		digest_ext::stable_u64(said.as_bytes()) as u32
	}
}

/// A thread that did not read.
struct UnreadThread {
	error: BevyError,
	/// Whether the site says there is none, any other fault being one every
	/// thread may have.
	is_gone: bool,
}

impl LettingPosts {
	/// How long a wait lasts whether or not anything arrives.
	const WAIT: Duration = Duration::from_secs(50);

	/// What was said in the thread `id` since it was last read, and the last
	/// thing there is in it, or why that one thread did not read.
	///
	/// # Errors
	/// Errors where it is of no one thread, ie a sign in.
	async fn arrived(
		&self,
		id: &str,
		row: &SiteRow,
		cursor: &InboxCursor,
	) -> Result<Result<(Vec<Change>, ThreadMark), UnreadThread>> {
		let error = match self.read_on(id, row, cursor).await {
			Ok(arrived) => return Ok(arrived).xok(),
			Err(error) => error,
		};
		let is_gone = error
			.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.kind == ApiFailureKind::NotFound);
		let has_changed = matches!(
			error.downcast_ref::<BrowserError>(),
			Some(BrowserError::SiteChanged { .. })
		);
		match is_gone || has_changed {
			true => Err(UnreadThread { error, is_gone }).xok(),
			false => Err(error),
		}
	}

	async fn read_on(
		&self,
		id: &str,
		row: &SiteRow,
		cursor: &InboxCursor,
	) -> Result<(Vec<Change>, ThreadMark)> {
		let threads = LettingThreads(self.0.clone());
		let thread = VendorThread {
			id: VendorThreadId::from_parts(&[id])?,
			name: row.get("guest").map(SmolStr::new),
			kind: VendorThreadKind::Direct,
		};
		let last = cursor.mark(id).and_then(|mark| mark.last.clone());
		let began = cursor.began(id);
		let mut newest = None::<LastSaid>;
		let mut before = None;
		// what is new, the newest first
		let mut found = Vec::new();
		'pages: loop {
			let SaidRows { rows, keys } =
				threads.read(&thread.id, before).await?;
			let posts = rows
				.iter()
				.zip(&keys)
				.map(|(row, key)| threads.post(&thread.id, key, row))
				.collect::<Vec<_>>();
			// one that does not read is told of, and none that does is a site
			// that changed
			let is_read = posts.iter().any(|post| matches!(post, Ok(Some(_))));
			before = keys.first().cloned();
			for (post, key) in posts.into_iter().zip(&keys).rev() {
				match post {
					Ok(None) => {}
					Ok(Some(post)) => {
						let sent = post.sent.millis();
						let newest = newest.get_or_insert_with(|| LastSaid {
							sent,
							keys: Vec::new(),
						});
						if newest.sent == sent {
							newest.keys.push(key.clone());
						}
						if post.sent < began {
							break 'pages;
						}
						// what came between two of one minute is still new
						let is_told = last
							.as_ref()
							.is_some_and(|last| last.keys.contains(key));
						if !is_told {
							found.push(Ok(post));
						}
					}
					Err(err) if !is_read => return Err(err),
					Err(err) => found.push(Err((key.clone(), err))),
				}
			}
			if before.is_none() {
				break;
			}
		}
		let changes = found
			.into_iter()
			.rev()
			// what the host's own side said is no arrival
			.filter(|post| {
				!post.as_ref().is_ok_and(|post| {
					post.author.kind() == ThreadActorKind::Agent
				})
			})
			.map(|post| match post {
				Ok(post) => {
					let id =
						SmolStr::from(format!("{}:{}", thread.id, post.id));
					PostArrival {
						product: self.id().into(),
						account: self.0.account.clone(),
						thread: thread.clone(),
						event: PostEvent::Posted(post),
						addressed: true,
					}
					.into_change(id)
				}
				Err((key, err)) => Change::unread(
					self.resource(),
					format!("{}:{key}", thread.id),
					err.to_string(),
				),
			})
			.collect();
		(changes, ThreadMark::new(id, row, newest.or(last))).xok()
	}

	/// Answers once a row of the inbox comes or changes, straight away where one
	/// is not as `cursor` has it.
	async fn changes(&self, cursor: Option<InboxCursor>) -> Result {
		let rows = self.0.inbox(None, self.0.every).await?;
		if cursor.is_none_or(|cursor| !cursor.changed(&rows).is_empty()) {
			return OK;
		}
		let names = &self.0.pages.inbox;
		let url = names.path.url(&self.0.home, "");
		let (mut watched, there) = self
			.0
			.site
			.with_page(url, async |page| {
				for selector in &names.threads.selectors {
					let there = page.locate(*selector).await?;
					if !there.is_empty() {
						let watched = page.watch(*selector).await?;
						return (watched, there).xok();
					}
				}
				// no thread yet, so the first there is
				let selector = names.threads.selectors[0];
				(page.watch(selector).await?, Vec::new()).xok()
			})
			.await?;
		// the rows there already are told of first
		while let Some(change) = watched.next().await {
			let change = change?;
			let is_known = matches!(&change, PageChange::Added(node)
				if there.iter().any(|row| row.node() == node));
			if !is_known {
				return OK;
			}
		}
		// the tab was closed, so the next poll opens one
		OK
	}
}

impl ProductProvider for LettingPosts {
	fn id(&self) -> &'static str { self.0.site.product() }
	fn describe(&self) -> String { self.0.describe() }
}

impl ChangeFeedProvider for LettingPosts {
	fn lacks(&self, ability: ChangeAbility) -> Option<&'static str> {
		match ability {
			ChangeAbility::Waits | ChangeAbility::PollsBesideHook => None,
			ChangeAbility::Removals => {
				Some("a thread is read as it stands, telling of no removal")
			}
			ChangeAbility::Lists => Some(
				"every message of every thread is no list to read in a sweep, \
				 each thread being opened to read it",
			),
			ChangeAbility::Acknowledges => {
				Some("an inbox is no queue, and a thread opened is one read")
			}
		}
	}

	fn resource(&self) -> SmolStr { "posts".into() }

	fn scope(&self) -> Reply<SmolStr> {
		// its pages say of nobody whose they are
		let scope = self.0.home.authority().unwrap_or_default().into();
		Box::pin(async move { SmolStr::xok(scope) })
	}

	fn interval(&self) -> Duration { self.0.every }

	fn start(&self) -> Reply<ChangeCursor> {
		let this = self.clone();
		Box::pin(async move {
			let now = Timestamp::now().millis();
			// every thread it is to know, so one never seen is a new one
			let mut threads = Vec::new();
			let mut after = None;
			while threads.len() < InboxCursor::MOST {
				let rows =
					this.0.inbox(after.as_deref(), Duration::ZERO).await?;
				let Some((last, _)) = rows.last() else {
					break;
				};
				after = Some(last.clone());
				threads.extend(
					rows.iter().map(|(id, row)| ThreadMark::new(id, row, None)),
				);
			}
			threads.truncate(InboxCursor::MOST);
			InboxCursor {
				since: now,
				read: now,
				threads,
			}
			.write()
		})
	}

	fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
		let this = self.clone();
		Box::pin(async move {
			let Some(cursor) = InboxCursor::read(&cursor) else {
				return ChangePoll::Expired.xok();
			};
			let now = Timestamp::now();
			// 1. the rows that changed, a page of nothing else being followed by
			// the next
			let mut rows = this.0.inbox(None, this.0.every).await?;
			let mut read = rows.clone();
			while !read.is_empty() && cursor.changed(&read).len() == read.len()
			{
				let after = read.last().map(|(id, _)| id.clone());
				read = this.0.inbox(after.as_deref(), this.0.every).await?;
				rows.extend(read.iter().cloned());
			}
			// 2. what is new in each, the thread written in first told first
			let changed = cursor.changed(&rows);
			let mut read = Vec::new();
			for (id, row) in changed.into_iter().rev() {
				read.push((id, row, this.arrived(id, row, &cursor).await?));
			}
			// 3. where none reads, it is no thread that is at fault, and else
			// one that did not may only have been slow
			let is_any_read = read.iter().any(|(.., arrived)| match arrived {
				Ok(_) => true,
				Err(unread) => unread.is_gone,
			});
			let mut seen = Vec::new();
			let mut changes = Vec::new();
			for (id, row, arrived) in read {
				let arrived = match arrived {
					Err(unread) if !is_any_read => return Err(unread.error),
					Err(unread) if !unread.is_gone => {
						this.arrived(id, row, &cursor).await?
					}
					arrived => arrived,
				};
				let mark = match arrived {
					Ok((arrived, mark)) => {
						changes.extend(arrived);
						mark
					}
					// passed over, to be read from where it was once more is
					// said in it
					Err(unread) => {
						let last = LastSaid {
							sent: cursor.began(id).millis(),
							keys: cursor
								.mark(id)
								.and_then(|mark| mark.last.clone())
								.map(|last| last.keys)
								.unwrap_or_default(),
						};
						let mark = ThreadMark::new(id, row, Some(last));
						changes.push(Change::unread(
							this.resource(),
							format!("{id}:{:08x}", mark.row),
							unread.error.to_string(),
						));
						mark
					}
				};
				seen.insert(0, mark);
			}
			ChangePoll::last(changes, cursor.with(seen, now).write()?).xok()
		})
	}

	fn wait(&self, cursor: ChangeCursor) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let ended = async {
				time_ext::sleep(Self::WAIT).await;
				OK
			};
			future::or(this.changes(InboxCursor::read(&cursor)), ended).await
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn row(preview: &str) -> SiteRow {
		serde_json::from_value(serde_json::json!({ "preview": [preview] }))
			.unwrap()
	}

	fn mark(id: &str) -> ThreadMark { ThreadMark::new(id, &row("hello"), None) }

	#[beet::test]
	fn knows_the_threads_last_written_in() {
		let cursor = InboxCursor {
			since: 90_000,
			read: 90_000,
			threads: vec![mark("a"), mark("b")],
		};
		// as old as the minute it began in
		cursor.began("a").xpect_eq(Timestamp::from_millis(60_000));
		let rows = [
			("a".into(), row("hello")),
			("b".into(), row("bye")),
			("c".into(), row("hello")),
		];
		cursor
			.changed(&rows)
			.iter()
			.map(|(id, _)| id.as_str())
			.collect::<Vec<_>>()
			.xpect_eq(vec!["b", "c"]);
		let read = ThreadMark {
			last: Some(LastSaid {
				sent: 200_000,
				keys: vec!["7".into()],
			}),
			..mark("b")
		};
		let later = Timestamp::from_millis(90_000 + 3 * InboxCursor::HOUR);
		let cursor = cursor.with(vec![read.clone()], later);
		cursor.began("b").xpect_eq(Timestamp::from_millis(180_000));
		cursor.threads.xpect_eq(vec![read, mark("a")]);
		// and forgets the oldest
		let many = (0..InboxCursor::MOST)
			.map(|index| mark(&index.to_string()))
			.collect();
		let cursor = InboxCursor {
			since: 0,
			read: 0,
			threads: vec![mark("a")],
		}
		.with(many, later);
		cursor.threads.len().xpect_eq(InboxCursor::MOST);
		cursor.mark("a").xpect_none();
		// which was read, so is told from no earlier than that
		cursor
			.began("a")
			.xpect_eq(Timestamp::from_millis(60_000 + 2 * InboxCursor::HOUR));
	}
}
