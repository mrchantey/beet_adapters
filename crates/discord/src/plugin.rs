//! The plugin registering every tag, route action and reflect type this crate
//! defines, so an entry resolves them by tag.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// This crate's types, registered so an entry resolves them by tag, and the
/// core's.
#[derive(Default)]
pub struct DiscordPlugin;

impl Plugin for DiscordPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<DiscordAccount>()
			.register_type::<Discord>()
			.register_type::<DiscordCommands>()
			.register_type::<GuildInfo>()
			.register_type::<Uptime>()
			.register_type::<Roll>()
			.register_type::<WhoAmI>()
			.register_type::<MessageCount>()
			.register_type::<FirstMessage>();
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
		app.add_plugins((BeetPlugins, DiscordPlugin));
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}

	#[beet::test]
	fn chatbot_loads() { load(include_str!("../examples/chatbot.bsx")); }

	#[beet::test]
	fn chatbot_thread_loads() {
		load(include_str!("../examples/templates/VendorThread.bsx"));
	}

	#[beet::test]
	fn command_demo_loads() {
		load(include_str!("../examples/command_demo.bsx"));
	}

	#[beet::test]
	fn http_api_loads() { load(include_str!("../examples/http_api.bsx")); }

	/// The deploy renders with no cloud account: the stack's parameter for
	/// each secret, which the box reads its token and key from, and a unit
	/// booting the bot.
	#[beet::test]
	fn chatbot_deploy_renders() {
		let mut app = App::new();
		app.add_plugins((BeetPlugins, DiscordPlugin));
		let world = app.world_mut();
		// the plaintext index the launch's `<Secrets/>` load inserts, which
		// versions each parameter
		let mut index = SecretsDocument::default();
		index.groups.insert("default".into(), SecretsGroup {
			recipients: Vec::new(),
			secrets: ["DISCORD_TOKEN", "OPENAI_API_KEY"]
				.map(|name| {
					(name.into(), SecretRecord {
						role: Some(SecretRole::EnvVar),
						modified: Some(Timestamp::from_millis(
							1_760_000_000_000,
						)),
						..default()
					})
				})
				.into_iter()
				.collect(),
		});
		world.spawn(index);
		BsxParser::spawn_checked(
			world,
			include_str!("../examples/chatbot_deploy.bsx"),
		)
		.unwrap();
		world.flush();
		let config = RenderScope::render_all(world)
			.unwrap()
			.into_iter()
			.map(RenderScope::finish)
			.collect::<Result<Vec<_>>>()
			.unwrap()
			.pop()
			.unwrap()
			.2
			.to_json_string();
		// labels are kebab cased into the parameter's name, the box's read
		// of `DISCORD_TOKEN` composing the same one
		(&config).xpect_contains("/beet-discord-chatbot/dev/discord-token");
		(&config).xpect_contains("/beet-discord-chatbot/dev/openai-api-key");
		// the box boots the bot, its route the one the unit dispatches
		config.xpect_contains("app --server=changes serve");
	}
}
