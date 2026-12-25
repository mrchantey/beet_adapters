//! [`GithubPlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers GitHub's tags and its own verbs.
#[derive(Debug, Default, Clone)]
pub struct GithubPlugin;

impl Plugin for GithubPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<GithubAccount>()
			.register_type::<Github>()
			.register_type::<GithubReadRepository>()
			.register_type::<GithubReadPull>()
			.register_type::<GithubComments>()
			.register_type::<GithubCreateComment>()
			.register_type::<GithubLabels>()
			.register_type::<GithubSetLabels>()
			.register_type::<GithubReleases>()
			.register_type::<GithubCreateRelease>();
	}
}

#[cfg(test)]
mod test {
	use crate::prelude::*;
	use beet::prelude::*;

	/// Load `markup` as an entry does, under this crate's plugin,
	/// failing on any tag or spread nothing registers.
	fn load(markup: &str) {
		let mut app = App::new();
		app.add_plugins((BeetPlugins, GithubPlugin));
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}

	#[beet::test]
	fn issues_loads() { load(include_str!("../examples/issues.bsx")); }

	#[beet::test]
	fn releases_loads() { load(include_str!("../examples/releases.bsx")); }

	#[beet::test]
	fn watch_loads() { load(include_str!("../examples/watch.bsx")); }
}
