//! [`HubSpotPlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers HubSpot's tags.
#[derive(Debug, Default, Clone)]
pub struct HubSpotPlugin;

impl Plugin for HubSpotPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<HubSpotAccount>()
			.register_type::<HubSpot>();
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
		app.add_plugins((BeetPlugins, HubSpotPlugin));
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}

	#[beet::test]
	fn newsletter_loads() { load(include_str!("../examples/newsletter.bsx")); }

	#[beet::test]
	fn contacts_loads() { load(include_str!("../examples/contacts.bsx")); }
}
