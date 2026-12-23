//! The rows a feed keeps in its package's tables: where it has read to, what
//! landed and waits to be sent, what was parked and what was ever seen.
use crate::prelude::*;
use beet::prelude::*;

/// A change nobody could handle, or what failed on its way back to a vendor,
/// shown by `changes/failed`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TypePath)]
pub struct ParkedChange {
	/// Names it for `changes/retry`.
	pub id: Tid,
	/// The key of the feed it came by.
	pub feed: SmolStr,
	pub change: Change,
	pub landed: Timestamp,
	pub parked: Timestamp,
	/// When it is let go of, and until when it may be retried, no longer than
	/// the receipt of what its handler did is kept.
	pub lapses: Timestamp,
	pub error: String,
	/// Whether `changes/retry` may send it again, false for what could not be
	/// read, and for what was never a change, ie a post that was not sent.
	pub retries: bool,
}

/// Where a product's webhook stands, a row for each product and account.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TypePath)]
pub struct HookRegistration {
	/// `<product>/<account>`.
	pub key: SmolStr,
	/// What the vendor was given to post to.
	pub url: Url,
	/// Whether the vendor holds it, false while it is being renewed or where
	/// that failed.
	pub stands: bool,
	/// When the vendor was last asked to hold it.
	pub asked: Timestamp,
	/// When the vendor ends it, `None` where it never does.
	pub lapses: Option<Timestamp>,
	pub last_delivery: Option<Timestamp>,
	/// Why it does not stand.
	pub error: Option<String>,
}

/// Where a feed has read to, and who is reading it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TypePath)]
pub(crate) struct FeedRow {
	pub feed: SmolStr,
	pub cursor: Option<ChangeCursor>,
	pub cursor_at: Option<Timestamp>,
	/// When the cursor is let go of, `None` where it is kept for good.
	pub lapses: Option<Timestamp>,
	pub last_pass: Option<Timestamp>,
	/// How many changes have ever landed.
	pub landed: u64,
	/// Whether somebody asked for a resync that has not finished.
	pub resync: bool,
	/// When rows no longer needed were last cleared.
	pub swept: Option<Timestamp>,
	pub reader: Option<RowLease>,
}

/// A change landed and not yet handled.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TypePath)]
pub(crate) struct WaitingChange {
	pub id: Tid,
	pub feed: SmolStr,
	pub change: Change,
	/// When it is let go of though nothing handled it, `None` for never.
	pub lapses: Option<Timestamp>,
	/// How many times its request failed.
	pub failures: u32,
	pub retry_at: Option<Timestamp>,
	pub claim: Option<RowLease>,
}

/// That a change landed, kept so that a repeat of it is dropped.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TypePath)]
pub(crate) struct SeenChange {
	pub key: SmolStr,
	pub at: Timestamp,
}

/// When posts of one person were taken in the last hour.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TypePath)]
pub(crate) struct AuthorPosts {
	pub key: SmolStr,
	pub taken: Vec<Timestamp>,
}

/// Who holds a row, and until when unless they renew it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct RowLease {
	pub holder: Tid,
	pub until: Timestamp,
}

impl RowLease {
	/// How long a crashed holder stops everybody else.
	const LASTS: Duration = Duration::from_secs(2 * 60);
	/// How often a live one renews it.
	const RENEWED: Duration = Duration::from_secs(40);

	fn new(holder: Tid) -> Self {
		Self {
			holder,
			until: Timestamp::from_millis(
				Timestamp::now().millis() + Self::LASTS.as_millis() as i64,
			),
		}
	}
	fn stands(lease: &Option<Self>) -> bool {
		lease
			.as_ref()
			.is_some_and(|lease| lease.until > Timestamp::now())
	}
	fn is_held_by(lease: &Option<Self>, holder: Tid) -> bool {
		lease.as_ref().is_some_and(|lease| lease.holder == holder)
	}
}

