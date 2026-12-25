//! An account's boards and their sections, listed and made.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// The public boards of the account, and those of others it pins to.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn PinterestBoards(
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let boards = ProductMount::own_of::<PinterestClient>(&cx.caller)
		.await?
		.boards(page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &boards)
}

/// The sections of a board.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn PinterestSections(
	/// The board's id, the tag's own by default.
	#[param]
	board: Option<SmolStr>,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let client = ProductMount::own_of::<PinterestClient>(&cx.caller).await?;
	let board = client.board_or_own(board)?;
	let sections = client.sections(&board, page.map(PageCursor::new)).await?;
	MediaBytes::serialize(MediaType::Json, &sections)
}

/// Make a board anybody may see.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn PinterestCreateBoard(
	#[param] name: String,
	#[param] description: Option<String>,
	/// Names this act, so asking again makes one board. Minted where left out.
	#[param]
	token: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let client = ProductMount::own_of::<PinterestClient>(&cx.caller).await?;
	let board = client
		.create_board(
			&client.receipts(&cx.caller),
			name,
			description.unwrap_or_default(),
			token.map_or_else(CallToken::mint, CallToken::new),
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &board)
}

/// Make a section of a board.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn PinterestCreateSection(
	/// Up to 180 characters.
	#[param]
	name: String,
	/// The board's id, the tag's own by default.
	#[param]
	board: Option<SmolStr>,
	/// Names this act, so asking again makes one section. Minted where left
	/// out.
	#[param]
	token: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let client = ProductMount::own_of::<PinterestClient>(&cx.caller).await?;
	let section = client
		.create_section(
			&client.receipts(&cx.caller),
			client.board_or_own(board)?,
			name,
			token.map_or_else(CallToken::mint, CallToken::new),
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &section)
}

/// A board, without the pins on it.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct PinterestBoard {
	pub id: SmolStr,
	pub name: String,
	pub description: String,
	/// Who sees it: `PUBLIC`, `SECRET`, or `PROTECTED` for one of
	/// advertisements.
	pub privacy: SmolStr,
	/// The user name of whose it is, another's where it is a group's.
	pub owner: Option<SmolStr>,
	pub pins: u64,
	pub followers: u64,
}

impl From<WireBoard> for PinterestBoard {
	fn from(board: WireBoard) -> Self {
		Self {
			id: board.id,
			name: board.name,
			description: board.description.unwrap_or_default(),
			// what it is where it is not said
			privacy: board.privacy.unwrap_or(Self::PUBLIC.into()),
			owner: board.owner.and_then(|owner| owner.username),
			pins: board.pin_count.unwrap_or_default(),
			followers: board.follower_count.unwrap_or_default(),
		}
	}
}

impl PinterestBoard {
	const PUBLIC: &'static str = "PUBLIC";
	/// Whether anybody may see it.
	pub fn is_public(&self) -> bool { self.privacy == Self::PUBLIC }
}

/// A part of a board.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct PinterestSection {
	pub id: SmolStr,
	pub name: String,
}

impl From<WireSection> for PinterestSection {
	fn from(section: WireSection) -> Self {
		Self {
			id: section.id,
			name: section.name,
		}
	}
}

impl PinterestClient {
	/// The most characters of a section's name
	/// ([Create board section](https://developers.pinterest.com/docs/api/v5/board_sections-create/)).
	const LONGEST_SECTION: usize = 180;

	pub(crate) fn board_path(board: &str) -> Url {
		Url::coerce("boards").push(board)
	}

	/// A page of the public boards the account may pin to
	/// ([List boards](https://developers.pinterest.com/docs/api/v5/boards-list/)).
	/// The privacy is always named, the default taking in every board the
	/// session's scopes reach, secret ones too.
	pub async fn boards(
		&self,
		page: Option<PageCursor>,
	) -> Result<Paged<PinterestBoard>> {
		let path =
			Url::coerce("boards").with_param("privacy", PinterestBoard::PUBLIC);
		self.page::<WireBoard>("list boards", path, page)
			.await?
			.map(PinterestBoard::from)
			.xok()
	}

	/// One board, `None` where there is none of this id
	/// ([Get board](https://developers.pinterest.com/docs/api/v5/boards-get/)).
	pub async fn board(&self, board: &str) -> Result<Option<PinterestBoard>> {
		self.find::<WireBoard>("get board", Self::board_path(board))
			.await?
			.map(PinterestBoard::from)
			.xok()
	}

