//! [`MomencePlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers Momence's tags.
#[derive(Debug, Default, Clone)]
pub struct MomencePlugin;

impl Plugin for MomencePlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<MomenceAccount>()
			.register_type::<Momence>();
	}
}

#[cfg(test)]
mod test {
	use crate::prelude::*;
	use beet::prelude::*;

	/// Load `markup` as an entry does, under this crate's plugin, failing on
	/// any tag or spread nothing registers.
	fn load(markup: &str) {
		let mut app = App::new();
		app.add_plugins((BeetPlugins, MomencePlugin));
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}

	#[beet::test]
	fn studio_loads() { load(include_str!("../examples/studio.bsx")); }

	#[beet::test]
	fn members_loads() { load(include_str!("../examples/members.bsx")); }
}
