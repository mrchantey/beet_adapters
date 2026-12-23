//! [`GuildInfo`], a guild described.
use crate::prelude::*;
use beet::prelude::*;
use twilight_model::guild::Guild;

/// Describe a Discord server: its name, owner, members and channels.
///
/// The guild named by `id`, else the one the request arrived in
/// ([`DiscordArrival`]). Reaches Discord by [`DiscordHttpClient::of`].
#[action(route = "guild-info")]
#[derive(Default, Clone, Component, Reflect)]
#[reflect(Component)]
pub async fn GuildInfo(
	/// The guild's id, by default the one the request arrived in.
	#[param]
	id: Option<u64>,
	cx: ActionContext<Request>,
) -> Result<MediaBytes> {
	let guild_id = match id {
		Some(id) => Id::new_checked(id)
			.ok_or_else(|| bevyhow!("a guild id is never zero"))?,
		None => DiscordArrival::expect(&cx.input, "guild-info")?
			.guild_id()
			.ok_or_else(|| {
				bevyhow!("a direct message has no guild, so name one with --id")
			})?,
	};
	let http = DiscordHttpClient::of(&cx.caller, &cx.input).await?;
	let guild = http.send(GetGuild::new(guild_id).with_counts(true)).await?;
	let channels = http.send(GetGuildChannels::new(guild_id)).await?;
	MediaBytes::new_markdown(GuildInfo::describe(&guild, channels.len())).xok()
}

impl GuildInfo {
	/// `guild` as markdown.
	fn describe(guild: &Guild, channels: usize) -> String {
		let members = guild
			.approximate_member_count
			.map(|count| count.to_string())
			.unwrap_or_else(|| "unknown".into());
		format!(
			"**{}**\n- id: {}\n- owner: <@{}>\n- members: {members}\n- channels: {channels}",
			guild.name, guild.id, guild.owner_id,
		)
	}
}
