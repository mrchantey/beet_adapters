//! [`ChangeFeed`], a feed and its rows: polled, landed in and sent from.
use super::feed_rows::*;
use super::post_gate::*;
use super::watched::*;
use crate::prelude::*;
use beet::exports::async_channel;
use beet::exports::futures_lite::future;
use beet::prelude::*;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::sync::Weak;

/// A feed and its rows, landed by a product on a child of its tag.
///
/// Its rows are kept in the package's [`PackageTableStore`], under the account,
/// the resource and the vendor's id for what it covers. Two tags whose feeds
/// answer the same three are refused at the first pass.
#[derive(Clone, Component)]
pub struct ChangeFeed {
	tag: AsyncEntity,
	account: SmolStr,
	source: FeedSource,
	every: Option<Duration>,
	kept: Option<Duration>,
	tables: Option<TableStore>,
	shared: Arc<FeedShared>,
}

/// Where a feed stands, shown by `changes/state`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChangeFeedState {
	pub cursor_age: Option<Duration>,
	pub last_pass: Option<Timestamp>,
	pub landed: u64,
	pub waiting: u64,
	pub parked: u64,
}

impl ChangeFeed {
	/// The changes `provider` answers, of the product `tag` for the account
	/// named `account`.
	pub fn new(
		tag: AsyncEntity,
		account: impl Into<SmolStr>,
		provider: impl ChangeFeedProvider,
	) -> Self {
		Self::of_source(tag, account, FeedSource::Asked(Arc::new(provider)))
	}

	/// Rows alone, for a resource with a hook or a socket and nothing to ask,
	/// ie whatsapp's. Its pass does nothing.
	pub fn rows_alone(
		tag: AsyncEntity,
		account: impl Into<SmolStr>,
		product: &'static str,
		resource: impl Into<SmolStr>,
	) -> Self {
		let resource = resource.into();
		Self::of_source(tag, account, FeedSource::RowsAlone {
			product,
			resource,
		})
	}

	fn of_source(
		tag: AsyncEntity,
		account: impl Into<SmolStr>,
		source: FeedSource,
	) -> Self {
		Self {
			tag,
			account: account.into(),
			source,
			every: None,
			kept: None,
			tables: None,
			shared: default(),
		}
	}

	/// Poll this often in place of the feed's own interval.
	pub fn with_every(mut self, every: Option<Duration>) -> Self {
		self.every = every;
		self
	}

	/// Keep no row past `kept`, see [`ProductTag::KEPT`].
	pub fn with_kept(mut self, kept: Option<Duration>) -> Self {
		self.kept = kept;
		self
	}

	/// Keep the rows in `tables`, in place of the package's.
	pub fn with_tables(mut self, tables: TableStore) -> Self {
		self.tables = Some(tables);
		self
	}

