//! [`DropboxPlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers Dropbox's tags.
#[derive(Debug, Default, Clone)]
pub struct DropboxPlugin;

impl Plugin for DropboxPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<DropboxAccount>()
			.register_type::<Dropbox>();
	}
}

#[cfg(test)]
mod test {
	use crate::prelude::*;
	use beet::prelude::*;

	/// The example loads as an entry does, under this crate's plugin, failing
	/// on any tag or spread nothing registers.
	#[beet::test]
	fn files_loads() {
		let mut app = App::new();
		app.add_plugins((BeetPlugins, DropboxPlugin));
		let markup = include_str!("../examples/files.bsx");
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}
}
