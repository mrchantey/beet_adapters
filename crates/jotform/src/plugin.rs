//! The plugin registering this crate's tags and routes, so an entry resolves
//! them by tag.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// This crate's types, registered so an entry resolves them by tag.
#[derive(Default)]
pub struct JotformPlugin;

impl Plugin for JotformPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<JotformAccount>()
			.register_type::<Jotform>();
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Load `markup` as an entry does, failing on any tag or spread nothing
	/// registers.
	fn load(markup: &str) {
		let mut app = App::new();
		app.add_plugins((BeetPlugins, JotformPlugin));
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}

	#[beet::test]
	fn responses_loads() { load(include_str!("../examples/responses.bsx")); }

	#[beet::test]
	fn watch_loads() { load(include_str!("../examples/watch.bsx")); }
}
