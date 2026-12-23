//! [`AirtablePlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers Airtable's tags.
#[derive(Debug, Default, Clone)]
pub struct AirtablePlugin;

impl Plugin for AirtablePlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<AirtableAccount>()
			.register_type::<Airtable>();
	}
}

#[cfg(test)]
mod test {
	use crate::prelude::*;
	use beet::prelude::*;

	/// Loaded as an entry does, failing on any tag or spread nothing registers.
	#[beet::test]
	fn tables_load() {
		let mut app = App::new();
		app.add_plugins((BeetPlugins, AirtablePlugin));
		let markup = include_str!("../examples/tables.bsx");
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}
}
