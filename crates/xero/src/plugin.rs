//! [`XeroPlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers Xero's tags and its own verbs.
#[derive(Debug, Default, Clone)]
pub struct XeroPlugin;

impl Plugin for XeroPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<XeroAccount>()
			.register_type::<Xero>()
			.register_type::<XeroDraftInvoice>()
			.register_type::<XeroApproveInvoice>();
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
		app.add_plugins((BeetPlugins, XeroPlugin));
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}

	#[beet::test]
	fn accounting_loads() { load(include_str!("../examples/accounting.bsx")); }

	#[beet::test]
	fn contacts_loads() { load(include_str!("../examples/contacts.bsx")); }
}
