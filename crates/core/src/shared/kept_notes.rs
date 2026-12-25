//! [`KeptNotes`]: what a vendor says of a thing once and is given back later.
use crate::prelude::*;
use beet::prelude::*;

/// What one account at a vendor was told once of a thing and cannot ask for
/// again, ie the token LINE has a message quoted by, kept in the package's
/// [`PackageTableStore`] so that another run finds it.
///
/// A note is let go of as [soon](ProductTag::KEPT) as whatever else the product
/// keeps.
#[derive(Clone)]
pub struct KeptNotes {
	/// Whose package's tables they are in, found as each is asked for.
	tag: AsyncEntity,
	product: SmolStr,
	account: SmolStr,
	kept: Duration,
}

impl KeptNotes {
	pub(crate) fn new(
		tag: AsyncEntity,
		product: impl Into<SmolStr>,
		account: impl Into<SmolStr>,
		kept: Duration,
	) -> Self {
		Self {
			tag,
			product: product.into(),
			account: account.into(),
			kept,
		}
	}

	/// Keep `note` of `thing`, in place of the one there is.
	///
	/// # Errors
	/// Errors where the package declares no [`PackageTableStore`].
	pub async fn keep(&self, thing: &str, note: impl Serialize) -> Result {
		let row = KeptNote {
			key: self.key(thing)?,
			note: Value::from_serde(note)?,
			lapses: KeptRows::lapses(Timestamp::now(), self.kept),
		};
		self.table().await?.put(row).await?;
		OK
	}

	/// What was noted of `thing`, `None` where nothing was or it lapsed.
	///
	/// # Errors
	/// Errors where the package declares no [`PackageTableStore`].
	pub async fn get<T: DeserializeOwned>(
		&self,
		thing: &str,
	) -> Result<Option<T>> {
		self.table()
			.await?
			.get(self.key(thing)?)
			.await?
			.filter(|row| !row.has_lapsed())
			.map(|row| row.note.into_serde())
			.transpose()
	}

	async fn table(&self) -> Result<beet::net::prelude::Table<KeptNote>> {
		self.tag
			.with_state::<PackageTableStoreQuery, _>(|entity, query| {
				query.get(entity)
			})
			.await??
			.table::<KeptNote>()
			.xok()
	}

	/// Hashed, since a vendor's id may hold what a key cannot.
	fn key(&self, thing: &str) -> Result<SmolStr> {
		CallToken::derive(&(&self.product, &self.account, thing))?
			.as_str()
			.xmap(SmolStr::new)
			.xok()
	}
}

/// One note, a row of the package's tables.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TypePath)]
pub(crate) struct KeptNote {
	/// The row's key, never in its body.
	#[serde(skip)]
	key: SmolStr,
	note: Value,
	lapses: Timestamp,
}

impl LapsingRow for KeptNote {
	fn lapses(&self) -> Option<Timestamp> { Some(self.lapses) }
	#[cfg(any(test, feature = "testing"))]
	fn set_lapses(&mut self, lapses: Timestamp) { self.lapses = lapses; }
}

/// The adapters' own bookkeeping, no collection of the package's.
impl TableStoreRow for KeptNote {
	fn table_name() -> SmolStr { "kept_note".into() }
	fn key(&self) -> TableKey { self.key.clone().into() }
	fn from_row(key: &TableKey, row: Row) -> Result<Self> {
		Self {
			key: key.as_str().into(),
			..row.into_serde()?
		}
		.xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	const DAY: Duration = Duration::from_secs(24 * 60 * 60);

	/// Notes of two accounts in one package's tables.
	async fn run(
		test: impl 'static + AsyncFnOnce(KeptNotes, KeptNotes, TableStore) -> Result,
	) {
		let mut app = App::new();
		app.add_plugins(BeetPlugins);
		app.init();
		let tables = TableStore::new(InMemoryTableStore::new());
		let world = app.world_mut();
		let tag = world
			.spawn((
				PackageStore::root(BlobStore::temp()),
				tables.clone(),
				PackageTableStore,
			))
			.id();
		world.flush();
		world
			.run_async_local_then(move |world| async move {
				let of = |account: &str| {
					KeptNotes::new(world.entity(tag), "line", account, DAY)
				};
				test(of("garden"), of("work"), tables).await
			})
			.await
			.unwrap();
	}

	/// One account's note is its own, the last kept of a thing standing.
	#[beet::test]
	async fn a_note_is_of_its_account() {
		run(async |garden, work, _| {
			garden.get::<String>("325708").await?.xpect_none();
			garden.keep("325708", "first").await?;
			garden.keep("325708", "second").await?;
			garden
				.get::<String>("325708")
				.await?
				.xpect_eq(Some("second".into()));
			work.get::<String>("325708").await?.xpect_none();
			OK
		})
		.await;
	}

	#[beet::test]
	async fn a_note_lapses() {
		run(async |garden, _, tables| {
			garden.keep("325708", "first").await?;
			KeptRows::pass_time(&tables, DAY / 2).await?;
			garden.get::<String>("325708").await?.xpect_some();
			KeptRows::pass_time(&tables, DAY / 2).await?;
			tables
				.table::<KeptNote>()
				.get_all()
				.await?
				.len()
				.xpect_eq(0);
			OK
		})
		.await;
	}
}
