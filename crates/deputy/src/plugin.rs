//! The plugin registering this crate's tags and routes, so an entry resolves
//! them by tag.
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// This crate's types, registered so an entry resolves them by tag.
#[derive(Default)]
pub struct DeputyPlugin;

impl Plugin for DeputyPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>();
	}
}
