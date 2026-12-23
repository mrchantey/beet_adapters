//! [`Asana`], the projects of an account as task trackers.
use crate::client::*;
use crate::feed::*;
use crate::hook::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The projects an account reaches, the section a task is in as its status, ie
/// `<Asana account=$entity:asana verbs=["tasks"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Asana>)]
pub struct Asana {
	/// The [`AsanaAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The projects to watch, by the ids `tasks/boards` lists.
	#[reflect(default)]
	pub projects: Vec<SmolStr>,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `tasks`, of each of [`Self::projects`].
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, a minute by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl Asana {
	/// What a token of a workspace that pays nothing is allowed, by
	/// [its limits](https://developers.asana.com/docs/rate-limits), since
	/// nothing says which one a token is of and a request refused counts too.
	const PACE: Pace = Pace {
		at_once: 10,
		per_minute: 150,
		..Pace::UNLIMITED
	};
}

impl ProductTag for Asana {
	const ID: &'static str = "asana";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	/// A personal access token has none, and does whatever its user may.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }

	fn land(&self, mount: &mut ProductMount) -> Result {
		let account = mount.vendor::<AsanaAccount>()?;
		let api = mount.api(
			Url::parse(AsanaAccount::BASE)?,
			Audience::Account,
			AsanaReader,
		)?;
		let client = AsanaClient {
			api: mount.paced(api, Self::PACE)?,
			account: account.name.clone(),
		};
		mount.contract(TaskTracker::new(client.clone()))?;
		for project in &self.projects {
			mount.feed(AsanaEvents {
				client: client.clone(),
				board: AsanaId::check("project", project)?.into(),
			});
		}
		mount.hook(AsanaHook {
			client,
			boards: self.projects.clone(),
		});
		OK
	}
}
