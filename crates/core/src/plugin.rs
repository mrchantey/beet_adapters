//! The plugin registering what the core declares, so an entry resolves it by
//! tag.
use crate::prelude::*;
use beet::prelude::*;

/// The core's own tags and routes, installed by every adapter's plugin:
/// `app.install_types::<AdaptersCorePlugin>()` adds it once however many do.
#[derive(Default)]
pub struct AdaptersCorePlugin;

impl Plugin for AdaptersCorePlugin {
	fn build(&self, app: &mut App) {
		app
			// accounts
			.install_types::<VendorAccountRoutes>()
			.register_type::<UsesVendorAccount>()
			.register_type::<VendorAccountProducts>()
			.register_type::<AccountsList>()
			.register_type::<AccountsCheck>()
			.register_type::<AccountsTenants>()
			.register_type::<AccountsLogin>()
			.register_type::<AccountsLogout>()
			// verbs
			.register_type::<VerbLabels>()
			.register_type::<VerbRules>()
			.register_type::<RefuseStrangers>()
			.register_type::<RefuseAgents>()
			.register_type::<ApplyVerbRules>()
			.register_type::<RequireScopes>()
			// changes
			.install_types::<ChangeRoutes>()
			.register_type::<ChangeServer>()
			.register_type::<ChangesHook>()
			// contracts
			.register_type::<IcsFeed>()
			.register_type::<ServeBusyFeed>()
			.register_type::<BusyFeed>()
			.register_type::<LettingThreadFor>()
			.install_types::<VendorThreadPlugin>();
		for function in SitePages::functions().chain(LettingSite::functions()) {
			app.install(function);
		}
	}
}
