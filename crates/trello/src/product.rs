//! [`Trello`], the boards of an account as task trackers.
use crate::client::*;
use crate::due::*;
use crate::feed::*;
use crate::hook::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The boards an account reaches, their cards as tasks and the list each is in
/// as its status, ie `<Trello account=$entity:trello verbs=["tasks"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Trello>)]
pub struct Trello {
	/// The [`TrelloAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The boards to watch, by the ids `tasks/boards` lists.
	#[reflect(default)]
	pub boards: Vec<SmolStr>,
	/// The zone a day is due in, ie `Australia/Sydney`: a task due on a day is
	/// due as it ends there. Left out, it is due at noon in UTC.
	#[reflect(default)]
	pub time_zone: Option<SmolStr>,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `tasks`, of each of [`Self::boards`].
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, a minute by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl Trello {
	/// A minute's worth of the 100 requests in ten seconds each token is
	/// allowed, by
	/// [its limits](https://developer.atlassian.com/cloud/trello/guides/rest-api/rate-limits/),
	/// few enough at once that ten seconds seldom see more.
	const PACE: Pace = Pace {
		at_once: 10,
		per_minute: 600,
		..Pace::UNLIMITED
	};
}

impl ProductTag for Trello {
	const ID: &'static str = "trello";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	/// Reading and writing are told apart as a token is allowed, and nothing
	/// says which one has.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }

	fn land(&self, mount: &mut ProductMount) -> Result {
		let account = mount.vendor::<TrelloAccount>()?;
		let api = mount.api(
			Url::parse(TrelloAccount::BASE)?,
			Audience::Account,
			TrelloReader,
		)?;
		let client = TrelloClient {
			api: mount.paced(api, Self::PACE)?,
			account: account.name.clone(),
			days: DueDay::new(self.time_zone.as_deref())?,
		};
		mount.contract(TaskTracker::new(client.clone()))?;
		for board in &self.boards {
			mount.feed(TrelloActions {
				client: client.clone(),
				board: TrelloId::check("board", board)?.into(),
			});
		}
		if let Some(name) = &account.hook_secret {
			mount.hook(TrelloHook {
				client,
				boards: self.boards.clone(),
				token: mount.account()?.secret().clone(),
				key: mount.secret(name),
			});
		}
		OK
	}
}
