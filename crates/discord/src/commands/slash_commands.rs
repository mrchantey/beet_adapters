//! [`SlashCommands`], a router's routes as Discord slash commands.
use crate::prelude::*;
use beet::prelude::*;
use twilight_model::application::command::Command;
use twilight_model::application::command::CommandOptionType;
use twilight_model::application::interaction::InteractionData;
use twilight_model::application::interaction::application_command::CommandDataOption;
use twilight_model::application::interaction::application_command::CommandOptionValue;
use twilight_model::id::marker::ApplicationMarker;

/// The slash commands the router of a [`DiscordCommands`] answers: one per route
/// with a static single-segment path, its description the route's and its
/// options the route's own params. A command's invocation is the request
/// [`Self::request`] builds, so `/roll sides:20` reaches `roll --sides=20`.
#[derive(Debug, Clone, Default, Deref)]
pub struct SlashCommands(Vec<Command>);

impl SlashCommands {
	/// The longest name and description Discord accepts.
	const MAX_NAME: usize = 32;
	const MAX_DESCRIPTION: usize = 100;
	/// The most global commands, and options of one, past which Discord
	/// refuses them all.
	const MAX_COMMANDS: usize = 100;
	const MAX_OPTIONS: usize = 25;

	/// The commands `tree`'s routes describe.
	pub fn of_tree(tree: &RouteTree) -> Self {
		tree.flatten_action_nodes()
			.into_iter()
			.filter_map(Self::command)
			.take(Self::MAX_COMMANDS)
			.collect::<Vec<_>>()
			.xmap(Self)
	}

	/// The command `node` describes, `None` for a route whose path is not a
	/// single static segment Discord can name.
	fn command(node: &ActionNode) -> Option<Command> {
		let path = node.path.annotated_path().to_string();
		let name = path.trim_matches('/');
		let nameable = node.path.is_static()
			&& !name.is_empty()
			&& !name.contains('/')
			&& name.len() <= Self::MAX_NAME
			&& name.chars().all(|char| {
				char.is_ascii_lowercase()
					|| char.is_ascii_digit()
					|| char == '-' || char == '_'
			});
		if !nameable {
			return None;
		}
		let description = Self::description(node.description(), name);
		// Discord refuses every command where a required option follows an
		// optional one
		let mut params = node.params.own_flags().collect::<Vec<_>>();
		params.sort_by_key(|param| !param.is_required());
		let command = params.into_iter().take(Self::MAX_OPTIONS).fold(
			Command::chat_input(name, description),
			|command, param| {
				command.with_simple_option(
					Self::option_kind(param.schema()),
					param.key(),
					Self::description(param.description(), param.key()),
					param.is_required(),
				)
			},
		);
		Some(command)
	}

	/// `description` cut to Discord's limit, else `fallback`, since Discord
	/// refuses an empty one.
	fn description(description: Option<&str>, fallback: &str) -> String {
		let description = description
			.map(|description| description.lines().next().unwrap_or_default())
			.filter(|description| !description.trim().is_empty())
			.unwrap_or(fallback);
		description.chars().take(Self::MAX_DESCRIPTION).collect()
	}

	/// The option type a param of `schema` takes, an optional param's its
	/// inner type's, since whether it is required is the option's own flag.
	fn option_kind(schema: &ValueSchema) -> CommandOptionType {
		match schema {
			ValueSchema::Optional(inner) => Self::option_kind(inner),
			ValueSchema::Bool(_) => CommandOptionType::Boolean,
			ValueSchema::I64(_) | ValueSchema::U64(_) => {
				CommandOptionType::Integer
			}
			ValueSchema::F64(_) => CommandOptionType::Number,
			_ => CommandOptionType::String,
		}
	}

	/// Register the commands of the nearest router above `tag` as the global
	/// commands of `application`, replacing whatever it registered before.
	pub(crate) async fn register(
		tag: &AsyncEntity,
		application: Id<ApplicationMarker>,
	) -> Result {
		let commands = tag
			.with_state::<AncestorQuery<&RouteTree>, _>(|entity, trees| {
				trees.get(entity).map(Self::of_tree)
			})
			.await?
			.map_err(|_| {
				bevyhow!("`<Discord/>` answers commands beneath a `<Router/>`")
			})?;
		let count = commands.len();
		tag.get_cloned::<DiscordHttpClient>()
			.await?
			.send(SetGlobalCommands::new(application, commands.0))
			.await?;
		info!("discord: registered {count} slash commands");
		OK
	}

