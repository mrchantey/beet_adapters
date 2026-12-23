//! [`WebflowPlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers Webflow's tags.
#[derive(Debug, Default, Clone)]
pub struct WebflowPlugin;

impl Plugin for WebflowPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<WebflowAccount>()
			.register_type::<Webflow>();
	}
}

#[cfg(test)]
mod test {
	use crate::prelude::*;
	use beet::prelude::*;

	/// Loaded as an entry does, failing on any tag or spread nothing registers.
	fn loads(markup: &str) {
		let mut app = App::new();
		app.add_plugins((BeetPlugins, WebflowPlugin));
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}

	#[beet::test]
	fn articles_load() { loads(include_str!("../examples/articles.bsx")); }

	#[beet::test]
	fn enquiries_load() { loads(include_str!("../examples/enquiries.bsx")); }
}
