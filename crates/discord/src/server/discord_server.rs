//! [`DiscordServer`], Discord as a beet server.
use crate::prelude::*;
use beet::exports::futures_lite;
use beet::prelude::*;
use std::collections::HashSet;
use std::sync::Arc;
use twilight_model::application::interaction::InteractionType;
use twilight_model::channel::message::Message;
use twilight_model::gateway::Intents;
use twilight_model::gateway::event::DispatchEvent;
use twilight_model::gateway::event::GatewayEvent;
use twilight_model::gateway::payload::incoming::GuildCreate;
use twilight_model::http::interaction::InteractionResponse;
use twilight_model::id::marker::ApplicationMarker;

/// Discord as a server: holds the bot's gateway connection open and answers
/// each message and slash command it is addressed by with a request to its
/// router child, sending the response back into Discord.
///
/// ```bsx
/// <DiscordServer {CallOnReady}>
/// 	<Router {HelpHandler}>
/// 		<Uptime/>
/// 	</Router>
/// </DiscordServer>
/// ```
///
/// Three things become requests, each stamped with its [`DiscordArrival`]:
///
/// - a slash command, `/roll sides:20`, is `roll --sides=20`, answered as
///   the interaction's reply;
/// - a message opening with the [`prefix`](Self::prefix), `!roll --sides=20`,
///   is the same command, answered as a reply to the message;
/// - any other message addressed to the bot, in a direct message, mentioning
///   it, or in a channel named after it, is a conversation: a `POST` to
///   `channels/<channel id>` with its `content` and `author` as params,
///   answered in the channel. A router with no such route leaves it
///   unanswered, so a bot of commands alone ignores chatter.
///
/// On connecting it registers a global slash command for each route of its
/// router with a static single-segment path, the route's params as its
/// options ([`SlashCommands`]).
///
/// It logs in as the bot its [`DiscordHttpClient`] authenticates as, the
/// token the record it names, `DISCORD_TOKEN` by default, read by name from
/// the server ([`StoredSecret::nearest`]):
/// `<DiscordServer {DiscordHttpClient{token:"MY_BOT_TOKEN"}}>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component, Default)]
#[require(DiscordHttpClient)]
#[component(on_add = hook_ext::component_hook(DiscordServer::add_facet))]
pub struct DiscordServer {
	/// The prefix marking a message as a command, `!` by default.
	pub prefix: SmolStr,
	/// Whether a bare start boots this server, `true` by default; cleared,
	/// only `--server=discord` boots it.
	pub default_boot: bool,
	/// Whether connecting registers the router's routes as global slash
	/// commands, `true` by default.
	pub register_commands: bool,
}

impl Default for DiscordServer {
	fn default() -> Self {
		Self {
			prefix: "!".into(),
			default_boot: true,
			register_commands: true,
		}
	}
}

impl DiscordServer {
	/// The gateway events the server reads: guilds and their channels,
	/// messages and their content. Interactions need no intent.
	pub fn intents() -> Intents {
		Intents::GUILDS
			| Intents::GUILD_MESSAGES
			| Intents::DIRECT_MESSAGES
			| Intents::MESSAGE_CONTENT
	}

	/// This server's [`RunningSet`] facet: connect, then answer until the
	/// gateway closes or the shutdown signal resolves.
	fn add_facet(&self) -> impl FnOnce(&mut EntityCommands) + use<> {
		let server = self.clone();
		move |entity: &mut EntityCommands| {
			let default_boot = server.default_boot;
			RunningSet::<Request, Response>::add(
				entity,
				"discord",
				move |request: &Request| {
					ServerFilter::selects(
						request.params(),
						"discord",
						default_boot,
					)
				},
				move |entity, _request, shutdown| {
					Box::pin(serve_discord(entity, server.clone(), shutdown))
				},
			);
		}
	}
}

/// Race the connection against the shutdown signal, so a teardown drops the
/// gateway rather than leaving it running unserved.
async fn serve_discord(
	entity: AsyncEntity,
	server: DiscordServer,
	shutdown: OnceValueRx<()>,
) -> Result {
	futures_lite::future::or(discord_loop(entity, server), async move {
		shutdown.wait().await;
		Result::Ok(())
	})
	.await
}