impl TableStoreRow for FeedRow {
	fn table_name() -> SmolStr { "change_feed".into() }
	fn key(&self) -> TableKey { self.feed.clone().into() }
}
impl TableStoreRow for WaitingChange {
	fn table_name() -> SmolStr { "change_waiting".into() }
	fn key(&self) -> TableKey { FeedRows::change_key(&self.feed, self.id) }
}
impl TableStoreRow for ParkedChange {
	fn table_name() -> SmolStr { "change_parked".into() }
	fn key(&self) -> TableKey { FeedRows::change_key(&self.feed, self.id) }
}
impl TableStoreRow for SeenChange {
	fn table_name() -> SmolStr { "change_seen".into() }
	fn key(&self) -> TableKey { self.key.clone().into() }
}
impl TableStoreRow for AuthorPosts {
	fn table_name() -> SmolStr { "change_author".into() }
	fn key(&self) -> TableKey { self.key.clone().into() }
}
impl TableStoreRow for HookRegistration {
	fn table_name() -> SmolStr { "change_hook".into() }
	fn key(&self) -> TableKey { self.key.clone().into() }
}

impl LapsingRow for ParkedChange {
	fn lapses(&self) -> Option<Timestamp> { Some(self.lapses) }
	#[cfg(any(test, feature = "testing"))]
	fn set_lapses(&mut self, lapses: Timestamp) { self.lapses = lapses; }
}
impl LapsingRow for WaitingChange {
	fn lapses(&self) -> Option<Timestamp> { self.lapses }
	#[cfg(any(test, feature = "testing"))]
	fn set_lapses(&mut self, lapses: Timestamp) { self.lapses = Some(lapses); }
}
/// Its cursor alone lapses, the pass after it being told that it did.
impl LapsingRow for FeedRow {
	fn lapses(&self) -> Option<Timestamp> { self.lapses }
	#[cfg(any(test, feature = "testing"))]
	fn set_lapses(&mut self, lapses: Timestamp) { self.lapses = Some(lapses); }
	fn remainder(self) -> Option<Self> {
		Self {
			cursor: None,
			cursor_at: None,
			lapses: None,
			..self
		}
		.xsome()
	}
}

/// An hour in milliseconds.
const HOUR: i64 = 60 * 60 * 1000;

/// What a reader lands beside its changes, refused where it has lost the feed.
#[derive(Clone)]
pub(crate) struct ReaderStep {
	pub reader: Tid,
	/// Where to read from once the changes have landed, `None` for a page of a
	/// resync, whose cursor lands with its last.
	pub cursor: Option<ChangeCursor>,
	/// Whether this ends the resync somebody asked for.
	pub ends_resync: bool,
}

/// The rows of one feed.
#[derive(Clone)]
pub(crate) struct FeedRows {
	tables: TableStore,
	/// `<product>/<account>/<resource>/<scope>`, each part one path segment.
	feed: SmolStr,
	/// `<product>/<account>`.
	hook: SmolStr,
	/// See [`ProductTag::KEPT`].
	kept: Option<Duration>,
}

impl FeedRows {
	/// Changes landed in one apply, each two writes beside the feed's own row,
	/// within the hundred a Dynamo batch takes.
	const BATCH: usize = 40;
	/// How often rows another process may have left are looked for.
	const LOOKED: Duration = Duration::from_secs(60);

	pub fn new(
		tables: TableStore,
		product: &str,
		account: &str,
		resource: &str,
		scope: &str,
	) -> Self {
		let hook = Self::hook_key(product, account);
		Self {
			feed: format!(
				"{hook}/{}/{}",
				Self::segment(resource),
				Self::segment(scope)
			)
			.into(),
			hook,
			tables,
			kept: None,
		}
	}

	/// Keep no row past `kept`, see [`ProductTag::KEPT`].
	pub fn with_kept(mut self, kept: Option<Duration>) -> Self {
		self.kept = kept;
		self
	}

	/// When what landed or was read at `since` is let go of though it is still
	/// of use, `None` for never.
	fn lapses(&self, since: Timestamp) -> Option<Timestamp> {
		self.kept.map(|kept| KeptRows::lapses(since, kept))
	}

	/// How long what is of no more use is kept, no handler's receipt being
	/// kept for longer unless its product says.
	fn kept(&self) -> Duration {
		self.kept
			.unwrap_or(CallReceipts::KEPT)
			.min(CallReceipts::KEPT)
	}

	pub fn key(&self) -> &SmolStr { &self.feed }

	pub fn hook_key(product: &str, account: &str) -> SmolStr {
		format!("{product}/{}", Self::segment(account)).into()
	}

	/// `text` as one path segment, so no part of a key runs into the next.
	fn segment(text: &str) -> String {
		text.replace('%', "%25").replace('/', "%2F")
	}

