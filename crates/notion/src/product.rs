//! [`Notion`], the data sources of a workspace as tables and boards.
use crate::board::*;
use crate::client::*;
use crate::feed::*;
use crate::hook::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The data sources an account reaches, each a table of its pages, and a board
/// of tasks where it has a status, ie
/// `<Notion account=$entity:notion verbs=["table", "tasks"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Notion>)]
pub struct Notion {
	/// The [`NotionAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The data sources to watch, by the ids `table/list` lists. One named here
	/// is listed even where Notion's search has not come to it yet.
	#[reflect(default)]
	pub data_sources: Vec<SmolStr>,
	/// The status that is a task's, by its name or its id. Left out, it is the
	/// only one there is, or the one called `Status`.
	#[reflect(default)]
	pub status_property: Option<SmolStr>,
	/// The people property holding who is assigned. Left out, it is the only one
	/// there is, or the one called `Assignee` or `Assign`.
	#[reflect(default)]
	pub people_property: Option<SmolStr>,
	/// The date holding when a task is due. Left out, it is the only one there
	/// is, or the one called `Due date` or `Due`.
	#[reflect(default)]
	pub due_property: Option<SmolStr>,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `tasks` and `table-rows`, of each of [`Self::data_sources`].
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, every minute by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl Notion {
	/// What a connection is allowed on every plan, and a query of its own, by
	/// [rate limits](https://developers.notion.com/reference/request-limits#rate-limits).
	const PACE: Pace = Pace {
		at_once: 3,
		per_minute: 180,
		..Pace::UNLIMITED
	};
}

impl ProductTag for Notion {
	const ID: &'static str = "notion";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	/// What a token may do is chosen as it is made, and it says so nowhere.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }

	fn land(&self, mount: &mut ProductMount) -> Result {
		let account = mount.vendor::<NotionAccount>()?;
		let (name, version) = NotionAccount::VERSION;
		let api = mount
			.api(
				Url::parse(NotionAccount::BASE)?,
				Audience::Account,
				NotionReader,
			)?
			.with_header(name, version);
		let client = NotionClient {
			api: mount.paced(api, Self::PACE)?,
			account: account.name.clone(),
			picks: PropertyPicks {
				status: self.status_property.clone(),
				people: self.people_property.clone(),
				due: self.due_property.clone(),
			},
			sources: self
				.data_sources
				.iter()
				.map(|source| NotionId::check("data source", source))
				.collect::<Result<_>>()?,
		};
		mount.contract(SharedTables::new(client.clone()))?;
		mount.contract(TaskTracker::new(client.clone()))?;
		for source in &client.sources {
			mount.feed(NotionFeed::tasks(client.clone(), source.clone()));
			mount.feed(NotionFeed::rows(client.clone(), source.clone()));
		}
		mount.hook(NotionHook { client });
		OK
	}
}
