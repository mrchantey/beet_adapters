//! [`WordPressPlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers WordPress's tags.
#[derive(Debug, Default, Clone)]
pub struct WordPressPlugin;

impl Plugin for WordPressPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<WordPressAccount>()
			.register_type::<WordPress>();
	}
}

#[cfg(test)]
mod test {
	use crate::prelude::*;
	use beet::prelude::*;

	/// The scene loads as an entry does, under this crate's plugin, failing on
	/// any tag or spread nothing registers.
	#[beet::test]
	fn articles_loads() {
		let mut app = App::new();
		app.add_plugins((BeetPlugins, WordPressPlugin));
		BsxParser::spawn_checked(
			app.world_mut(),
			include_str!("../examples/articles.bsx"),
		)
		.unwrap();
	}
}