	fn change_key(feed: &str, id: Tid) -> TableKey {
		format!("{feed}/{id}").into()
	}

	/// Every key beneath this feed's, `0` being the character after `/`.
	fn beneath(&self) -> Scan {
		Scan::default()
			.from(format!("{}/", self.feed))
			.before(format!("{}0", self.feed))
	}

	// ---- the feed ----

	/// The feed's own row, a new one where it has none.
	pub async fn feed(&self) -> Result<FeedRow> {
		self.feed_with_cid().await?.0.xok()
	}

	async fn feed_with_cid(&self) -> Result<(FeedRow, Precondition)> {
		match self
			.tables
			.table::<FeedRow>()
			.get_with_cid(self.feed.clone())
			.await?
		{
			Some((row, cid)) => (row, Precondition::Matches(cid)),
			None => (
				FeedRow {
					feed: self.feed.clone(),
					cursor: None,
					cursor_at: None,
					lapses: None,
					last_pass: None,
					landed: 0,
					resync: false,
					swept: None,
					reader: None,
				},
				Precondition::Absent,
			),
		}
		.xok()
	}

	/// Change the feed's row with `func`, answering what it answers and
	/// writing nothing where that is `false`.
	async fn update(
		&self,
		func: impl Fn(&mut FeedRow) -> bool,
	) -> Result<bool> {
		let func = &func;
		ConflictRetry::default()
			.run(|| async move {
				let (mut row, precondition) = self.feed_with_cid().await?;
				if !func(&mut row) {
					return Ok(false);
				}
				self.tables
					.table::<FeedRow>()
					.put_if(row, precondition)
					.await?;
				Ok(true)
			})
			.await
	}

	/// Take the feed for `reader`, false where somebody else is reading it.
	pub async fn lock(&self, reader: Tid) -> Result<bool> {
		self.update(|row| {
			let free = !RowLease::stands(&row.reader);
			if free {
				row.reader = Some(RowLease::new(reader));
			}
			free
		})
		.await
	}

	pub async fn unlock(&self, reader: Tid) -> Result {
		self.update(|row| {
			let held = RowLease::is_held_by(&row.reader, reader);
			if held {
				row.reader = None;
			}
			held
		})
		.await?;
		OK
	}

	/// Run `work` as the feed's reader, renewing the lock until it ends and
	/// dropping it where the lock was lost.
	pub async fn reading<T>(
		&self,
		reader: Tid,
		work: impl Future<Output = Result<T>>,
	) -> Result<T> {
		Self::holding(work, || async move {
			self.update(|row| {
				let held = RowLease::is_held_by(&row.reader, reader);
				if held {
					row.reader = Some(RowLease::new(reader));
				}
				held
			})
			.await
		})
		.await
	}

	/// Run `work`, calling `renew` as often as a lease needs, and give it up
	/// once `renew` answers that another holds it.
	async fn holding<T, Fut>(
		work: impl Future<Output = Result<T>>,
		renew: impl Fn() -> Fut,
	) -> Result<T>
	where
		Fut: Future<Output = Result<bool>>,
	{
		beet::exports::futures_lite::future::or(work, async move {
			loop {
				time_ext::sleep(RowLease::RENEWED).await;
				match renew().await {
					Ok(true) => {}
					Ok(false) => bevybail!(
						"another process took this over, so it was left to it"
					),
					// it lapses by itself where this goes on failing
					Err(err) => warn!("a feed's lock was not renewed: {err}"),
				}
			}
		})
		.await
	}

	/// Ask the next reader to resync.
	pub async fn ask_resync(&self) -> Result {
		self.update(|row| {
			row.resync = true;
			true
		})
		.await?;
		OK
	}

	/// Record that `reader` read everything there was at `at`.
	pub async fn passed(&self, reader: Tid, at: Timestamp) -> Result {
		self.update(|row| {
			let held = RowLease::is_held_by(&row.reader, reader);
			if held {
				row.last_pass = Some(at);
			}
			held
		})
		.await?;
		self.sweep(at).await
	}

