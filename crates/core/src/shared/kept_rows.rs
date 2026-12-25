//! [`KeptRows`], what clears a product's rows once it may keep them no longer.
use crate::change::FeedRow;
use crate::change::WaitingChange;
use crate::prelude::*;
use beet::prelude::*;

/// Clears the rows that lapsed, of every product whose rows are in the same
/// tables, for as long as a product is landed there.
///
/// What a stopped runtime holds stays until one next starts.
pub(crate) struct KeptRows;

/// A row that says itself when it is to go.
pub(crate) trait LapsingRow: TableStoreRow {
	/// `None` where it stays for good.
	fn lapses(&self) -> Option<Timestamp>;
	/// What of it stays past that, `None` for nothing.
	fn remainder(self) -> Option<Self> { None }

	#[cfg(any(test, feature = "testing"))]
	fn set_lapses(&mut self, lapses: Timestamp);

	fn has_lapsed(&self) -> bool {
		self.lapses()
			.is_some_and(|lapses| lapses <= Timestamp::now())
	}
}

/// When lapsed rows were last cleared, one row for all who share the tables.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TypePath)]
struct KeptSweep {
	began: Timestamp,
	ended: Option<Timestamp>,
}

impl TableStoreRow for KeptSweep {
	fn table_name() -> SmolStr { "kept_sweep".into() }
	fn key(&self) -> TableKey { KeptRows::SWEEP.into() }
}

impl KeptRows {
	const SWEEP: &str = "all";
	/// How often lapsed rows are cleared.
	const EVERY: Duration = Duration::from_secs(30 * 60);
	/// How long before its limit a row lapses, so that it is cleared by then
	/// though one sweep failed.
	const AHEAD: Duration = Duration::from_secs(60 * 60);
	/// How long a sweep that stopped halfway holds up the next, and how soon
	/// tables not yet there are looked for again.
	const PAUSE: Duration = Duration::from_secs(60);

	/// When a row of `since`, kept for `kept` at the most, lapses.
	pub fn lapses(since: Timestamp, kept: Duration) -> Timestamp {
		since + kept.saturating_sub(Self::AHEAD)
	}

	/// Clear what lapses in the tables of `product` until it is landed anew.
	pub fn keep(world: &mut World, product: Entity) {
		world
			.spawn(ChildOf(product))
			.run_async_local(Self::keep_beneath);
	}

	async fn keep_beneath(entity: AsyncEntity) {
		loop {
			let pause = match PackageTableStore::resolve(&entity).await {
				Ok(tables) => {
					if let Err(err) = Self::clear_due(&tables).await {
						warn!("lapsed rows were not cleared: {err}");
					}
					Self::EVERY
				}
				// a package with no tables keeps nothing
				Err(_) => Self::PAUSE,
			};
			AsyncSpawner::idle(time_ext::sleep(pause)).await;
		}
	}

	/// Clear what lapsed, unless somebody just did or is about it.
	async fn clear_due(tables: &TableStore) -> Result {
		let sweeps = tables.table::<KeptSweep>();
		let began = Timestamp::now();
		let expected = match sweeps.get_with_cid(Self::SWEEP).await? {
			Some((KeptSweep { began: last, ended }, cid)) => {
				let next = match ended {
					// a little early, two timers never being quite in step
					Some(ended) => ended + (Self::EVERY - Self::PAUSE),
					None => last + Self::PAUSE,
				};
				if next > began {
					return OK;
				}
				Precondition::Matches(cid)
			}
			None => Precondition::Absent,
		};
		let sweep = KeptSweep { began, ended: None };
		let claimed = match sweeps.put_if(sweep.clone(), expected).await {
			Err(err) if TableError::is_conflict(&err) => return OK,
			claimed => claimed?,
		};
		Self::clear(tables).await?;
		let ended = KeptSweep {
			ended: Some(Timestamp::now()),
			..sweep
		};
		match sweeps.put_if(ended, Precondition::Matches(claimed)).await {
			Err(err) if !TableError::is_conflict(&err) => Err(err),
			_ => OK,
		}
	}

	/// Clear everything that lapsed.
	pub async fn clear(tables: &TableStore) -> Result {
		Self::clear_table::<CallReceipt>(tables).await?;
		Self::clear_table::<KeptNote>(tables).await?;
		Self::clear_table::<ParkedChange>(tables).await?;
		Self::clear_table::<FeedRow>(tables).await?;
		match Self::clear_table::<WaitingChange>(tables).await? {
			0 => {}
			lost => warn!(
				"{lost} changes were let go of before anything handled them, \
				 their vendor's terms letting them be kept no longer"
			),
		}
		OK
	}

	/// Clear the rows of one table that lapsed, answering how many.
	async fn clear_table<T: LapsingRow>(tables: &TableStore) -> Result<usize> {
		let table = tables.table::<T>();
		let mut cleared = 0;
		for stored in table.scan_stored(Scan::default()).await? {
			let (key, cid, row) = stored.into_parts();
			let row = T::from_row(&key, row)?;
			if !row.has_lapsed() {
				continue;
			}
			let expected = Precondition::Matches(cid);
			let written = match row.remainder() {
				Some(left) => table.put_if(left, expected).await.map(|_| ()),
				None => table.remove_if(key, expected).await,
			};
			match written {
				Ok(()) => cleared += 1,
				// written since, so no longer what lapsed
				Err(err) if TableError::is_conflict(&err) => {}
				Err(err) => return Err(err),
			}
		}
		cleared.xok()
	}
}

#[cfg(any(test, feature = "testing"))]
impl KeptRows {
	/// Clear what will have lapsed `later`, the time every row had left being
	/// that much shorter.
	pub async fn pass_time(tables: &TableStore, later: Duration) -> Result {
		Self::bring_forward::<CallReceipt>(tables, later).await?;
		Self::bring_forward::<KeptNote>(tables, later).await?;
		Self::bring_forward::<ParkedChange>(tables, later).await?;
		Self::bring_forward::<FeedRow>(tables, later).await?;
		Self::bring_forward::<WaitingChange>(tables, later).await?;
		Self::clear(tables).await
	}

	async fn bring_forward<T: LapsingRow>(
		tables: &TableStore,
		later: Duration,
	) -> Result {
		let table = tables.table::<T>();
		for mut row in table.get_all().await? {
			if let Some(lapses) = row.lapses() {
				row.set_lapses(lapses - later);
				table.put(row).await?;
			}
		}
		OK
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// The next sweep is nobody's until it is due, and one that stopped
	/// halfway is taken up.
	#[beet::test]
	async fn sweeps_in_turn() {
		let tables = TableStore::new(InMemoryTableStore::new());
		let sweeps = tables.table::<KeptSweep>();
		let sweep = async || sweeps.get(KeptRows::SWEEP).await.unwrap();
		KeptRows::clear_due(&tables).await.unwrap();
		let first = sweep().await.unwrap();
		first.ended.xpect_some();
		KeptRows::clear_due(&tables).await.unwrap();
		sweep().await.xpect_eq(Some(first.clone()));
		let stopped = KeptSweep {
			began: first.began - KeptRows::PAUSE * 2,
			ended: None,
		};
		sweeps.put(stopped).await.unwrap();
		KeptRows::clear_due(&tables).await.unwrap();
		sweep().await.unwrap().ended.xpect_some();
	}
}
