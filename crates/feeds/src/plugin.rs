//! [`FeedsPlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers [`Feeds`] and its verbs.
#[derive(Debug, Default, Clone)]
pub struct FeedsPlugin;

impl Plugin for FeedsPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<Feeds>()
			.register_type::<FeedsList>()
			.register_type::<FeedsItems>()
			.register_type::<FeedsItem>();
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
		app.add_plugins((BeetPlugins, FeedsPlugin));
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}

	#[beet::test]
	fn news_loads() { load(include_str!("../examples/news.bsx")); }
}
