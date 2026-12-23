//! [`Discord`], the product's tag.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The channels, threads and direct messages of a Discord bot, as
/// [`VendorThreads`].
///
/// ```bsx
/// <Discord account=$entity:bot watch=["posts"] {PostArrivals}/>
/// ```
///
/// Watching `posts` holds the bot's gateway open beneath a `<ChangeServer/>`:
/// each message lands as it is said, and what was said while the gateway was
/// closed is asked for by the minute. [`DiscordCommands`] spread beside it
/// answers `!` and slash commands off the same connection.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Discord>)]
pub struct Discord {
	/// The [`DiscordAccount`] it works as.
	#[entities]
	pub account: Entity,
	/// The verbs to mount, ie `vendor-threads/list`, or `vendor-threads` for
	/// each of its reads.
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// The resources to watch, `posts` being the one there is.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to ask for what the gateway missed, by the minute where it
	/// is not said.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl ProductTag for Discord {
	const ID: &'static str = "discord";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	/// A bot's token has permissions in each guild rather than scopes.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }
	fn land(&self, mount: &mut ProductMount) -> Result {
		let api = mount.api(
			DiscordHttpClient::base()?,
			Audience::Account,
			DiscordReader,
		)?;
		let files =
			mount.open_api(DiscordThreads::files_base()?, StatusReader)?;
		let http = DiscordHttpClient::new(api);
		let account = mount.account()?;
		let link = DiscordLink::new(http.clone(), account.name());
		let gateway = DiscordGateway::new(
			link.clone(),
			mount.tag().clone(),
			account.secret().clone(),
		);
		let posts = DiscordPosts::new(link.clone(), mount.tag().clone());
		mount.own(http);
		mount.feed(posts);
		mount.socket(gateway);
		mount.contract(VendorThreads::new(DiscordThreads::new(link, files)))
	}
}
