//! [`CampaignMonitorPlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers Campaign Monitor's tags and its own verb.
#[derive(Debug, Default, Clone)]
pub struct CampaignMonitorPlugin;

impl Plugin for CampaignMonitorPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<CampaignMonitorAccount>()
			.register_type::<CampaignMonitor>()
			.register_type::<CampaignMonitorSendCampaign>();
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
		app.add_plugins((BeetPlugins, CampaignMonitorPlugin));
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}

	#[beet::test]
	fn newsletter_loads() { load(include_str!("../examples/newsletter.bsx")); }

	#[beet::test]
	fn watch_loads() { load(include_str!("../examples/watch.bsx")); }
}
