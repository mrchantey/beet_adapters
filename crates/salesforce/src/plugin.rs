//! [`SalesforcePlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers Salesforce's tags.
#[derive(Debug, Default, Clone)]
pub struct SalesforcePlugin;

impl Plugin for SalesforcePlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<SalesforceAccount>()
			.register_type::<Salesforce>();
	}
}

#[cfg(test)]
mod test {
	use crate::prelude::*;
	use beet::prelude::*;

	/// The example loads as an entry does, under this crate's plugin, failing
	/// on any tag or spread nothing registers.
	#[beet::test]
	fn contacts_loads() {
		let mut app = App::new();
		app.add_plugins((BeetPlugins, SalesforcePlugin));
		let markup = include_str!("../examples/contacts.bsx");
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}
}