	/// The request a slash command `interaction` makes, its name the path,
	/// each subcommand a segment below it and each option a param. `None`
	/// for an interaction carrying no command.
	pub fn request(interaction: &Interaction) -> Option<Request> {
		let Some(InteractionData::ApplicationCommand(data)) =
			interaction.data.as_ref()
		else {
			return None;
		};
		let mut path = vec![data.name.clone()];
		let mut params = Vec::new();
		Self::collect(&data.options, &mut path, &mut params);
		params
			.into_iter()
			.fold(
				Request::get(format!("/{}", path.join("/"))),
				|request, (key, value)| request.with_param(&key, &value),
			)
			.xsome()
	}

	/// Walk `options`, a subcommand a path segment and any other a param.
	fn collect(
		options: &[CommandDataOption],
		path: &mut Vec<String>,
		params: &mut Vec<(String, String)>,
	) {
		for option in options {
			let value = match &option.value {
				CommandOptionValue::SubCommand(inner)
				| CommandOptionValue::SubCommandGroup(inner) => {
					path.push(option.name.clone());
					Self::collect(inner, path, params);
					continue;
				}
				CommandOptionValue::String(value) => value.clone(),
				CommandOptionValue::Integer(value) => value.to_string(),
				CommandOptionValue::Number(value) => value.to_string(),
				CommandOptionValue::Boolean(value) => value.to_string(),
				CommandOptionValue::User(id) => id.to_string(),
				CommandOptionValue::Channel(id) => id.to_string(),
				CommandOptionValue::Role(id) => id.to_string(),
				CommandOptionValue::Mentionable(id) => id.to_string(),
				CommandOptionValue::Attachment(id) => id.to_string(),
				CommandOptionValue::Focused(value, _) => value.clone(),
			};
			params.push((option.name.clone(), value));
		}
	}
}

#[cfg(test)]
mod test {
	use crate::prelude::*;
	use beet::prelude::*;
	use beet_adapters_core::prelude::*;
	use twilight_model::application::command::CommandOptionType;

	/// The commands `examples/command_demo.bsx`'s router registers.
	fn demo_commands() -> SlashCommands {
		let mut app = App::new();
		app.add_plugins(BeetPlugins)
			.install_types::<AdaptersCorePlugin>()
			.add_plugins(DiscordPlugin);
		let world = app.world_mut();
		BsxParser::spawn_checked(
			world,
			include_str!("../../examples/command_demo.bsx"),
		)
		.unwrap();
		world.flush();
		let tree = world.query::<&RouteTree>().single(world).unwrap().clone();
		SlashCommands::of_tree(&tree)
	}

	#[beet::test]
	fn every_demo_route_is_a_command() {
		let mut names = demo_commands()
			.iter()
			.map(|command| command.name.clone())
			.collect::<Vec<_>>();
		names.sort();
		names.xpect_eq(vec![
			"count",
			"first",
			"guild-info",
			"roll",
			"uptime",
			"whoami",
		]);
	}

	#[beet::test]
	fn every_command_has_a_description() {
		for command in demo_commands().iter() {
			command.description.is_empty().xpect_false();
		}
	}

	/// Holds an item, its optional param's name sorting first.
	#[action(exchange)]
	#[derive(Default, Clone, Component, Reflect)]
	#[reflect(Component)]
	async fn Reserve(
		#[param] alias: Option<String>,
		#[param] item: String,
	) -> Result<String> {
		let _ = alias;
		item.xok()
	}

	#[beet::test]
	fn required_options_come_first() {
		let mut app = App::new();
		app.add_plugins(BeetPlugins).register_type::<Reserve>();
		let world = app.world_mut();
		BsxParser::spawn_checked(
			world,
			r#"<Router><Route path="reserve" {Reserve}/></Router>"#,
		)
		.unwrap();
		world.flush();
		let tree = world.query::<&RouteTree>().single(world).unwrap().clone();
		SlashCommands::of_tree(&tree)[0]
			.options
			.iter()
			.map(|option| option.name.as_str())
			.collect::<Vec<_>>()
			.xpect_eq(vec!["item", "alias"]);
	}

	#[beet::test]
	fn params_are_options() {
		let commands = demo_commands();
		let roll = commands
			.iter()
			.find(|command| command.name == "roll")
			.unwrap();
		roll.options.len().xpect_eq(1);
		roll.options[0].name.as_str().xpect_eq("sides");
		roll.options[0].kind.xpect_eq(CommandOptionType::Integer);
		roll.options[0].required.xpect_eq(Some(false));
	}
}