	/// The product, ie `gmail`.
	pub fn product(&self) -> &'static str {
		match &self.source {
			FeedSource::Asked(provider) => provider.id(),
			FeedSource::RowsAlone { product, .. } => product,
		}
	}
	/// The word `watch` names it by.
	pub fn resource(&self) -> SmolStr {
		match &self.source {
			FeedSource::Asked(provider) => provider.resource(),
			FeedSource::RowsAlone { resource, .. } => resource.clone(),
		}
	}
	/// The account's name, else the browser's profile.
	pub fn account(&self) -> &SmolStr { &self.account }
	/// The product's tag, where a handler finds its handle.
	pub fn tag(&self) -> &AsyncEntity { &self.tag }

	/// What the `feed` param of its requests says.
	pub async fn key(&self) -> Result<SmolStr> {
		self.rows().await?.key().clone().xok()
	}

	/// Poll until nothing waits, resyncing when the cursor lapsed.
	///
	/// Does nothing while another process reads the feed, which lands the same
	/// changes, nor while a hook stands whose vendor will not be polled beside
	/// it.
	pub async fn pass(&self) -> Result<ChangeFeedState> {
		if let FeedSource::Asked(provider) = &self.source {
			let rows = self.rows().await?;
			let reader = Tid::now();
			if !self.is_hooked(&rows).await? && rows.lock(reader).await? {
				let pass = FeedPass {
					feed: self,
					provider: &**provider,
					rows: &rows,
					reader,
				};
				let result = rows.reading(reader, pass.run()).await;
				rows.unlock(reader).await?;
				result?;
			}
		}
		self.state().await
	}

	/// Land changes from a hook or a socket, those already known dropped.
	pub async fn land(&self, changes: Vec<Change>) -> Result {
		let rows = self.rows().await?;
		self.land_as(&rows, changes, None).await
	}

	/// Pass again now, ie for a delivery that says no more than that something
	/// changed.
	pub fn wake(&self) { self.shared.woken.raise(); }

	/// Answers once it is time to pass again: it was woken, its vendor says
	/// something may have changed, or its interval is over.
	pub async fn wait(&self) -> Result {
		let woken = async {
			self.shared.woken.wait().await;
			OK
		};
		let FeedSource::Asked(provider) = &self.source else {
			return woken.await;
		};
		let interval = self.every.unwrap_or_else(|| provider.interval());
		let interval = async move {
			time_ext::sleep(interval).await;
			OK
		};
		let rows = self.rows().await?;
		if provider.lacks(ChangeAbility::Waits).is_some()
			|| self.is_hooked(&rows).await?
		{
			return future::or(woken, interval).await;
		}
		// the wait is a reader's, since a vendor may allow one at a time
		let reader = Tid::now();
		let cursor = rows.feed().await?.cursor;
		let (Some(cursor), true) = (cursor, rows.lock(reader).await?) else {
			return future::or(woken, interval).await;
		};
		let result = rows
			.reading(reader, future::or(woken, provider.wait(cursor)))
			.await;
		rows.unlock(reader).await?;
		result
	}

	/// List every item present and send each as [`ChangeEvent::Listed`], by the
	/// reader at work now or, where there is none, here.
	pub async fn resync(&self) -> Result<ChangeFeedState> {
		let FeedSource::Asked(provider) = &self.source else {
			return Err(self.cannot_list("it is only told of what changes"));
		};
		if let Some(tried) = provider.lacks(ChangeAbility::Lists) {
			return Err(self.cannot_list(tried));
		}
		self.rows().await?.ask_resync().await?;
		self.wake();
		self.pass().await
	}

	/// Go on with whatever its vendor had [ended](WatchEnded), for whoever has
	/// settled why.
	pub fn resume(&self) { self.shared.ends().clear(); }

	/// Why its vendor is asked no more for some of it, `None` while it all goes
	/// on.
	pub fn ended(&self) -> Option<String> {
		self.shared
			.ends()
			.iter()
			.filter(|end| !end.stood.is_closed())
			.map(|end| end.why.clone())
			.collect::<Vec<_>>()
			.xmap(|ends| (!ends.is_empty()).then(|| ends.join("; ")))
	}

	fn cannot_list(&self, tried: &'static str) -> BevyError {
		Unsupported {
			product: self.product(),
			ability: format!("{:?}", ChangeAbility::Lists).into(),
			tried,
		}
		.into()
	}

	pub async fn state(&self) -> Result<ChangeFeedState> {
		let rows = self.rows().await?;
		let row = rows.feed().await?;
		ChangeFeedState {
			cursor_age: row.cursor_at.map(|at| {
				Duration::from_millis(
					(Timestamp::now().millis() - at.millis()).max(0) as u64,
				)
			}),
			last_pass: row.last_pass,
			landed: row.landed,
			waiting: rows.waiting().await?.len() as u64,
			parked: rows.parked().await?.len() as u64,
		}
		.xok()
	}

	/// The changes nobody could handle.
	pub async fn parked(&self) -> Result<Vec<ParkedChange>> {
		self.rows().await?.parked().await
	}

	/// Show in `changes/failed` what failed on its way back to the vendor of
	/// `tag`, ie a post that could not be sent, beside its feed of the change's
	/// resource. It is no change to handle, so it is never sent again.
	///
	/// # Errors
	/// Errors where `tag` watches no such resource.
	pub async fn park(
		tag: &AsyncEntity,
		change: Change,
		error: impl core::fmt::Display,
	) -> Result {
		let resource = change.resource.clone();
		let feed = Watched::beneath_product(tag)
			.await?
			.into_iter()
			.find(|feed| feed.resource() == resource)
			.ok_or_else(|| {
				bevyhow!("no feed of `{resource}` is watched to show it in")
			})?;
		feed.rows().await?.park(change, error.to_string()).await
	}

	/// Send a parked change again, false where this feed holds none of `id`.
	///
	/// # Errors
	/// Errors where it has [lapsed](ParkedChange::lapses), the receipt of what
	/// its handler did being gone, or could never be read.
	pub async fn retry(&self, id: Tid) -> Result<bool> {
		let found = self.rows().await?.retry(id).await?;
		if found {
			self.shared.landed.raise();
		}
		found.xok()
	}

	// ---- shared with the rest of this module ----

	/// Which feed this is, the same for every clone.
	pub(super) fn identity(&self) -> usize {
		Arc::as_ptr(&self.shared) as usize
	}

	pub(crate) fn provider(&self) -> Option<&dyn ChangeFeedProvider> {
		match &self.source {
			FeedSource::Asked(provider) => Some(&**provider),
			FeedSource::RowsAlone { .. } => None,
		}
	}

	/// Whether its vendor stops answering polls while a hook stands.
	pub(super) fn yields_to_hook(&self) -> bool {
		self.provider().is_some_and(|provider| {
			provider.lacks(ChangeAbility::PollsBesideHook).is_some()
		})
	}

	/// Tell of `err`, by which its vendor is to be asked no more to `what`, ie
	/// `poll`, and answer once it is [resumed](Self::resume).
	pub(super) async fn end(&self, what: &str, err: &BevyError) {
		error!(
			"no longer asked to {what} {self:?}: {err}. Once that is settled, \
			 ask this runtime for `changes/poll`, or start it again"
		);
		let (stood, resumed) = async_channel::bounded::<()>(1);
		self.shared.ends().push(FeedEnd {
			why: format!("no longer asked to {what} it: {err}"),
			stood,
		});
		// nothing is ever sent: it closes as the end is let go of
		resumed.recv().await.ok();
	}

	/// Answers once something has landed.
	pub(super) async fn landed(&self) { self.shared.landed.wait().await }

	pub(super) async fn tables(&self) -> Result<TableStore> {
		match &self.tables {
			Some(tables) => tables.clone().xok(),
			None => PackageTableStore::resolve(&self.tag).await,
		}
	}

	/// What it covers, by the vendor's own id for it.
	pub(super) async fn scope(&self) -> Result<SmolStr> {
		match &self.source {
			FeedSource::Asked(provider) => provider.scope().await,
			FeedSource::RowsAlone { .. } => SmolStr::new("all").xok(),
		}
	}

	/// The feed's rows, its scope asked for once a run.
	pub(super) async fn rows(&self) -> Result<FeedRows> {
		if let Some(rows) = self.shared.rows() {
			return rows.xok();
		}
		let scope = self.scope().await?;
		let tables = self.tables().await?;
		let rows = FeedRows::new(
			tables.clone(),
			self.product(),
			&self.account,
			&self.resource(),
			&scope,
		)
		.with_kept(self.kept);
		FeedClaims::take(&tables, rows.key(), self)?;
		self.shared.keep_rows(rows.clone());
		rows.xok()
	}

	async fn is_hooked(&self, rows: &FeedRows) -> Result<bool> {
		if !self.yields_to_hook() {
			return Ok(false);
		}
		rows.registration()
			.await?
			.is_some_and(|registration| registration.stands)
			.xok()
	}

	async fn land_as(
		&self,
		rows: &FeedRows,
		changes: Vec<Change>,
		step: Option<ReaderStep>,
	) -> Result {
		let admitted = match self.resource() == PostGate::RESOURCE {
			true => PostGate::new(&self.tag, rows).await.admit(changes).await?,
			false => changes,
		};
		rows.land(admitted, step).await?;
		self.shared.landed.raise();
		OK
	}
}

