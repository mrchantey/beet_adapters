//! [`Jira`], the projects of a site as task trackers.
use crate::client::*;
use crate::feed::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The projects an account reaches, an issue as a task, ie
/// `<Jira account=$entity:jira verbs=["tasks"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Jira>)]
pub struct Jira {
	/// The [`JiraAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The projects to watch, by the ids `tasks/boards` lists.
	#[reflect(default)]
	pub projects: Vec<SmolStr>,
	/// The type a task is made as, by its name or its id, ie `Bug`. Left out,
	/// it is `Task` where the project has one, else the project's first.
	#[reflect(default)]
	pub issue_type: Option<SmolStr>,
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

impl Jira {
	/// The least any endpoint allows a site that pays nothing, 12 a second, by
	/// [rate limiting](https://developer.atlassian.com/cloud/jira/platform/rate-limiting/#burst-api-rate-limit-thresholds).
	const PACE: Pace = Pace {
		at_once: 12,
		per_minute: 720,
		..Pace::UNLIMITED
	};
}

impl ProductTag for Jira {
	const ID: &'static str = "jira";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	/// Those of a token are chosen where it is made, and nothing tells which
	/// it has.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }

	fn land(&self, mount: &mut ProductMount) -> Result {
		let account = mount.vendor::<JiraAccount>()?;
		let api = mount.api(account.base()?, Audience::Account, JiraReader)?;
		let client = JiraClient {
			api: mount.paced(api, Self::PACE)?,
			account: account.name.clone(),
			site: account.site()?,
			issue_type: self.issue_type.clone(),
		};
		mount.contract(TaskTracker::new(client.clone()))?;
		for project in &self.projects {
			let project = JiraId::project(project)?;
			mount.feed(JiraFeed::tasks(client.clone(), project.into()));
		}
		OK
	}
}
