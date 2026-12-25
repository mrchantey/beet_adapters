//! [`Pinterest`], the tag.
use crate::prelude::*;
use crate::social::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The boards and pins of a [`PinterestAccount`], each a verb of Pinterest's
/// own, and where it names a `board` the pins on it as posts, on
/// [`SocialClient`].
///
/// ```bsx
/// <Pinterest account=$entity:garden board="549755885175"
/// 	verbs=["social", "social/publish", "pinterest"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Pinterest>)]
pub struct Pinterest {
	/// The [`PinterestAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The id of the board posts are pinned to, as `pinterest/boards` lists it,
	/// and that of a call naming none.
	#[reflect(default)]
	pub board: Option<SmolStr>,
	/// Say of every pin made here that its picture or video was changed or made
	/// with AI.
	#[reflect(default)]
	pub ai_modified: bool,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
}

impl ProductTag for Pinterest {
	const ID: &'static str = "pinterest";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }

	/// The [scopes](https://developers.pinterest.com/docs/getting-started/set-up-authentication-and-authorization/)
	/// each operation lists.
	fn scopes() -> Vec<ScopeNeed> {
		const BOARDS: &str = "boards:read";
		const PINS: &str = "boards:read pins:read";
		const PIN: &str = "boards:read boards:write pins:read pins:write";
		[
			("social/list", PINS),
			("social/status", PINS),
			("social/publish", PIN),
			("social/remove", PIN),
			("pinterest/boards", BOARDS),
			("pinterest/sections", BOARDS),
			("pinterest/create-board", "boards:read boards:write"),
			("pinterest/create-section", "boards:read boards:write"),
			("pinterest/pins", PINS),
			("pinterest/pin", PINS),
			(
				"pinterest/search",
				"boards:read boards:read_secret pins:read pins:read_secret",
			),
			("pinterest/create-pin", PIN),
			("pinterest/save-pin", PIN),
			("pinterest/analytics", PINS),
		]
		.into_iter()
		.map(|(used_by, scopes)| ScopeNeed {
			used_by,
			any_of: vec![ScopeSet::parse(scopes)],
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		mount.vendor::<PinterestAccount>()?;
		let client = PinterestClient::new(mount, self)?;
		// 1. the posts of the one board
		if let Some(board) = client.board.clone() {
			mount.contract(SocialClient::new(PinterestSocial {
				client: client.clone(),
				board,
			}))?;
		}
		mount.own(client);

		// 2. what the account has
		mount.verb(Verb::read::<PinterestBoards>("pinterest/boards"));
		mount.verb(Verb::read::<PinterestSections>("pinterest/sections"));
		mount.verb(Verb::read::<PinterestPins>("pinterest/pins"));
		mount.verb(Verb::read::<PinterestGetPin>("pinterest/pin"));
		mount.verb(Verb::read::<PinterestSearch>("pinterest/search"));
		mount.verb(Verb::read::<PinterestAnalytics>("pinterest/analytics"));

		// 3. what others see it make
		mount.verb(
			Verb::shared::<PinterestCreateBoard>("pinterest/create-board")
				.shows(PinterestClient::describe_board),
		);
		mount.verb(
			Verb::shared::<PinterestCreateSection>("pinterest/create-section")
				.shows(PinterestClient::describe_section),
		);
		mount.verb(
			Verb::shared::<PinterestCreatePin>("pinterest/create-pin")
				.shows(PinterestClient::describe_pin),
		);
		mount.verb(
			Verb::shared::<PinterestSavePin>("pinterest/save-pin")
				.shows(PinterestClient::describe_save),
		);
		OK
	}
}