impl core::fmt::Debug for ChangeFeed {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		write!(
			f,
			"ChangeFeed({}/{}/{})",
			self.product(),
			self.account,
			self.resource()
		)
	}
}

#[derive(Clone)]
enum FeedSource {
	Asked(Arc<dyn ChangeFeedProvider>),
	RowsAlone {
		product: &'static str,
		resource: SmolStr,
	},
}

/// What every clone of a feed shares.
#[derive(Default)]
struct FeedShared {
	rows: RwLock<Option<FeedRows>>,
	woken: FeedSignal,
	landed: FeedSignal,
	ends: Mutex<Vec<FeedEnd>>,
}

/// What a vendor is asked no more, for as long as it is kept.
struct FeedEnd {
	why: String,
	/// Closed where whoever waited for it is gone.
	stood: async_channel::Sender<()>,
}

impl FeedShared {
	fn ends(&self) -> MutexGuard<'_, Vec<FeedEnd>> {
		self.ends.lock().unwrap_or_else(PoisonError::into_inner)
	}
	fn rows(&self) -> Option<FeedRows> {
		self.rows
			.read()
			.unwrap_or_else(PoisonError::into_inner)
			.clone()
	}
	fn keep_rows(&self, rows: FeedRows) {
		*self.rows.write().unwrap_or_else(PoisonError::into_inner) = Some(rows);
	}
}

