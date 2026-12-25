//! [`Github`], the repositories an account reaches.
use crate::client::*;
use crate::feed::*;
use crate::hook::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The repositories an account reaches, each a board of issues and pull
/// requests, ie `<Github account=$entity:github verbs=["tasks"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Github>)]
pub struct Github {
	/// The [`GithubAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The date field that is when an issue is due, ie `Target date`, among the
	/// [issue fields](https://docs.github.com/en/issues/tracking-your-work-with-issues/using-issues/managing-issue-fields)
	/// of the repository's owner. Without it nothing is due.
	#[reflect(default)]
	pub due: Option<SmolStr>,
	/// The repositories to watch, ie `octocat/Hello-World`.
	#[reflect(default)]
	pub repositories: Vec<SmolStr>,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `tasks`, of each of [`Self::repositories`].
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, a minute by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl Github {
	/// One after another, which keeps the
	/// [best practices](https://docs.github.com/en/rest/using-the-rest-api/best-practices-for-using-the-rest-api#avoid-concurrent-requests),
	/// and no more of them in an hour than the 5,000 a person has, nor in a
	/// minute than the 80 that may make something.
	const PACE: Pace = Pace {
		at_once: 1,
		per_minute: 60,
		..Pace::UNLIMITED
	};
}

impl ProductTag for Github {
	const ID: &'static str = "github";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	/// No call tells what a token was given.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }

	fn land(&self, mount: &mut ProductMount) -> Result {
		// 1. the one client everything here is asked through
		let account = mount.vendor::<GithubAccount>()?;
		let api = mount
			.api(
				Url::parse(GithubAccount::BASE)?,
				Audience::Account,
				GithubReader,
			)?
			.xmap(GithubAccount::with_headers);
		let client = GithubClient {
			api: mount.paced(api, Self::PACE)?,
			account: account.name.clone(),
			due: self.due.clone(),
		};

		// 2. its contract, and what GitHub has beside it
		mount.contract(TaskTracker::new(client.clone()))?;
		mount.own(client.clone());
		for verb in [
			Verb::read::<GithubReadRepository>("github/repository/:board"),
			Verb::read::<GithubReadPull>("github/pull/:task"),
			Verb::read::<GithubComments>("github/comments/:task"),
			Verb::shared::<GithubCreateComment>("github/comment/:task")
				.shows(GithubCreateComment::describe),
			Verb::read::<GithubLabels>("github/labels/:board"),
			Verb::shared::<GithubSetLabels>("github/set-labels/:task")
				.shows(GithubSetLabels::describe),
			Verb::read::<GithubReleases>("github/releases/:board"),
			Verb::shared::<GithubCreateRelease>("github/create-release")
				.shows(GithubCreateRelease::describe),
		] {
			mount.verb(verb);
		}

		// 3. what brings its changes
		let repositories = self
			.repositories
			.iter()
			.map(|name| RepositoryName::parse(name))
			.collect::<Result<Vec<_>>>()?;
		for repository in &repositories {
			mount.feed(GithubFeed::tasks(
				client.clone(),
				repository.clone(),
				repository.board()?,
			));
		}
		mount.hook(GithubHook {
			client,
			repositories,
		});
		OK
	}
}
