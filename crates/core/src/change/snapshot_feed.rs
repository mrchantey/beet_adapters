//! [`SnapshotFeed`], a feed made of a listing that says nothing of when.
use crate::prelude::*;
use beet::prelude::*;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Turns a listing of the days ahead into a feed, for a vendor that says of no
/// item when it changed: each is compared with how it last was.
///
/// An item gone from the listing is told as changed, since it may have moved
/// past the days listed, and one that comes within them is told as they reach
/// it. Prefer a [`ModifiedFeed`] wherever a vendor tells the time of a change.
pub struct SnapshotFeed<F> {
	/// Whose `id` and `describe` it answers.
	pub product: Arc<dyn ProductProvider>,
	pub resource: SmolStr,
	pub scope: FeedScope,
	pub interval: Duration,
	/// How everything listed is now, given how it was.
	pub look: F,
}

/// How everything listed was, which is a [`SnapshotFeed`]'s cursor. It holds
/// ids and digests, nothing of what any item says.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
	/// Tells a change from any before it, from when the feed began on.
	version: i64,
	/// The first day listed, since the epoch.
	first: i64,
	items: BTreeMap<SmolStr, SnapshotMark>,
	groups: BTreeMap<SmolStr, SnapshotMark>,
}

/// The day something is on, since the epoch, and a digest of how it was.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct SnapshotMark(i64, u32);

impl SnapshotMark {
	fn new(day: Date, held: &impl core::fmt::Debug) -> Self {
		let digest = digest_ext::stable_u64(format!("{held:?}").as_bytes());
		Self(day.days(), digest as u32)
	}
}

impl Snapshot {
	/// Nothing yet, of the days from `first` on.
	pub fn new(first: Date) -> Self {
		Self {
			first: first.days(),
			..default()
		}
	}

	/// Hold the item `id`, on `day`, `held` being all of it that a change is
	/// told of.
	pub fn hold(
		&mut self,
		id: impl Into<SmolStr>,
		day: Date,
		held: &impl core::fmt::Debug,
	) {
		self.items.insert(id.into(), SnapshotMark::new(day, held));
	}

	/// Hold the group `id`, whose items are each a call away, their ids
	/// beginning `<id>:`. Where it is as it `was` its items are taken for the
	/// same, held again, and this answers `true`.
	pub fn hold_group(
		&mut self,
		was: &Self,
		id: impl Into<SmolStr>,
		day: Date,
		held: &impl core::fmt::Debug,
	) -> bool {
		let (id, mark) = (id.into(), SnapshotMark::new(day, held));
		let is_same = was.groups.get(&id) == Some(&mark);
		if is_same {
			let prefix = format!("{id}:");
			let items = was
				.items
				.iter()
				.filter(|(item, _)| item.starts_with(&prefix))
				.map(|(item, mark)| (item.clone(), *mark));
			self.items.extend(items);
		}
		self.groups.insert(id, mark);
		is_same
	}

	/// The items that are not as they `were`, one whose day has passed being
	/// told no more.
	fn changed(&self, were: &Self) -> Vec<SmolStr> {
		let new = self
			.items
			.iter()
			.filter(|(id, mark)| were.items.get(*id) != Some(mark));
		let gone = were.items.iter().filter(|(id, SnapshotMark(day, _))| {
			!self.items.contains_key(*id) && *day >= self.first
		});
		new.chain(gone).map(|(id, _)| id.clone()).collect()
	}

	fn read(cursor: &ChangeCursor) -> Option<Self> {
		serde_json::from_str(cursor.as_str()).ok()
	}
	fn write(&self) -> Result<ChangeCursor> {
		ChangeCursor::new(serde_json::to_string(self)?).xok()
	}
}

impl<F> SnapshotFeed<F> {
	/// How often to look unless told, a whole listing being asked each time.
	pub const INTERVAL: Duration = Duration::from_secs(30 * 60);
}

impl<F> ProductProvider for SnapshotFeed<F>
where
	F: 'static + Send + Sync,
{
	fn id(&self) -> &'static str { self.product.id() }
	fn describe(&self) -> String { self.product.describe() }
}

