//! [`ModifiedFeed`], a feed made of a listing by modified time.
use crate::prelude::*;
use beet::prelude::*;
use std::sync::Arc;

/// Turns a listing by modified time into a feed: asks from the last time seen
/// less `overlap`, and drops what it already landed. The overlap is the
/// vendor's own lag, five minutes where it states none, and a day where it
/// filters by whole days.
///
/// A listing nested in another, ie the comments of each post, is one whose
/// `ask` walks the parents, its docs saying how old a parent it stops at.
pub struct ModifiedFeed<F> {
	/// Whose `id` and `describe` it answers.
	pub product: Arc<dyn ProductProvider>,
	pub resource: SmolStr,
	pub scope: FeedScope,
	pub interval: Duration,
	pub overlap: Duration,
	/// The items changed at or after a time, every one there is for `None`.
	pub ask: F,
	/// Whether `None` truly answers every one, false where age hides some,
	/// which a resync would take for removed.
	pub lists_all: bool,
}

/// What a feed covers, by the vendor's own id for it.
#[derive(Clone)]
pub enum FeedScope {
	/// The account's identity, for a key that reaches one thing.
	Account(VendorAccount),
	Tenant(TenantRef),
	/// Known already, ie a board's id in the tag.
	Known(SmolStr),
}

impl FeedScope {
	/// The vendor's id for it, asking the vendor where nothing here says.
	pub fn get(&self) -> Reply<SmolStr> {
		let scope = self.clone();
		Box::pin(async move {
			match scope {
				Self::Known(scope) => scope,
				Self::Tenant(tenant) => tenant.get().await?.id,
				Self::Account(account) => {
					let identity = account.check().await?;
					identity
						.id
						.or(identity.name)
						// a vendor that names nobody: the account's own name
						.unwrap_or_else(|| account.name().into())
				}
			}
			.xok()
		})
	}
}

/// What a listing by modified time answers of each item: a [`ModifiedItem`], or
/// one whose change says more than its id, ie a [`ChangedSubscription`].
///
/// One whose vendor keeps what was removed in its listing says so by
/// [`TELLS_REMOVED`](Self::TELLS_REMOVED), and its feed then has
/// [`ChangeAbility::Removals`].
pub trait ModifiedEntry: 'static + Send {
	/// Whether the listing holds what was removed, marked as such and modified
	/// by it.
	const TELLS_REMOVED: bool = false;
	/// Whether this one was removed.
	fn is_removed(&self) -> bool { false }
	/// What names it in a feed.
	fn id(&self) -> SmolStr;
	/// When it last changed, by its vendor.
	fn modified(&self) -> Timestamp;
	/// JSON, only for what cannot be read again by its id.
	fn body(&self) -> Option<Value> { None }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModifiedItem {
	pub id: SmolStr,
	pub modified: Timestamp,
}

impl ModifiedEntry for ModifiedItem {
	fn id(&self) -> SmolStr { self.id.clone() }
	fn modified(&self) -> Timestamp { self.modified }
}

impl<F> ModifiedFeed<F> {
	/// The overlap for a vendor that states no lag of its own.
	pub const OVERLAP: Duration = Duration::from_secs(5 * 60);
}

impl<F> ProductProvider for ModifiedFeed<F>
where
	F: 'static + Send + Sync,
{
	fn id(&self) -> &'static str { self.product.id() }
	fn describe(&self) -> String { self.product.describe() }
}

/// Has `Lists` where `lists_all`, `Removals` where its entries
/// [tell them](ModifiedEntry::TELLS_REMOVED), and `PollsBesideHook`.
impl<F, T> ChangeFeedProvider for ModifiedFeed<F>
where
	T: ModifiedEntry,
	F: 'static
		+ Clone
		+ Send
		+ Sync
		+ Fn(Option<Timestamp>, Option<PageCursor>) -> Reply<Paged<T>>,
{
	fn lacks(&self, ability: ChangeAbility) -> Option<&'static str> {
		match ability {
			ChangeAbility::Lists if self.lists_all => None,
			ChangeAbility::PollsBesideHook => None,
			ChangeAbility::Lists => {
				Some("the listing leaves out items past an age")
			}
			ChangeAbility::Removals if T::TELLS_REMOVED => None,
			ChangeAbility::Removals => {
				Some("a listing by modified time holds nothing removed")
			}
			ChangeAbility::Acknowledges | ChangeAbility::Waits => {
				Some("a listing by modified time is only asked")
			}
		}
	}
	fn resource(&self) -> SmolStr { self.resource.clone() }
	fn scope(&self) -> Reply<SmolStr> { self.scope.get() }
	fn interval(&self) -> Duration { self.interval }

	fn start(&self) -> Reply<ChangeCursor> {
		Box::pin(async { ModifiedCursor(Timestamp::now()).write().xok() })
	}

	fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
		let (ask, resource) = (self.ask.clone(), self.resource.clone());
		let overlap = self.overlap;
		Box::pin(async move {
			let seen = ModifiedCursor::read(&cursor)?.0;
			let since = Timestamp::from_millis(
				seen.millis().saturating_sub(overlap.as_millis() as i64),
			);
			// to its last page, since no order is promised
			let mut newest = seen;
			let mut changes = Vec::new();
			let mut page = None;
			loop {
				let answer = ask(Some(since), page).await?;
				for item in answer.items {
					newest = newest.max(item.modified());
					let (resource, id) = (resource.clone(), item.id());
					let version = item.modified().millis();
					let mut change = match item.is_removed() {
						true => Change::removed(resource, id, version),
						false => Change::changed(resource, id, version),
					};
					change.body = item.body();
					changes.push(change);
				}
				match answer.next {
					Some(next) => page = Some(next),
					None => break,
				}
			}
			// a vendor's clock may run ahead, which would pass what comes next
			let newest = newest.min(Timestamp::now()).max(seen);
			ChangePoll::last(changes, ModifiedCursor(newest).write()).xok()
		})
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<SmolStr>> {
		if !self.lists_all {
			return Unsupported::reply(self, ChangeAbility::Lists);
		}
		let ask = self.ask.clone();
		Box::pin(async move {
			let page = ask(None, page).await?;
			Paged {
				items: page
					.items
					.iter()
					.filter(|item| !item.is_removed())
					.map(ModifiedEntry::id)
					.collect(),
				next: page.next,
			}
			.xok()
		})
	}
}