/// Connect, then turn each event the bot is addressed by into a request,
/// each answered in a task of its own so a slow route holds up no other.
async fn discord_loop(entity: AsyncEntity, server: DiscordServer) -> Result {
	// connect
	let http = DiscordHttpClient::of(&entity).await?;
	let gateway = GatewayConfig {
		token: http.auth()?.expose().to_string(),
		intents: DiscordServer::intents(),
		shard: None,
	}
	.connect()
	.await
	.map_err(|err| bevyhow!("the discord gateway refused to connect: {err}"))?;
	let spawner = entity
		.world()
		.with(|world: &mut World| world.resource::<AsyncSpawner>().clone())
		.await;
	info!("discord gateway connected");

	// the bot, known once ready, and the channels named after it
	let mut bot: Option<DiscordBot> = None;
	let mut own_channels = HashSet::<Id<ChannelMarker>>::new();
	let mut answers = Vec::<AsyncTask>::new();
	while let Ok(event) = gateway.events.recv().await {
		let GatewayEvent::Dispatch(_, dispatch) = event else {
			continue;
		};
		let answer = match (dispatch, &bot) {
			(DispatchEvent::Ready(ready), _) => {
				let ready_bot = DiscordBot::new(&ready);
				info!("discord bot ready: {}", ready_bot.name());
				entity.insert(ready_bot.clone()).await?;
				if server.register_commands {
					SlashCommands::register(&entity, &http, &ready_bot).await?;
				}
				bot = Some(ready_bot);
				continue;
			}
			(DispatchEvent::GuildCreate(guild), Some(bot)) => {
				if let GuildCreate::Available(guild) = *guild {
					own_channels.extend(
						guild
							.channels
							.iter()
							.filter(|channel| bot.owns_channel(channel))
							.map(|channel| channel.id),
					);
				}
				continue;
			}
			(DispatchEvent::MessageCreate(message), Some(bot)) => {
				let owned = own_channels.contains(&message.channel_id);
				match Addressed::of(&message.0, bot, &server.prefix, owned) {
					Addressed::Command(line) => DiscordAnswer::Command {
						request: Request::from_cli_str(&line),
						message: message.0.into(),
					},
					Addressed::Conversation(content) => {
						DiscordAnswer::Conversation {
							content,
							message: message.0.into(),
						}
					}
					Addressed::Ignored => continue,
				}
			}
			(DispatchEvent::InteractionCreate(interaction), Some(bot)) => {
				match interaction.kind {
					InteractionType::Ping => DiscordAnswer::Pong {
						interaction: interaction.0.into(),
					},
					InteractionType::ApplicationCommand => {
						let Some(request) =
							SlashCommands::request(&interaction.0)
						else {
							continue;
						};
						DiscordAnswer::Interaction {
							request,
							application: bot.application_id(),
							interaction: interaction.0.into(),
						}
					}
					_ => continue,
				}
			}
			_ => continue,
		};
		answers.retain(|task| !task.is_finished());
		let entity = entity.clone();
		let http = http.clone();
		answers.push(spawner.spawn(async move {
			if let Err(err) = answer.send(entity, http).await {
				error!("discord: {err}");
			}
		}));
	}
	bevybail!("the discord gateway closed")
}

/// What a message is to a bot reading it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Addressed {
	/// A command, the line after the prefix.
	Command(String),
	/// A conversation, its content with the bot's mention removed.
	Conversation(String),
	/// Neither: a bot's own message or another's, or chatter not addressed
	/// to the bot.
	Ignored,
}

impl Addressed {
	/// What `message` is to `bot`, commands opening with `prefix`, `owned`
	/// where its channel is named after the bot.
	fn of(
		message: &Message,
		bot: &DiscordBot,
		prefix: &str,
		owned: bool,
	) -> Self {
		if message.author.bot {
			return Self::Ignored;
		}
		if let Some(line) = message.content.strip_prefix(prefix)
			&& !prefix.is_empty()
		{
			return Self::Command(line.trim().to_string());
		}
		let mentioned = message
			.mentions
			.iter()
			.any(|mention| mention.id == bot.user_id());
		let direct = message.guild_id.is_none();
		match direct || mentioned || owned {
			true => Self::Conversation(bot.strip_mention(&message.content)),
			false => Self::Ignored,
		}
	}
}

/// One answer a [`DiscordServer`] owes, sent in its own task.
enum DiscordAnswer {
	/// A prefixed command, answered as a reply to its message.
	Command {
		request: Request,
		message: Arc<Message>,
	},
	/// A conversation message, answered in its channel.
	Conversation {
		content: String,
		message: Arc<Message>,
	},
	/// A slash command, answered as the interaction's reply.
	Interaction {
		request: Request,
		application: Id<ApplicationMarker>,
		interaction: Arc<Interaction>,
	},
	/// Discord's liveness check of an interactions endpoint.
	Pong { interaction: Arc<Interaction> },
}