	/// Clear what is older than any retry, each day of thirty it is kept for.
	async fn sweep(&self, now: Timestamp) -> Result {
		let row = self.feed().await?;
		let every = self.kept() / 30;
		let due = row.swept.is_none_or(|swept| swept + every < now);
		if !due {
			return OK;
		}
		// by the next time all of these will have been kept long enough
		let oldest = now - (self.kept() - every);
		let seen = self.tables.table::<SeenChange>();
		let old = seen
			.scan_all(self.beneath())
			.await?
			.into_iter()
			.filter(|row| row.at < oldest)
			.map(|row| row.key())
			.collect::<Vec<_>>();
		for keys in old.chunks(Self::BATCH) {
			self.tables.expire(seen.spec(), keys.to_vec()).await?;
		}
		let authors = self.tables.table::<AuthorPosts>();
		let quiet = authors
			.scan_all(self.beneath())
			.await?
			.into_iter()
			.filter(|row| {
				row.taken.iter().all(|at| at.millis() < now.millis() - HOUR)
			})
			.map(|row| row.key())
			.collect::<Vec<_>>();
		for keys in quiet.chunks(Self::BATCH) {
			self.tables.expire(authors.spec(), keys.to_vec()).await?;
		}
		self.update(|row| {
			row.swept = Some(now);
			true
		})
		.await?;
		OK
	}

	// ---- landing ----

	/// Land `changes`, those already known dropped, and `step` with the last
	/// of them, so a cursor never passes what has not landed.
	pub async fn land(
		&self,
		changes: Vec<Change>,
		step: Option<ReaderStep>,
	) -> Result {
		if changes.is_empty() && step.is_none() {
			return OK;
		}
		let batches = match changes.is_empty() {
			true => vec![&changes[..]],
			false => changes.chunks(Self::BATCH).collect::<Vec<_>>(),
		};
		let last = batches.len() - 1;
		for (index, batch) in batches.into_iter().enumerate() {
			// only the last moves the cursor, every one by the reader alone
			let step = step.clone().map(|step| match index == last {
				true => step,
				false => ReaderStep {
					cursor: None,
					ends_resync: false,
					..step
				},
			});
			let step = &step;
			ConflictRetry::default()
				.run(|| self.land_batch(batch, step))
				.await?;
		}
		OK
	}

	async fn land_batch(
		&self,
		changes: &[Change],
		step: &Option<ReaderStep>,
	) -> Result {
		let now = Timestamp::now();
		let (mut row, precondition) = self.feed_with_cid().await?;
		// 1. the reader's step, refused where the feed is no longer theirs
		if let Some(step) = step {
			if !RowLease::is_held_by(&row.reader, step.reader) {
				bevybail!(
					"another process reads `{}` now, so nothing was landed",
					self.feed
				);
			}
			if let Some(cursor) = &step.cursor {
				row.cursor = Some(cursor.clone());
				row.cursor_at = Some(now);
				row.lapses = self.lapses(now);
			}
			row.resync &= !step.ends_resync;
		}
		// 2. the changes not seen before, once each
		let mut writes = Vec::new();
		let mut keys = HashSet::<SmolStr>::default();
		let seen = self.tables.table::<SeenChange>();
		for change in changes {
			let key = self.seen_key(change);
			if !keys.insert(key.clone()) || seen.exists(key.clone()).await? {
				continue;
			}
			row.landed += 1;
			writes.push(seen.put_write(
				SeenChange { key, at: now },
				Precondition::Absent,
			)?);
			writes.push(self.landed_write(change.clone(), now)?);
		}
		if writes.is_empty() && step.is_none() {
			return OK;
		}
		// 3. all of it or none
		writes.push(
			self.tables
				.table::<FeedRow>()
				.put_write(row, precondition)?,
		);
		self.tables.apply(writes).await
	}

	/// The row a new change waits in, or is parked in where it would not
	/// parse.
	fn landed_write(
		&self,
		change: Change,
		now: Timestamp,
	) -> Result<TableWrite> {
		let (id, feed) = (Tid::now(), self.feed.clone());
		match &change.event {
			ChangeEvent::Unread { error, .. } => {
				let error = error.clone();
				self.tables.table::<ParkedChange>().put_write(
					ParkedChange {
						id,
						feed,
						change,
						landed: now,
						parked: now,
						lapses: KeptRows::lapses(now, self.kept()),
						error,
						retries: false,
					},
					Precondition::Absent,
				)
			}
			_ => self.tables.table::<WaitingChange>().put_write(
				WaitingChange {
					id,
					feed,
					change,
					lapses: self.lapses(now),
					failures: 0,
					retry_at: None,
					claim: None,
				},
				Precondition::Absent,
			),
		}
	}