/// Raised any number of times, waited for once.
struct FeedSignal {
	raise: async_channel::Sender<()>,
	wait: async_channel::Receiver<()>,
}

impl Default for FeedSignal {
	fn default() -> Self {
		let (raise, wait) = async_channel::bounded(1);
		Self { raise, wait }
	}
}

impl FeedSignal {
	fn raise(&self) {
		// full is raised already
		self.raise.try_send(()).ok();
	}
	async fn wait(&self) {
		// never closed, both halves being held here
		self.wait.recv().await.ok();
	}
}

/// Which tag reads each feed of a table store, in this process.
struct FeedClaims;

impl FeedClaims {
	/// Refuse a second tag the feed `key`.
	fn take(tables: &TableStore, key: &SmolStr, feed: &ChangeFeed) -> Result {
		type Claims = BTreeMap<(usize, SmolStr), (Entity, Weak<FeedShared>)>;
		static CLAIMS: Mutex<Claims> = Mutex::new(BTreeMap::new());
		let mut claims = CLAIMS.lock().unwrap_or_else(PoisonError::into_inner);
		claims.retain(|_, (_, shared)| shared.strong_count() > 0);
		let tag = feed.tag.id();
		// one landed again on the same tag takes its own place
		if let Some((other, _)) = claims.get(&(tables.identity(), key.clone()))
			&& *other != tag
		{
			bevybail!(
				"two tags watch `{key}`, so each would take the other's \
				 changes: watch it from one of them, {other} or {tag}"
			);
		}
		claims.insert(
			(tables.identity(), key.clone()),
			(tag, Arc::downgrade(&feed.shared)),
		);
		OK
	}
}

/// One reader's pass over a feed it has locked.
struct FeedPass<'a> {
	feed: &'a ChangeFeed,
	provider: &'a dyn ChangeFeedProvider,
	rows: &'a FeedRows,
	reader: Tid,
}