impl DiscordAnswer {
	/// Dispatch the request through the server's router child and send the
	/// response back into Discord.
	async fn send(
		self,
		server: AsyncEntity,
		http: DiscordHttpClient,
	) -> Result {
		match self {
			Self::Command { request, message } => {
				let request =
					DiscordArrival::Message(message.clone()).stamp(request);
				let text = dispatch(&server, request).await?.text;
				for chunk in message_ext::chunks(&text) {
					http.send(
						CreateMessage::new(message.channel_id)
							.content(chunk)
							.reply_to(message.id),
					)
					.await?;
				}
			}
			Self::Conversation { content, message } => {
				let request =
					Request::post(format!("/channels/{}", message.channel_id))
						.with_param("content", &content)
						.with_param("author", &message.author.name);
				let request =
					DiscordArrival::Message(message.clone()).stamp(request);
				http.send(CreateTypingTrigger::new(message.channel_id))
					.await?;
				let answer = dispatch(&server, request).await?;
				if answer.status == StatusCode::NOT_FOUND {
					debug!(
						"discord: no conversation route for channel {}",
						message.channel_id
					);
					return Ok(());
				}
				for chunk in message_ext::chunks(&answer.text) {
					http.send(
						CreateMessage::new(message.channel_id).content(chunk),
					)
					.await?;
				}
			}
			Self::Interaction {
				request,
				application,
				interaction,
			} => {
				// deferred first: an interaction unanswered for three
				// seconds fails, and a route may take longer
				http.send(CreateInteractionResponse::new(
					interaction.id,
					interaction.token.clone(),
					InteractionResponse::defer(),
				))
				.await?;
				let request = DiscordArrival::Interaction(interaction.clone())
					.stamp(request);
				let text = dispatch(&server, request).await?.text;
				let mut chunks = message_ext::chunks(&text).into_iter();
				let first = chunks.next().unwrap_or_default();
				http.send(
					EditOriginalInteractionResponse::new(
						application,
						interaction.token.clone(),
					)
					.content(first),
				)
				.await?;
				for chunk in chunks {
					http.send(
						CreateFollowup::new(
							application,
							interaction.token.clone(),
						)
						.content(chunk),
					)
					.await?;
				}
			}
			Self::Pong { interaction } => {
				http.send(CreateInteractionResponse::new(
					interaction.id,
					interaction.token.clone(),
					InteractionResponse::pong(),
				))
				.await?;
			}
		}
		Ok(())
	}
}

/// A dispatched request's answer, its status and its body as text.
struct DispatchAnswer {
	status: StatusCode,
	text: String,
}

/// Dispatch `request` through the server's router child, in markdown,
/// Discord's own formatting.
async fn dispatch(
	server: &AsyncEntity,
	request: Request,
) -> Result<DispatchAnswer> {
	let response = server
		.exchange_child(request.with_header::<header::Accept>(vec![
			MediaType::Markdown,
			MediaType::Text,
		]))
		.await;
	let status = response.status();
	let text = response.text().await?;
	Ok(DispatchAnswer { status, text })
}

#[cfg(test)]
mod tests {
	use super::*;

	fn message(content: &str, guild: bool, mentions_bot: bool) -> Message {
		let mut message = DiscordBot::message_fixture(content);
		if !guild {
			message.guild_id = None;
		}
		if mentions_bot {
			message
				.mentions
				.push(DiscordBot::fixture().mention_fixture());
		}
		message
	}

	#[beet::test]
	fn a_prefixed_message_is_a_command() {
		Addressed::of(
			&message("!roll --sides=20", true, false),
			&DiscordBot::fixture(),
			"!",
			false,
		)
		.xpect_eq(Addressed::Command("roll --sides=20".into()));
	}

	#[beet::test]
	fn guild_chatter_is_ignored() {
		Addressed::of(
			&message("hello all", true, false),
			&DiscordBot::fixture(),
			"!",
			false,
		)
		.xpect_eq(Addressed::Ignored);
	}

	#[beet::test]
	fn a_mention_is_a_conversation() {
		let bot = DiscordBot::fixture();
		Addressed::of(
			&message(&format!("<@{}> hi there", bot.user_id()), true, true),
			&bot,
			"!",
			false,
		)
		.xpect_eq(Addressed::Conversation("hi there".into()));
	}

	#[beet::test]
	fn a_direct_message_is_a_conversation() {
		Addressed::of(
			&message("hi", false, false),
			&DiscordBot::fixture(),
			"!",
			false,
		)
		.xpect_eq(Addressed::Conversation("hi".into()));
	}

	#[beet::test]
	fn the_bots_own_channel_is_a_conversation() {
		Addressed::of(
			&message("hi", true, false),
			&DiscordBot::fixture(),
			"!",
			true,
		)
		.xpect_eq(Addressed::Conversation("hi".into()));
	}

	#[beet::test]
	fn a_bot_is_never_answered() {
		let mut message = message("!roll", false, false);
		message.author.bot = true;
		Addressed::of(&message, &DiscordBot::fixture(), "!", false)
			.xpect_eq(Addressed::Ignored);
	}
}
