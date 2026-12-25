//! [`DiscordCommands`], a router's routes answered in Discord.
use crate::prelude::*;
use beet::prelude::*;
use std::sync::Arc;
use twilight_model::application::interaction::InteractionType;
use twilight_model::channel::message::AllowedMentions;
use twilight_model::channel::message::Message;
use twilight_model::http::interaction::InteractionResponse;
use twilight_model::id::marker::ApplicationMarker;

/// Answers commands given in Discord with the routes of the nearest router
/// above, spread on a [`Discord`] watching its `posts`:
///
/// ```bsx
/// <ChangeServer {CallOnReady}>
/// 	<DiscordAccount bx:ref="bot" name="bot" secret="BOT_DISCORD"/>
/// 	<Router {HelpHandler}>
/// 		<Discord account=$entity:bot watch=["posts"] {(PostArrivals, DiscordCommands)}/>
/// 		<Route path="uptime" {Uptime}/>
/// 	</Router>
/// </ChangeServer>
/// ```
///
/// Two things become a request, each stamped with its [`DiscordArrival`]:
///
/// - a slash command, `/roll sides:20`, is `roll --sides=20`, answered as the
///   interaction's reply;
/// - a message opening with the [`prefix`](Self::prefix), `!roll --sides=20`,
///   is the same command, answered as a reply to the message, and is never
///   one of the `posts`.
///
/// Each is a stranger's, anybody in a guild being able to give one, so no verb
/// answers it.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub struct DiscordCommands {
	/// What a message opens with to be a command, `!` by default, and nothing
	/// for slash commands alone.
	pub prefix: SmolStr,
	/// Whether each route with a static path of one segment is registered as a
	/// global slash command once the gateway is ready, `true` by default
	/// ([`SlashCommands`]).
	pub register: bool,
}

impl Default for DiscordCommands {
	fn default() -> Self {
		Self {
			prefix: "!".into(),
			register: true,
		}
	}
}

impl DiscordCommands {
	/// The prefix of the commands `tag` answers, `None` where it answers none.
	pub(crate) async fn prefix(tag: &AsyncEntity) -> Option<SmolStr> {
		tag.get_cloned::<Self>()
			.await
			.ok()
			.map(|commands| commands.prefix)
	}

	/// Register the routes beside `tag` as the slash commands of
	/// `application`, where it answers any.
	///
	/// ## Errors
	///
	/// Errors where `tag` is gone. A refusal is logged, the commands registered
	/// before then standing.
	pub(crate) async fn register(
		tag: &AsyncEntity,
		application: Id<ApplicationMarker>,
	) -> Result {
		let is_asked = tag
			.get_cloned::<Self>()
			.await
			.is_ok_and(|commands| commands.register);
		if !is_asked {
			return OK;
		}
		tag.run_async_local(async move |tag| {
			if let Err(err) = SlashCommands::register(&tag, application).await {
				error!("discord: no slash command was registered: {err}");
			}
		})
		.await
	}

	/// Answer the command `line` that `message` gave, in a task of its own, so
	/// a slow route holds up no other.
	pub(crate) async fn answer_message(
		tag: &AsyncEntity,
		line: String,
		message: Message,
	) -> Result {
		let message = Arc::new(message);
		let command = DiscordCommand::Message(message.clone());
		Self::answer(tag, async move |tag, http| {
			let request = Request::from_cli_str(&line);
			let text = Self::dispatch(&tag, command, request).await?;
			for chunk in message_ext::chunks(&text) {
				http.send(
					CreateMessage::new(message.channel_id)
						.content(chunk)
						.reply_to(message.id)
						.allowed_mentions(Self::pings()),
				)
				.await?;
			}
			OK
		})
		.await
	}

	/// Answer `interaction`, where it is a command.
	pub(crate) async fn answer_interaction(
		tag: &AsyncEntity,
		interaction: Interaction,
	) -> Result {
		if tag.get_cloned::<Self>().await.is_err() {
			return OK;
		}
		let interaction = Arc::new(interaction);
		Self::answer(tag, async move |tag, http| {
			let respond = |response| {
				http.send(CreateInteractionResponse::new(
					interaction.id,
					interaction.token.clone(),
					response,
				))
			};
			if interaction.kind == InteractionType::Ping {
				return respond(InteractionResponse::pong()).await;
			}
			let Some(request) = SlashCommands::request(&interaction) else {
				return OK;
			};
			// 1. deferred first: one unanswered for three seconds fails, and a
			// route may take longer
			respond(InteractionResponse::defer()).await?;
			// 2. the answer, in as many messages as it takes
			let command = DiscordCommand::Interaction(interaction.clone());
			let text = Self::dispatch(&tag, command, request).await?;
			let mut chunks = message_ext::chunks(&text).into_iter();
			let first = chunks.next().unwrap_or_default();
			let application = interaction.application_id;
			let token = &interaction.token;
			http.send(
				EditOriginalInteractionResponse::new(application, token)
					.content(first)
					.allowed_mentions(Self::pings()),
			)
			.await?;
			for chunk in chunks {
				http.send(
					CreateFollowup::new(application, token)
						.content(chunk)
						.allowed_mentions(Self::pings()),
				)
				.await?;
			}
			OK
		})
		.await
	}

	/// Run `answer` as a task of `tag`, ending with it.
	async fn answer<Fut>(
		tag: &AsyncEntity,
		answer: impl 'static + Send + FnOnce(AsyncEntity, DiscordHttpClient) -> Fut,
	) -> Result
	where
		Fut: 'static + Future<Output = Result>,
	{
		let http = tag.get_cloned::<DiscordHttpClient>().await?;
		tag.run_async_local(async move |tag| {
			if let Err(err) = answer(tag, http).await {
				error!("discord: a command was not answered: {err}");
			}
		})
		.await
	}

	/// What the nearest router above `tag` answers `request` with, in Discord's
	/// own markdown.
	async fn dispatch(
		tag: &AsyncEntity,
		command: DiscordCommand,
		request: Request,
	) -> Result<String> {
		let router = tag
			.with_state::<AncestorQuery<Entity, With<Router>>, _>(
				|entity, routers| routers.get(entity),
			)
			.await?
			.map_err(|_| {
				bevyhow!("`<Discord/>` answers commands beneath a `<Router/>`")
			})?;
		let request = DiscordArrival::new(tag.clone(), command).stamp(request);
		// anybody may give one, so it is nobody the router knows
		let request = Arrival::now().stamp(request);
		tag.world()
			.entity(router)
			.exchange(request.with_header::<header::Accept>(vec![
				MediaType::Markdown,
				MediaType::Text,
			]))
			.await
			.text()
			.await
	}

	/// A route's answer may hold what somebody typed, so it rings nobody but
	/// the one it answers.
	fn pings() -> AllowedMentions {
		AllowedMentions {
			replied_user: true,
			..default()
		}
	}
}
