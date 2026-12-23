//! The plugin registering every enabled adapter, so an entry resolves its types
//! by tag.
use beet::prelude::*;

/// The types of every adapter whose feature is enabled.
#[derive(Default)]
pub struct AdaptersPlugin;

impl Plugin for AdaptersPlugin {
	fn build(&self, _app: &mut App) {}
}