impl FeedPass<'_> {
	async fn run(&self) -> Result {
		let began = Timestamp::now();
		let row = self.rows.feed().await?;
		// 1. where to read from
		let mut cursor = match row.cursor.clone() {
			// let go of, after everything there was had been read
			None if row.last_pass.is_some() => self.catch_up(&row).await?,
			None => {
				let cursor = self.provider.start().await?;
				self.land(Vec::new(), Some(cursor.clone()), false).await?;
				cursor
			}
			Some(_) if row.resync && self.lists() => self.resync().await?,
			Some(_) if self.has_lapsed(&row) => self.catch_up(&row).await?,
			Some(cursor) => cursor,
		};
		// 2. read until nothing waits
		let mut caught_up = false;
		loop {
			match self.poll(cursor.clone()).await? {
				ChangePoll::Changes {
					changes,
					cursor: next,
					more,
				} => {
					self.land(changes.clone(), Some(next.clone()), false)
						.await?;
					// repeats too: a reader may have stopped between the two
					if !changes.is_empty()
						&& self
							.provider
							.lacks(ChangeAbility::Acknowledges)
							.is_none()
					{
						self.provider
							.acknowledge(next.clone(), changes)
							.await?;
					}
					cursor = next;
					if !more {
						break;
					}
				}
				ChangePoll::Expired if caught_up => bevybail!(
					"`{}` says a cursor it has just given lapsed",
					self.rows.key()
				),
				ChangePoll::Expired => {
					caught_up = true;
					let row = self.rows.feed().await?;
					cursor = self.catch_up(&row).await?;
				}
			}
		}
		self.rows.passed(self.reader, began).await
	}

	/// A poll, a vendor's error naming a lapsed cursor being that.
	async fn poll(&self, cursor: ChangeCursor) -> Result<ChangePoll> {
		match self.provider.poll(cursor).await {
			Err(err)
				if err.downcast_ref::<ApiError>().is_some_and(|err| {
					err.failure.kind == ApiFailureKind::CursorExpired
				}) =>
			{
				ChangePoll::Expired.xok()
			}
			answer => answer,
		}
	}

	fn lists(&self) -> bool {
		self.provider.lacks(ChangeAbility::Lists).is_none()
	}

	/// Whether the vendor has let go of changes nobody here has read, or its
	/// terms let the cursor be used no longer.
	fn has_lapsed(&self, row: &FeedRow) -> bool {
		if row.has_lapsed() {
			return true;
		}
		let (Some(retention), Some(last_pass)) =
			(self.provider.retention(), row.last_pass)
		else {
			return false;
		};
		let age = Timestamp::now().millis() - last_pass.millis();
		age > retention.as_millis() as i64
	}

	/// Start afresh from a cursor that lapsed: a resync, else a `Lost`.
	async fn catch_up(&self, row: &FeedRow) -> Result<ChangeCursor> {
		if self.lists() {
			return self.resync().await;
		}
		let cursor = self.provider.start().await?;
		let since = row
			.last_pass
			.or(row.cursor_at)
			.unwrap_or(Timestamp::UNIX_EPOCH);
		let lost = Change {
			id: format!("lost@{}", since.millis()).into(),
			resource: self.provider.resource(),
			event: ChangeEvent::Lost { since },
			body: None,
		};
		self.land(vec![lost], Some(cursor.clone()), false).await?;
		cursor.xok()
	}

	/// List everything present, from a cursor taken first, so that nothing
	/// changed meanwhile is lost.
	async fn resync(&self) -> Result<ChangeCursor> {
		let cursor = self.provider.start().await?;
		let (resync, resource) = (Tid::now(), self.provider.resource());
		let change = |id: SmolStr, event: ChangeEvent| Change {
			id,
			resource: resource.clone(),
			event,
			body: None,
		};
		// 1. each item present
		let mut page = None;
		loop {
			let Paged { items, next } = self.provider.list(page).await?;
			let listed = items
				.into_iter()
				.map(|item| {
					change(
						format!("{item}@{resync}").into(),
						ChangeEvent::Listed { item, resync },
					)
				})
				.collect();
			self.land(listed, None, false).await?;
			match next {
				Some(next) => page = Some(next),
				None => break,
			}
		}
		// 2. that it ended, and where to read from
		let resynced = change(
			format!("resynced@{resync}").into(),
			ChangeEvent::Resynced { resync },
		);
		self.land(vec![resynced], Some(cursor.clone()), true)
			.await?;
		cursor.xok()
	}

	async fn land(
		&self,
		changes: Vec<Change>,
		cursor: Option<ChangeCursor>,
		ends_resync: bool,
	) -> Result {
		let step = ReaderStep {
			reader: self.reader,
			cursor,
			ends_resync,
		};
		self.feed.land_as(self.rows, changes, Some(step)).await
	}
}

#[cfg(test)]
pub(super) mod test {
	use super::*;
	use std::collections::VecDeque;

	/// A feed answering what a test scripts, its cursor counting up.
	#[derive(Clone, Default)]
	pub struct ScriptedFeed(Arc<Mutex<Script>>);

	#[derive(Default)]
	pub struct Script {
		pub polls: VecDeque<ChangePoll>,
		/// What is listed, `None` where it cannot.
		pub present: Option<Vec<SmolStr>>,
		pub started: u32,
		pub acknowledged: Vec<Vec<Change>>,
		/// Fails the next acknowledgement.
		pub stop: bool,
		pub yields_to_hook: bool,
		/// The status every poll is refused with.
		pub refuses: Option<u16>,
		pub polled: u32,
		/// Of several feeds, which this is.
		pub scope: Option<SmolStr>,
	}

