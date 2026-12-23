//! [`Monday`], the boards of an account as task trackers.
use crate::client::*;
use crate::columns::*;
use crate::feed::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The boards an account reaches, the label of an item as its status, ie
/// `<Monday account=$entity:monday verbs=["tasks"]/>`.
///
/// A board may have several columns of a kind. The first of each is read and
/// written, but where one is named here by its title or its id.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Monday>)]
pub struct Monday {
	/// The [`MondayAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The boards to watch, by the ids `tasks/boards` lists.
	#[reflect(default)]
	pub boards: Vec<SmolStr>,
	/// The status column whose labels are the statuses.
	#[reflect(default)]
	pub status_column: Option<SmolStr>,
	/// The people column holding who is assigned.
	#[reflect(default)]
	pub people_column: Option<SmolStr>,
	/// The date column holding when a task is due.
	#[reflect(default)]
	pub due_column: Option<SmolStr>,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `tasks`, of each of [`Self::boards`].
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, every ten minutes by default, since an account that
	/// pays nothing may ask 200 times a day.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl Monday {
	/// What the smallest plans are allowed, by
	/// [rate limits](https://developer.monday.com/api-reference/docs/rate-limits).
	const PACE: Pace = Pace {
		at_once: 40,
		per_minute: 1_000,
		..Pace::UNLIMITED
	};
}

impl ProductTag for Monday {
	const ID: &'static str = "monday";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	/// A personal token has them all, and does whatever its user may.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }

	fn land(&self, mount: &mut ProductMount) -> Result {
		let account = mount.vendor::<MondayAccount>()?;
		let (name, version) = MondayAccount::VERSION;
		let api = mount
			.api(
				Url::parse(MondayAccount::BASE)?,
				Audience::Account,
				MondayReader,
			)?
			.with_header(name, version);
		let client = MondayClient {
			api: mount.paced(api, Self::PACE)?,
			account: account.name.clone(),
			columns: ColumnPicks {
				status: self.status_column.clone(),
				people: self.people_column.clone(),
				due: self.due_column.clone(),
			},
		};
		mount.contract(TaskTracker::new(client.clone()))?;
		for board in &self.boards {
			let board = MondayId::check("board", board)?;
			mount.feed(MondayFeed::tasks(client.clone(), board.into()));
		}
		OK
	}
}