	/// A page of a board's sections
	/// ([List board sections](https://developers.pinterest.com/docs/api/v5/board_sections-list/)).
	pub async fn sections(
		&self,
		board: &str,
		page: Option<PageCursor>,
	) -> Result<Paged<PinterestSection>> {
		let path = Self::board_path(board).push("sections");
		self.page::<WireSection>("list sections", path, page)
			.await?
			.map(PinterestSection::from)
			.xok()
	}

	/// Make a public board, once for each `token`
	/// ([Create board](https://developers.pinterest.com/docs/api/v5/boards-create/)).
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::OutcomeUnknown`] where no reply came.
	pub fn create_board(
		&self,
		receipts: &CallReceipts,
		name: String,
		description: String,
		token: CallToken,
	) -> Reply<PinterestBoard> {
		let (client, again) = (self.clone(), self.clone());
		let arguments = (name.clone(), description.clone());
		CallReceipts::once(
			Some(receipts),
			"pinterest/create-board",
			token,
			arguments,
			move |_| {
				Box::pin(async move {
					let mut body = json!({
						"name": name,
						"privacy": PinterestBoard::PUBLIC,
					});
					if !description.is_empty() {
						body["description"] = description.into();
					}
					client
						.create::<WireBoard>(
							"create board",
							Url::coerce("boards"),
							&body,
							"look for it in `pinterest/boards`",
						)
						.await
						.map(PinterestBoard::from)
				})
			},
			|made| vec![made.id.clone()],
			move |made| {
				Box::pin(async move {
					let [id] = made.as_slice() else {
						bevybail!("its receipt names no board");
					};
					again.board(id).await?.ok_or_else(|| {
						bevyhow!("the board made is there no more")
					})
				})
			},
		)
	}

	/// Make a section of `board`, once for each `token`
	/// ([Create board section](https://developers.pinterest.com/docs/api/v5/board_sections-create/)).
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::OutcomeUnknown`] where no reply came.
	pub async fn create_section(
		&self,
		receipts: &CallReceipts,
		board: SmolStr,
		name: String,
		token: CallToken,
	) -> Result<PinterestSection> {
		Self::check_length("name", &name, Self::LONGEST_SECTION)?;
		let client = self.clone();
		let arguments = (board.clone(), name.clone());
		let kept = name.clone();
		CallReceipts::once(
			Some(receipts),
			"pinterest/create-section",
			token,
			arguments,
			move |_| {
				Box::pin(async move {
					client
						.create::<WireSection>(
							"create section",
							Self::board_path(&board).push("sections"),
							&json!({ "name": name }),
							"look for it in `pinterest/sections`",
						)
						.await
						.map(PinterestSection::from)
				})
			},
			|made| vec![made.id.clone()],
			// no call reads one section, and the arguments are the same
			move |made| {
				Box::pin(async move {
					match made.as_slice() {
						[id] => PinterestSection {
							id: id.clone(),
							name: kept,
						}
						.xok(),
						_ => bevybail!("its receipt names no section"),
					}
				})
			},
		)
		.await
	}

	/// Refuse what is over the `most` characters its field takes.
	pub(crate) fn check_length(field: &str, text: &str, most: usize) -> Result {
		match text.chars().count() {
			found if found > most => {
				bevybail!(
					"the {field} is {found} characters and at most {most}"
				)
			}
			_ => OK,
		}
	}

	/// The board a call would make, for whoever is asked to consent to it.
	pub(crate) async fn describe_board(
		cx: ActionContext<Request>,
	) -> Result<String> {
		let name = Verb::argument(&cx.input, "name")?;
		format!("a new board called `{name}`, which anybody may see").xok()
	}

	/// The section a call would make.
	pub(crate) async fn describe_section(
		cx: ActionContext<Request>,
	) -> Result<String> {
		let name = Verb::argument(&cx.input, "name")?;
		let board = Self::described_board(&cx).await?;
		format!("a new section called `{name}` of {board}").xok()
	}

	/// The board a call names, or the tag's, by its name.
	pub(crate) async fn described_board(
		cx: &ActionContext<Request>,
	) -> Result<String> {
		let client = ProductMount::own_of::<Self>(&cx.caller).await?;
		let id =
			client.board_or_own(Verb::find_argument(&cx.input, "board")?)?;
		match client.board(&id).await? {
			Some(board) => format!("the board `{}`", board.name).xok(),
			None => bevybail!("there is no board `{id}`"),
		}
	}
}