	impl ScriptedFeed {
		pub fn with<T>(&self, func: impl FnOnce(&mut Script) -> T) -> T {
			func(&mut self.0.lock().unwrap())
		}
		pub fn then(&self, items: &[(&str, u32)], cursor: &str) {
			let changes = items
				.iter()
				.map(|(item, version)| {
					Change::changed("orders", *item, version)
				})
				.collect();
			self.with(|script| {
				script.polls.push_back(ChangePoll::last(
					changes,
					ChangeCursor::new(cursor),
				))
			});
		}
	}

	impl ProductProvider for ScriptedFeed {
		fn id(&self) -> &'static str { "shop" }
		fn describe(&self) -> String { "shop (test)".into() }
	}

	impl ChangeFeedProvider for ScriptedFeed {
		fn lacks(&self, ability: ChangeAbility) -> Option<&'static str> {
			let has = self.with(|script| match ability {
				ChangeAbility::Lists => script.present.is_some(),
				ChangeAbility::Acknowledges => true,
				ChangeAbility::PollsBesideHook => !script.yields_to_hook,
				_ => false,
			});
			(!has).then_some("a test feed")
		}
		fn resource(&self) -> SmolStr { "orders".into() }
		fn scope(&self) -> Reply<SmolStr> {
			let scope = self.with(|script| script.scope.clone());
			Box::pin(async move { scope.unwrap_or("main".into()).xok() })
		}
		fn interval(&self) -> Duration { Duration::from_millis(5) }
		fn start(&self) -> Reply<ChangeCursor> {
			let started = self.with(|script| {
				script.started += 1;
				script.started
			});
			Box::pin(async move {
				ChangeCursor::new(format!("start-{started}")).xok()
			})
		}
		fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
			let poll = self.with(|script| {
				script.polled += 1;
				match script.refuses {
					Some(status) => Err(ApiError {
						product: "shop".into(),
						action: "list orders".into(),
						failure: ApiFailure {
							status,
							..default()
						},
					}
					.into()),
					None => script
						.polls
						.pop_front()
						.unwrap_or_else(|| ChangePoll::last(default(), cursor))
						.xok(),
				}
			});
			Box::pin(async move { poll })
		}
		fn list(&self, _: Option<PageCursor>) -> Reply<Paged<SmolStr>> {
			let present = self.with(|script| script.present.clone());
			Box::pin(
				async move { Paged::whole(present.unwrap_or_default()).xok() },
			)
		}
		fn acknowledge(&self, _: ChangeCursor, changes: Vec<Change>) -> Reply {
			let stop = self.with(|script| {
				let stop = core::mem::take(&mut script.stop);
				if !stop {
					script.acknowledged.push(changes);
				}
				stop
			});
			Box::pin(async move {
				match stop {
					true => bevybail!("the connection was lost"),
					false => OK,
				}
			})
		}
	}

	/// A world, and a tag in it for a feed to be of.
	pub fn tag() -> (World, AsyncEntity) {
		let mut world = AsyncPlugin.into_world();
		let tag = world.spawn_empty().id();
		let tag = world.resource::<AsyncWorld>().entity(tag);
		(world, tag)
	}

	pub fn feed(
		tag: &AsyncEntity,
		script: &ScriptedFeed,
		tables: &TableStore,
	) -> ChangeFeed {
		ChangeFeed::new(tag.clone(), "main", script.clone())
			.with_tables(tables.clone())
	}

	pub fn tables() -> TableStore { TableStore::new(InMemoryTableStore::new()) }

	async fn events(feed: &ChangeFeed) -> Vec<String> {
		feed.rows()
			.await
			.unwrap()
			.waiting()
			.await
			.unwrap()
			.iter()
			.map(|row| {
				let event = &row.change.event;
				match event.item() {
					Some(item) => format!("{} {item}", event.name()),
					None => event.name().to_string(),
				}
			})
			.collect()
	}

	/// A page told twice lands once, and one whose acknowledgement was lost is
	/// acknowledged when it comes again.
	#[beet::test]
	async fn a_stop_before_the_acknowledgement() {
		let (_world, tag) = tag();
		let script = ScriptedFeed::default();
		let feed = feed(&tag, &script, &tables());
		script.then(&[("a", 1)], "1");
		script.with(|script| script.stop = true);
		feed.pass().await.unwrap_err();
		script.then(&[("a", 1)], "1");
		let state = feed.pass().await.unwrap();
		state.landed.xpect_eq(1);
		state.last_pass.xpect_some();
		events(&feed).await.xpect_eq(vec!["changed a".to_string()]);
		script.with(|script| script.acknowledged.len()).xpect_eq(1);
	}

	/// What changed during a resync is read after it, from the cursor taken
	/// first.
	#[beet::test]
	async fn an_expired_cursor_resyncs() {
		let (_world, tag) = tag();
		let script = ScriptedFeed::default();
		script.with(|script| {
			script.present = Some(vec!["a".into(), "b".into()]);
			script.polls.push_back(ChangePoll::Expired);
		});
		script.then(&[("b", 2)], "9");
		let feed = feed(&tag, &script, &tables());
		feed.pass().await.unwrap();
		events(&feed).await.xpect_eq(vec![
			"listed a".to_string(),
			"listed b".to_string(),
			"resynced".to_string(),
			"changed b".to_string(),
		]);
	}

	#[beet::test]
	async fn an_expired_cursor_that_cannot_list_is_lost() {
		let (_world, tag) = tag();
		let script = ScriptedFeed::default();
		script.with(|script| script.polls.push_back(ChangePoll::Expired));
		let feed = feed(&tag, &script, &tables());
		feed.pass().await.unwrap();
		events(&feed).await.xpect_eq(vec!["lost".to_string()]);
		feed.resync()
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("Lists");
	}

	/// A product that says how long its rows are kept has where it has read to
	/// let go of, and what nobody handled. Any other keeps both.
	#[beet::test]
	async fn a_cursor_let_go_of_is_lost() {
		const DAY: Duration = Duration::from_secs(24 * 60 * 60);
		for kept in [Some(DAY * 2), None] {
			let (_world, tag) = tag();
			let (script, tables) = (ScriptedFeed::default(), tables());
			let feed = feed(&tag, &script, &tables).with_kept(kept);
			script.then(&[("a", 1), ("b", 1)], "1");
			feed.pass().await.unwrap();
			let rows = feed.rows().await.unwrap();
			let waiting = rows.waiting().await.unwrap();
			rows.fail(&waiting[0], "no", None).await.unwrap();
			KeptRows::pass_time(&tables, DAY).await.unwrap();
			let state = feed.state().await.unwrap();
			(state.waiting, state.parked).xpect_eq((1, 1));
			KeptRows::pass_time(&tables, DAY).await.unwrap();
			let state = feed.state().await.unwrap();
			let is_let_go = kept.is_some();
			state.cursor_age.is_none().xpect_eq(is_let_go);
			state.waiting.xpect_eq(u64::from(!is_let_go));
			state.parked.xpect_eq(u64::from(!is_let_go));
			feed.pass().await.unwrap();
			events(&feed).await.xpect_eq(match is_let_go {
				true => vec!["lost".to_string()],
				false => vec!["changed b".to_string()],
			});
		}
	}

	#[beet::test]
	async fn a_second_tag_is_refused() {
		let (mut world, tag) = tag();
		let other = world.spawn_empty().id();
		let other = tag.world().entity(other);
		let (script, tables) = (ScriptedFeed::default(), tables());
		let first = feed(&tag, &script, &tables);
		first.pass().await.unwrap();
		feed(&other, &script, &tables)
			.pass()
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("two tags watch");
		// landed again on its own tag, it goes on
		feed(&tag, &script, &tables).pass().await.unwrap();
	}

	/// Rows alone have nothing to ask, and take what a hook lands.
	#[beet::test]
	async fn rows_alone() {
		let (_world, tag) = tag();
		let feed = ChangeFeed::rows_alone(tag, "main", "shop", "orders")
			.with_tables(tables());
		feed.land(vec![Change::changed("orders", "a", 1)])
			.await
			.unwrap();
		let state = feed.pass().await.unwrap();
		state.waiting.xpect_eq(1);
		state.last_pass.xpect_none();
	}
}