	/// Whether `change` has landed before.
	pub async fn has_seen(&self, change: &Change) -> Result<bool> {
		self.tables
			.table::<SeenChange>()
			.exists(self.seen_key(change))
			.await
	}

	/// Count one more post of `author`, false where `hourly` have been taken
	/// in the last hour.
	pub async fn take_post(&self, author: &str, hourly: u32) -> Result<bool> {
		let table = self.tables.table::<AuthorPosts>();
		let key = self.digest_key(author);
		let (table, key) = (&table, &key);
		ConflictRetry::default()
			.run(|| async move {
				let now = Timestamp::now();
				let (mut row, precondition) =
					match table.get_with_cid(key.clone()).await? {
						Some((row, cid)) => (row, Precondition::Matches(cid)),
						None => (
							AuthorPosts {
								key: key.clone(),
								taken: Vec::new(),
							},
							Precondition::Absent,
						),
					};
				row.taken.retain(|at| at.millis() > now.millis() - HOUR);
				if row.taken.len() >= hourly as usize {
					return Ok(false);
				}
				row.taken.push(now);
				table.put_if(row, precondition).await?;
				Ok(true)
			})
			.await
	}

	/// A digest, since a vendor's id may be of any length and characters.
	fn digest_key(&self, text: &str) -> SmolStr {
		format!("{}/{}", self.feed, Cid::raw(text.as_bytes())).into()
	}

	fn seen_key(&self, change: &Change) -> SmolStr {
		self.digest_key(&change.id)
	}

	// ---- sending ----

	/// How long until something of `waiting` can be sent, a minute at most,
	/// since another process may land something and stop.
	pub fn next_try(waiting: &[WaitingChange]) -> Duration {
		let now = Timestamp::now().millis();
		waiting
			.iter()
			.filter_map(|row| {
				let claimed = row.claim.as_ref().map(|claim| claim.until);
				row.retry_at.max(claimed)
			})
			.map(|at| (at.millis() - now).max(1000) as u64)
			.min()
			.map(Duration::from_millis)
			.unwrap_or(Self::LOOKED)
			.min(Self::LOOKED)
	}

	/// Everything not yet handled, in the order it landed.
	pub async fn waiting(&self) -> Result<Vec<WaitingChange>> {
		self.tables
			.table::<WaitingChange>()
			.scan_all(self.beneath())
			.await
	}

	/// The first of each item that is due and nobody's, in the order they
	/// landed. A post's item is its thread. What is about the whole feed waits for everything before it.
	pub fn ready(waiting: Vec<WaitingChange>) -> Vec<WaitingChange> {
		let now = Timestamp::now();
		let mut taken = HashSet::<SmolStr>::default();
		waiting
			.into_iter()
			.enumerate()
			.filter(|(index, row)| match row.change.event.item() {
				Some(item) => taken.insert(item.clone()),
				None => *index == 0,
			})
			.map(|(_, row)| row)
			.filter(|row| {
				row.retry_at.is_none_or(|at| at <= now)
					&& !RowLease::stands(&row.claim)
			})
			.collect()
	}

	/// Take `row` for `holder`, false where somebody else has it or has
	/// already handled it.
	pub async fn claim(
		&self,
		row: &WaitingChange,
		holder: Tid,
	) -> Result<bool> {
		self.settle(row, |row| {
			let free = !RowLease::stands(&row.claim);
			if free {
				row.claim = Some(RowLease::new(holder));
			}
			free
		})
		.await
	}

	/// Run `work` holding the claim on `row`.
	pub async fn claiming<T>(
		&self,
		row: &WaitingChange,
		holder: Tid,
		work: impl Future<Output = Result<T>>,
	) -> Result<T> {
		Self::holding(work, || async move {
			self.settle(row, |row| {
				let held = RowLease::is_held_by(&row.claim, holder);
				if held {
					row.claim = Some(RowLease::new(holder));
				}
				held
			})
			.await
		})
		.await
	}

	/// Change a waiting row with `func`, as [`update`](Self::update) does the
	/// feed's. False where it is gone.
	async fn settle(
		&self,
		row: &WaitingChange,
		func: impl Fn(&mut WaitingChange) -> bool,
	) -> Result<bool> {
		let table = self.tables.table::<WaitingChange>();
		let (table, func) = (&table, &func);
		ConflictRetry::default()
			.run(|| async move {
				let Some((mut row, cid)) =
					table.get_with_cid(row.key()).await?
				else {
					return Ok(false);
				};
				if !func(&mut row) {
					return Ok(false);
				}
				table.put_if(row, Precondition::Matches(cid)).await?;
				Ok(true)
			})
			.await
	}

