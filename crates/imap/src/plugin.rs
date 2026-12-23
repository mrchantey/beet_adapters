//! The plugin registering this crate's tags and routes, so an entry resolves
//! them by tag.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// This crate's types, registered so an entry resolves them by tag.
#[derive(Default)]
pub struct ImapPlugin;

impl Plugin for ImapPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<ImapAccount>()
			.register_type::<Imap>();
	}
}

#[cfg(test)]
mod test {
	use crate::prelude::*;
	use beet::prelude::*;

	/// Loads as an entry does, under this crate's plugin, failing on any tag or
	/// spread nothing registers.
	#[beet::test]
	fn mail_loads() {
		let mut app = App::new();
		app.add_plugins((BeetPlugins, ImapPlugin));
		BsxParser::spawn_checked(
			app.world_mut(),
			include_str!("../examples/imap_mail.bsx"),
		)
		.unwrap();
	}
}