/// Has `PollsBesideHook` alone.
impl<F> ChangeFeedProvider for SnapshotFeed<F>
where
	F: 'static + Clone + Send + Sync + Fn(Snapshot) -> Reply<Snapshot>,
{
	fn lacks(&self, ability: ChangeAbility) -> Option<&'static str> {
		match ability {
			ChangeAbility::PollsBesideHook => None,
			ChangeAbility::Removals => Some(
				"one gone from the days listed may have been moved past them, \
				 so it is told as changed",
			),
			ChangeAbility::Lists => {
				Some("the days are listed that are near, and no others")
			}
			ChangeAbility::Acknowledges | ChangeAbility::Waits => {
				Some("a listing is only asked")
			}
		}
	}
	fn resource(&self) -> SmolStr { self.resource.clone() }
	fn scope(&self) -> Reply<SmolStr> { self.scope.get() }
	fn interval(&self) -> Duration { self.interval }

	fn start(&self) -> Reply<ChangeCursor> {
		let look = self.look.clone();
		Box::pin(async move {
			Snapshot {
				version: Timestamp::now().millis(),
				..look(default()).await?
			}
			.write()
		})
	}

	fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
		let (look, resource) = (self.look.clone(), self.resource.clone());
		Box::pin(async move {
			let Some(was) = Snapshot::read(&cursor) else {
				return ChangePoll::Expired.xok();
			};
			let mut now = look(was.clone()).await?;
			let ids = now.changed(&was);
			now.version = was.version + i64::from(!ids.is_empty());
			let changes = ids
				.into_iter()
				.map(|id| Change::changed(resource.clone(), id, now.version))
				.collect();
			ChangePoll::last(changes, now.write()?).xok()
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use std::sync::Mutex;

	struct Shop;
	impl ProductProvider for Shop {
		fn id(&self) -> &'static str { "shop" }
		fn describe(&self) -> String { "shop (test)".into() }
	}

	/// The changes a poll of `cursor` answers, and the cursor after it.
	async fn poll(
		feed: &impl ChangeFeedProvider,
		cursor: ChangeCursor,
	) -> (Vec<SmolStr>, ChangeCursor) {
		let ChangePoll::Changes {
			changes, cursor, ..
		} = feed.poll(cursor).await.unwrap()
		else {
			panic!("a cursor of its own never expires")
		};
		let items = changes
			.into_iter()
			.map(|change| match change.event {
				ChangeEvent::Changed { item } => item,
				event => panic!("told as {event:?}"),
			})
			.collect();
		(items, cursor)
	}

	/// What moves is told once, what goes is told while its day is to come, and
	/// a group that did not move is taken for the same.
	#[beet::test]
	async fn tells_what_differs() {
		let day = |day| Date::from_civil(2027, 3, day).unwrap();
		// the first day listed, how many are at a class, and what is booked
		let held = Arc::new(Mutex::new((day(1), 1, vec![
			("a", day(1), "cut"),
			("b", day(2), "color"),
		])));
		let shown = held.clone();
		let feed = SnapshotFeed {
			product: Arc::new(Shop),
			resource: "bookings".into(),
			scope: FeedScope::Known("main".into()),
			interval: SnapshotFeed::<()>::INTERVAL,
			look: move |was: Snapshot| -> Reply<Snapshot> {
				let (first, count, items) = shown.lock().unwrap().clone();
				let mut now = Snapshot::new(first);
				for (id, day, what) in items {
					now.hold(id, day, &what);
				}
				if !now.hold_group(&was, "yoga", first.add_days(2), &count) {
					for visit in 0..count {
						now.hold(format!("yoga:{visit}"), day(3), &visit);
					}
				}
				Box::pin(async move { now.xok() })
			},
		};
		// 1. nothing of before it began, and nothing where nothing moved
		let cursor = feed.start().await.unwrap();
		let (items, cursor) = poll(&feed, cursor).await;
		items.xpect_empty();
		// 2. one changed, and one more at the class
		{
			let mut held = held.lock().unwrap();
			held.1 = 2;
			held.2[0].2 = "shave";
		}
		let (items, cursor) = poll(&feed, cursor).await;
		items.xpect_eq(vec!["a", "yoga:1"]);
		// 3. a day later both are gone, and one of them had been
		*held.lock().unwrap() = (day(2), 2, Vec::new());
		let (items, cursor) = poll(&feed, cursor).await;
		items.xpect_eq(vec!["b"]);
		let (items, _) = poll(&feed, cursor).await;
		items.xpect_empty();
		// 4. a cursor of another shape
		let lapsed = feed.poll(ChangeCursor::new("{}")).await.unwrap();
		matches!(lapsed, ChangePoll::Expired).xpect_true();
	}
}
