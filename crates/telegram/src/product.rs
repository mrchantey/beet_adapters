//! [`Telegram`], the product's tag.
use crate::hook::*;
use crate::link::*;
use crate::posts::*;
use crate::prelude::*;
use crate::reader::*;
use crate::threads::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The chats, groups and channels of a Telegram bot, as [`VendorThreads`].
///
/// ```bsx
/// <Telegram account=$entity:garden watch=["posts"] {PostArrivals}/>
/// ```
///
/// Watching `posts` beneath a `<ChangeServer/>` holds a request open that
/// Telegram answers as something is said. A runtime with a public address may
/// have it posted there instead, by `changes/register`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Telegram>)]
pub struct Telegram {
	/// The [`TelegramAccount`] it works as.
	#[entities]
	pub account: Entity,
	/// The verbs to mount, ie `vendor-threads/send`, or `vendor-threads` for
	/// each of its reads.
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// The resources to watch, `posts` being the one there is.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
}

impl ProductTag for Telegram {
	const ID: &'static str = "telegram";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	/// A bot's token has none, a chat saying what the bot may do in it.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }
	fn land(&self, mount: &mut ProductMount) -> Result {
		let client = TelegramClient::new(mount.api(
			TelegramClient::base()?,
			Audience::Account,
			TelegramReader,
		)?);
		let files = mount.api(
			TelegramThreads::files_base()?,
			Audience::Account,
			TelegramReader,
		)?;
		let link = TelegramLink::new(client.clone(), mount.account()?.name());
		mount.own(client);
		mount.feed(TelegramPosts(link.clone()));
		mount.hook(TelegramHook(link.clone()));
		mount.contract(VendorThreads::new(TelegramThreads { link, files }))
	}
}
