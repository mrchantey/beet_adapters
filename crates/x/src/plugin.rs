//! [`XPlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers [`XAccount`] and [`XPosts`].
#[derive(Debug, Default, Clone)]
pub struct XPlugin;

impl Plugin for XPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<XAccount>()
			.register_type::<XPosts>();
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
		app.add_plugins((BeetPlugins, XPlugin));
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}

	#[beet::test]
	fn posts_load() { load(include_str!("../examples/posts.bsx")); }
}
