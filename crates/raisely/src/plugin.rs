//! [`RaiselyPlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers Raisely's tags and its own verb.
#[derive(Debug, Default, Clone)]
pub struct RaiselyPlugin;

impl Plugin for RaiselyPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<RaiselyAccount>()
			.register_type::<Raisely>()
			.register_type::<RaiselyDonation>();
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
		app.add_plugins((BeetPlugins, RaiselyPlugin));
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}

	#[beet::test]
	fn donations_loads() { load(include_str!("../examples/donations.bsx")); }
}