	/// `row` was handled, so it waits no more.
	pub async fn finish(&self, row: &WaitingChange) -> Result {
		self.tables.table::<WaitingChange>().remove(row.key()).await
	}

	/// `row` failed: try it again at `retry_at`, or park it for `None`.
	pub async fn fail(
		&self,
		row: &WaitingChange,
		error: &str,
		retry_at: Option<Timestamp>,
	) -> Result {
		if retry_at.is_some() {
			self.settle(row, |row| {
				row.failures += 1;
				row.retry_at = retry_at;
				row.claim = None;
				true
			})
			.await?;
			return OK;
		}
		let waiting = self.tables.table::<WaitingChange>();
		let parked = ParkedChange {
			id: row.id,
			feed: row.feed.clone(),
			change: row.change.clone(),
			landed: row.id.timestamp(),
			parked: Timestamp::now(),
			lapses: KeptRows::lapses(row.id.timestamp(), self.kept()),
			error: error.into(),
			retries: true,
		};
		self.tables
			.apply(vec![
				waiting.remove_write(row.key(), Precondition::Any),
				self.tables
					.table::<ParkedChange>()
					.put_write(parked, Precondition::Any)?,
			])
			.await
	}

	// ---- what was parked ----

	/// Show `change` as failed, one that was never waiting.
	pub async fn park(&self, change: Change, error: String) -> Result {
		let now = Timestamp::now();
		self.tables
			.table::<ParkedChange>()
			.put(ParkedChange {
				id: Tid::now(),
				feed: self.feed.clone(),
				change,
				landed: now,
				parked: now,
				lapses: KeptRows::lapses(now, self.kept()),
				error,
				retries: false,
			})
			.await?;
		OK
	}

	pub async fn parked(&self) -> Result<Vec<ParkedChange>> {
		self.tables
			.table::<ParkedChange>()
			.scan_all(self.beneath())
			.await
	}

	/// Send a parked change again, false where this feed holds none of `id`.
	pub async fn retry(&self, id: Tid) -> Result<bool> {
		let table = self.tables.table::<ParkedChange>();
		let key = Self::change_key(&self.feed, id);
		let Some((parked, cid)) = table.get_with_cid(key.clone()).await? else {
			return Ok(false);
		};
		if !parked.retries {
			if let ChangeEvent::Unread { .. } = parked.change.event {
				bevybail!(
					"`{id}` could not be read, so there is nothing to send: \
					 once its adapter reads it, run `changes/resync`"
				);
			}
			bevybail!(
				"`{id}` is no change to handle again but something said that \
				 failed: say it again in its thread"
			);
		}
		if parked.has_lapsed() {
			bevybail!(
				"`{id}` landed on {}, and what its handler did then is no \
				 longer known, so it is not sent again",
				Date::from(parked.landed)
			);
		}
		self.tables
			.apply(vec![
				table.remove_write(key, Precondition::Matches(cid)),
				self.tables.table::<WaitingChange>().put_write(
					WaitingChange {
						id,
						feed: parked.feed,
						change: parked.change,
						lapses: self.lapses(parked.landed),
						failures: 0,
						retry_at: None,
						claim: None,
					},
					Precondition::Absent,
				)?,
			])
			.await?;
		Ok(true)
	}

	// ---- the hook ----

	pub async fn registration(&self) -> Result<Option<HookRegistration>> {
		Self::registration_of(&self.tables, &self.hook).await
	}

	pub async fn registration_of(
		tables: &TableStore,
		key: &str,
	) -> Result<Option<HookRegistration>> {
		tables.table::<HookRegistration>().get(key).await
	}

	pub async fn put_registration(
		tables: &TableStore,
		row: HookRegistration,
	) -> Result {
		tables.table::<HookRegistration>().put(row).await?;
		OK
	}

