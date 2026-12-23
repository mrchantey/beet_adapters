//! [`LinkedInPlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers LinkedIn's tags.
#[derive(Debug, Default, Clone)]
pub struct LinkedInPlugin;

impl Plugin for LinkedInPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<LinkedInAccount>()
			.register_type::<LinkedInPage>()
			.register_type::<LinkedInProfile>();
	}
}

#[cfg(test)]
mod test {
	use crate::prelude::*;
	use beet::prelude::*;

	/// Each example loads as an entry does, under this crate's plugin, failing
	/// on any tag or spread nothing registers.
	#[beet::test]
	fn examples_load() {
		for markup in [
			include_str!("../examples/page.bsx"),
			include_str!("../examples/profile.bsx"),
		] {
			let mut app = App::new();
			app.add_plugins((BeetPlugins, LinkedInPlugin));
			BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
		}
	}
}
