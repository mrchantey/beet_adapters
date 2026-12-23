//! [`AsanaPlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers Asana's tags.
#[derive(Debug, Default, Clone)]
pub struct AsanaPlugin;

impl Plugin for AsanaPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<AsanaAccount>()
			.register_type::<Asana>();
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
		app.add_plugins((BeetPlugins, AsanaPlugin));
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}

	#[beet::test]
	fn tasks_loads() { load(include_str!("../examples/tasks.bsx")); }

	#[beet::test]
	fn watch_loads() { load(include_str!("../examples/watch.bsx")); }
}
