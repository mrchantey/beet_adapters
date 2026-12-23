//! [`Slack`], the product's tag.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The channels, direct messages and threads of a Slack app, as
/// [`VendorThreads`].
///
/// ```bsx
/// <Slack account=$entity:work watch=["posts"] {PostArrivals}/>
/// ```
///
/// Watching `posts` beneath a `<ChangeServer/>` holds a Socket Mode connection
/// open where the account names an `app_token`, each message landing as it is
/// said. What was said while it was closed is asked for.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Slack>)]
pub struct Slack {
	/// The [`SlackAccount`] it works as.
	#[entities]
	pub account: Entity,
	/// The verbs to mount, ie `vendor-threads/list`, or `vendor-threads` for
	/// each of its reads.
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// The resources to watch, `posts` being the one there is.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to ask for what no connection told of: by the minute where it
	/// is not said, and every five beside a connection.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl ProductTag for Slack {
	const ID: &'static str = "slack";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	/// A bot's token does not say what it may do, and a refusal names the
	/// scope it wants.
	fn scopes() -> Vec<ScopeNeed> {
		const READ: &str = "channels:read groups:read im:read mpim:read";
		const HISTORY: &str =
			"channels:history groups:history im:history mpim:history";
		[
			("vendor-threads/list", format!("{READ} users:read")),
			("vendor-threads/history", format!("{HISTORY} users:read")),
			("vendor-threads/actors", format!("{READ} users:read")),
			("vendor-threads/file", "files:read".to_string()),
			// a file sent is asked after, to learn its message
			(
				"vendor-threads/send",
				"chat:write files:write files:read".to_string(),
			),
			("vendor-threads/edit", "chat:write".to_string()),
			("vendor-threads/delete", "chat:write".to_string()),
			("vendor-threads/open", "im:write users:read".to_string()),
			(
				"vendor-threads/mark-read",
				"channels:manage groups:write im:write mpim:write".to_string(),
			),
			("watch/posts", format!("{READ} {HISTORY} users:read")),
		]
		.into_iter()
		.map(|(used_by, scopes)| ScopeNeed {
			used_by,
			any_of: vec![ScopeSet::parse(&scopes)],
		})
		.collect()
	}
	fn land(&self, mount: &mut ProductMount) -> Result {
		let base = SlackClient::base()?;
		let client = SlackClient::new(mount.api(
			base.clone(),
			Audience::Account,
			SlackReader,
		)?);
		// the files kept there want the token, and an address to upload to
		// does not
		let files = SlackThreads::files_base()?;
		let kept = mount.api(files.clone(), Audience::Account, StatusReader)?;
		let uploads = mount.open_api(files, StatusReader)?;
		let link = SlackLink::new(client.clone(), mount.account()?.name());
		let app_token = mount.vendor::<SlackAccount>()?.app_token;
		mount.own(client);
		mount.feed(SlackPosts::new(link.clone(), app_token.is_some()));
		if let Some(app_token) = app_token {
			let opener = SlackClient::new(mount.keyed_api(
				base,
				&app_token,
				KeyPlacement::Bearer,
				SlackReader,
			)?);
			mount.socket(SlackSocket::new(link.clone(), opener));
		}
		mount.contract(VendorThreads::new(SlackThreads::new(
			link, kept, uploads,
		)))
	}
}
