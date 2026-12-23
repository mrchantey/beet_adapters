//! The commands `examples/command_demo.bsx` serves, each a route a
//! [`DiscordCommands`] registers as a slash command and answers to `!<name>`.
use crate::prelude::*;
use beet::prelude::*;

/// How long the bot has been connected.
#[action(route = "uptime")]
#[derive(Default, Clone, Component, Reflect)]
#[reflect(Component)]
pub async fn Uptime(cx: ActionContext<Request>) -> Result<MediaBytes> {
	let bot = DiscordArrival::expect(&cx.input, "uptime")?
		.tag()
		.get_cloned::<DiscordBot>()
		.await?;
	let secs = bot.connected().elapsed().as_secs();
	MediaBytes::new_markdown(format!(
		"⏱️ up {}h {}m {}s",
		secs / 3600,
		(secs % 3600) / 60,
		secs % 60
	))
	.xok()
}

/// Roll a die.
#[action(route = "roll")]
#[derive(Default, Clone, Component, Reflect)]
#[reflect(Component)]
pub async fn Roll(
	/// The die's sides, 6 by default.
	#[param]
	sides: Option<u32>,
) -> Result<MediaBytes> {
	let sides = sides.unwrap_or(6).clamp(2, 1000);
	let roll = rand::random_range(1..=sides);
	MediaBytes::new_markdown(format!("🎲 a d{sides} rolls **{roll}**")).xok()
}

/// Who you are to Discord.
#[action(route = "whoami")]
#[derive(Default, Clone, Component, Reflect)]
#[reflect(Component)]
pub async fn WhoAmI(cx: ActionContext<Request>) -> Result<MediaBytes> {
	let author = DiscordArrival::expect(&cx.input, "whoami")?
		.author()
		.ok_or_else(|| bevyhow!("the request names no author"))?;
	MediaBytes::new_markdown(format!(
		"**{}**\n- id: {}\n- bot: {}",
		author.global_name.as_deref().unwrap_or(&author.name),
		author.id,
		author.bot
	))
	.xok()
}

/// Count the messages in this channel, up to ten thousand.
#[action(route = "count")]
#[derive(Default, Clone, Component, Reflect)]
#[reflect(Component)]
pub async fn MessageCount(cx: ActionContext<Request>) -> Result<MediaBytes> {
	let channel = DiscordArrival::expect(&cx.input, "count")?
		.channel_id()
		.ok_or_else(|| bevyhow!("the request names no channel"))?;
	let count = DiscordHttpClient::of(&cx.caller, &cx.input)
		.await?
		.count_messages(channel)
		.await?;
	MediaBytes::new_markdown(format!("📊 {count} messages in <#{channel}>"))
		.xok()
}

/// Show the first message ever sent in this channel.
#[action(route = "first")]
#[derive(Default, Clone, Component, Reflect)]
#[reflect(Component)]
pub async fn FirstMessage(cx: ActionContext<Request>) -> Result<MediaBytes> {
	let channel = DiscordArrival::expect(&cx.input, "first")?
		.channel_id()
		.ok_or_else(|| bevyhow!("the request names no channel"))?;
	let message = DiscordHttpClient::of(&cx.caller, &cx.input)
		.await?
		.get_first_message(channel)
		.await?
		.ok_or_else(|| bevyhow!("nothing was ever said here"))?;
	MediaBytes::new_markdown(format!(
		"📜 the first message, by **{}**:\n> {}",
		message.author.name, message.content
	))
	.xok()
}
