//! [`PinterestPlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers Pinterest's tags and the actions its verbs run.
#[derive(Debug, Default, Clone)]
pub struct PinterestPlugin;

impl Plugin for PinterestPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<PinterestAccount>()
			.register_type::<Pinterest>()
			.register_type::<PinterestBoards>()
			.register_type::<PinterestSections>()
			.register_type::<PinterestCreateBoard>()
			.register_type::<PinterestCreateSection>()
			.register_type::<PinterestPins>()
			.register_type::<PinterestGetPin>()
			.register_type::<PinterestSearch>()
			.register_type::<PinterestCreatePin>()
			.register_type::<PinterestSavePin>()
			.register_type::<PinterestAnalytics>();
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Every tag and prop of an example resolves.
	#[beet::test]
	fn examples_load() {
		for example in [
			include_str!("../examples/board.bsx"),
			include_str!("../examples/account.bsx"),
		] {
			let mut app = App::new();
			app.add_plugins((BeetPlugins, PinterestPlugin));
			BsxParser::spawn_checked(app.world_mut(), example).unwrap();
		}
	}
}
