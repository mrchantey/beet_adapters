//! [`StackExchangePlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers Stack Exchange's tags and verbs.
#[derive(Debug, Default, Clone)]
pub struct StackExchangePlugin;

impl Plugin for StackExchangePlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<StackExchangeAccount>()
			.register_type::<StackExchange>()
			.register_type::<StackExchangeSearchQuestions>()
			.register_type::<StackExchangeReadQuestion>()
			.register_type::<StackExchangePosts>()
			.register_type::<StackExchangeInbox>()
			.register_type::<StackExchangeAsk>()
			.register_type::<StackExchangeReply>()
			.register_type::<StackExchangeCreateComment>()
			.register_type::<StackExchangeAccept>()
			.register_type::<StackExchangeRemove>();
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
		app.add_plugins((BeetPlugins, StackExchangePlugin));
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}

	#[beet::test]
	fn questions_loads() { load(include_str!("../examples/questions.bsx")); }

	#[beet::test]
	fn watch_loads() { load(include_str!("../examples/watch.bsx")); }
}