/// The newest time seen, in milliseconds.
struct ModifiedCursor(Timestamp);

impl ModifiedCursor {
	fn read(cursor: &ChangeCursor) -> Result<Self> {
		cursor
			.as_str()
			.parse::<i64>()
			.map(|millis| Self(Timestamp::from_millis(millis)))
			.map_err(|_| bevyhow!("`{}` is no time", cursor.as_str()))
	}
	fn write(&self) -> ChangeCursor {
		ChangeCursor::new(self.0.millis().to_string())
	}
}

#[cfg(test)]
mod test {
	use super::*;

	struct Shop;
	impl ProductProvider for Shop {
		fn id(&self) -> &'static str { "shop" }
		fn describe(&self) -> String { "shop (test)".into() }
	}

	fn at(id: &str, millis: i64) -> ModifiedItem {
		ModifiedItem {
			id: id.into(),
			modified: Timestamp::from_millis(millis),
		}
	}

	/// Two pages, holding what changed at or after `since`.
	fn feed(lists_all: bool) -> impl ChangeFeedProvider {
		ModifiedFeed {
			product: Arc::new(Shop),
			resource: "orders".into(),
			scope: FeedScope::Known("main".into()),
			interval: Duration::from_secs(300),
			overlap: Duration::from_millis(100),
			ask: |since: Option<Timestamp>,
			      page: Option<PageCursor>|
			 -> Reply<Paged<ModifiedItem>> {
				let since = since.map(|since| since.millis()).unwrap_or(0);
				let (items, next) = match page {
					None => (
						vec![at("a", 1_000), at("b", 1_950)],
						Some(PageCursor::new("2")),
					),
					Some(_) => (vec![at("c", 2_000)], None),
				};
				Box::pin(async move {
					Paged {
						items: items
							.into_iter()
							.filter(|item| item.modified.millis() >= since)
							.collect(),
						next,
					}
					.xok()
				})
			},
			lists_all,
		}
	}

	#[beet::test]
	async fn reads_every_page_from_the_overlap() {
		let ChangePoll::Changes {
			changes,
			cursor,
			more,
		} = feed(true).poll(ChangeCursor::new("2000")).await.unwrap()
		else {
			panic!("a listing never expires")
		};
		// `b` is within the overlap, its id telling a feed it has landed
		changes
			.iter()
			.map(|change| change.id.as_str())
			.collect::<Vec<_>>()
			.xpect_eq(vec!["b@1950", "c@2000"]);
		cursor.as_str().xpect_eq("2000");
		more.xpect_false();
	}

	#[beet::test]
	async fn lists_only_where_it_answers_all() {
		let page = feed(true).list(None).await.unwrap();
		page.items.len().xpect_eq(2);
		page.next.xpect_some();
		feed(false).list(None).await.unwrap_err();
		feed(false).lacks(ChangeAbility::Lists).xpect_some();
	}

	/// An item of a listing that keeps what was removed.
	struct Kept(&'static str, bool);
	impl ModifiedEntry for Kept {
		const TELLS_REMOVED: bool = true;
		fn is_removed(&self) -> bool { self.1 }
		fn id(&self) -> SmolStr { self.0.into() }
		fn modified(&self) -> Timestamp { Timestamp::from_millis(1_000) }
	}

	/// What was removed is told where the listing has it, and is not listed.
	#[beet::test]
	async fn tells_what_a_listing_says_was_removed() {
		let feed = ModifiedFeed {
			product: Arc::new(Shop),
			resource: "orders".into(),
			scope: FeedScope::Known("main".into()),
			interval: Duration::from_secs(300),
			overlap: Duration::ZERO,
			ask: |_: Option<Timestamp>,
			      _: Option<PageCursor>|
			 -> Reply<Paged<Kept>> {
				Box::pin(async {
					Paged::whole(vec![Kept("a", false), Kept("b", true)]).xok()
				})
			},
			lists_all: true,
		};
		feed.lacks(ChangeAbility::Removals).xpect_none();
		let ChangePoll::Changes { changes, .. } =
			feed.poll(ChangeCursor::new("0")).await.unwrap()
		else {
			panic!("a listing never expires")
		};
		changes[0].id.as_str().xpect_eq("a@1000");
		changes[1]
			.event
			.clone()
			.xpect_eq(ChangeEvent::Removed { item: "b".into() });
		feed.list(None)
			.await
			.unwrap()
			.items
			.xpect_eq(vec![SmolStr::new("a")]);
	}
}