	pub async fn remove_registration(tables: &TableStore, key: &str) -> Result {
		tables.table::<HookRegistration>().remove(key).await
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn rows() -> FeedRows {
		FeedRows::new(
			TableStore::new(InMemoryTableStore::new()),
			"shop",
			"main",
			"orders",
			"a/b",
		)
	}

	fn change(item: &str, version: u32) -> Change {
		Change::changed("orders", item, version)
	}

	fn step(reader: Tid, cursor: &str) -> Option<ReaderStep> {
		Some(ReaderStep {
			reader,
			cursor: Some(ChangeCursor::new(cursor)),
			ends_resync: false,
		})
	}

	fn items(rows: &[WaitingChange]) -> Vec<&str> {
		rows.iter().map(|row| row.change.id.as_str()).collect()
	}

	/// A page past one batch, told twice, lands once and with its cursor.
	#[beet::test]
	async fn lands_once_with_its_cursor() {
		let rows = rows();
		let reader = Tid::now();
		rows.lock(reader).await.unwrap().xpect_true();
		let page = (0..100)
			.map(|index| change(&format!("o{index}"), 1))
			.collect::<Vec<_>>();
		rows.land(page.clone(), step(reader, "1")).await.unwrap();
		rows.land(page, step(reader, "2")).await.unwrap();
		rows.waiting().await.unwrap().len().xpect_eq(100);
		let feed = rows.feed().await.unwrap();
		feed.landed.xpect_eq(100);
		feed.cursor.xpect_eq(Some(ChangeCursor::new("2")));
	}

	/// A reader whose lock another took lands neither changes nor cursor.
	#[beet::test]
	async fn one_reader_at_a_time() {
		let rows = rows();
		let (reader, other) = (Tid::now(), Tid::now());
		rows.lock(reader).await.unwrap().xpect_true();
		rows.lock(other).await.unwrap().xpect_false();
		rows.land(vec![change("a", 1)], step(other, "1"))
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("another process");
		rows.waiting().await.unwrap().is_empty().xpect_true();
		rows.unlock(reader).await.unwrap();
		rows.lock(other).await.unwrap().xpect_true();
	}

	#[beet::test]
	async fn an_item_is_sent_in_order() {
		let rows = rows();
		rows.land(
			vec![change("a", 1), change("b", 1), change("a", 2), Change {
				id: "done".into(),
				resource: "orders".into(),
				event: ChangeEvent::Resynced { resync: Tid::now() },
				body: None,
			}],
			None,
		)
		.await
		.unwrap();
		let ready = FeedRows::ready(rows.waiting().await.unwrap());
		items(&ready).xpect_eq(vec!["a@1", "b@1"]);
		// claimed, nothing else of that item is anybody's to take
		rows.claim(&ready[0], Tid::now())
			.await
			.unwrap()
			.xpect_true();
		rows.claim(&ready[0], Tid::now())
			.await
			.unwrap()
			.xpect_false();
		let ready_now = FeedRows::ready(rows.waiting().await.unwrap());
		items(&ready_now).xpect_eq(vec!["b@1"]);
		// finished, its next is
		rows.finish(&ready[0]).await.unwrap();
		rows.finish(&ready[1]).await.unwrap();
		let ready = FeedRows::ready(rows.waiting().await.unwrap());
		items(&ready).xpect_eq(vec!["a@2"]);
		// the whole feed's comes last
		rows.finish(&ready[0]).await.unwrap();
		let ready = FeedRows::ready(rows.waiting().await.unwrap());
		items(&ready).xpect_eq(vec!["done"]);
	}

	#[beet::test]
	async fn parks_and_retries() {
		let rows = rows();
		rows.land(
			vec![
				change("a", 1),
				Change::unread("orders", "b", "no `total` at line 3"),
			],
			None,
		)
		.await
		.unwrap();
		// the one that would not parse is parked and stops nothing
		let waiting = rows.waiting().await.unwrap();
		items(&waiting).xpect_eq(vec!["a@1"]);
		let unread = rows.parked().await.unwrap().remove(0);
		unread.error.as_str().xpect_contains("line 3");
		rows.retry(unread.id)
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("could not be read");
		// one that failed for good waits again once retried
		rows.fail(&waiting[0], "no", None).await.unwrap();
		rows.waiting().await.unwrap().is_empty().xpect_true();
		rows.retry(waiting[0].id).await.unwrap().xpect_true();
		rows.waiting().await.unwrap().len().xpect_eq(1);
		rows.retry(waiting[0].id).await.unwrap().xpect_false();
	}
}
