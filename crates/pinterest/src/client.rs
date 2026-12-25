//! [`PinterestClient`], the requests more than one part of the adapter makes.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// One Pinterest account, which the verbs of [`Pinterest`] act as.
#[derive(Clone, Component)]
pub struct PinterestClient {
	pub(crate) reads: ApiClient,
	pub(crate) writes: ApiClient,
	pub(crate) analytics: ApiClient,
	/// Sends a video to where Pinterest says, with no token.
	pub(crate) uploads: ApiClient,
	pub(crate) account: VendorAccount,
	/// The board pins are put on where a call names none.
	pub(crate) board: Option<SmolStr>,
	/// As [`Pinterest::ai_modified`].
	pub(crate) ai_modified: bool,
}

impl ProductProvider for PinterestClient {
	fn id(&self) -> &'static str { Pinterest::ID }
	fn describe(&self) -> String {
		format!("pinterest {}", self.account.name())
	}
}

impl PinterestClient {
	/// What is allowed one user of an app in standard access, trial access
	/// being held to a day's count instead
	/// ([Rate limits](https://developers.pinterest.com/docs/reference/rate-limits/)).
	const READ_PACE: Pace = Pace {
		per_second: 100,
		per_minute: 1_000,
		..Pace::UNLIMITED
	};
	const WRITE_PACE: Pace = Pace {
		per_minute: 100,
		..Pace::UNLIMITED
	};
	const ANALYTICS_PACE: Pace = Pace {
		per_minute: 60,
		..Pace::UNLIMITED
	};
	/// Items on a page, of the 250 allowed.
	const PAGE: &'static str = "100";

	pub(crate) fn new(mount: &ProductMount, tag: &Pinterest) -> Result<Self> {
		let api = |pace| {
			let base = Url::parse(PinterestAccount::BASE)?;
			let api = mount.api(base, Audience::Account, PinterestReader)?;
			mount.paced(api, pace)
		};
		Self {
			reads: api(Self::READ_PACE)?,
			writes: api(Self::WRITE_PACE)?,
			analytics: api(Self::ANALYTICS_PACE)?,
			uploads: mount.signed_api(PinterestReader)?,
			account: mount.account()?.clone(),
			board: match &tag.board {
				Some(board) => Some(Self::id(board)?),
				None => None,
			},
			ai_modified: tag.ai_modified,
		}
		.xok()
	}

	/// `text` as the id of a board, a section or a pin, each being digits.
	pub(crate) fn id(text: &str) -> Result<SmolStr> {
		let text = text.trim();
		match !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
		{
			true => SmolStr::from(text).xok(),
			false => bevybail!("`{text}` is no id of Pinterest's, a number"),
		}
	}

	/// The board a call names, else the tag's.
	pub(crate) fn board_or_own(
		&self,
		board: Option<SmolStr>,
	) -> Result<SmolStr> {
		match board {
			Some(board) => Self::id(&board),
			None => self.board.clone().ok_or_else(|| {
				bevyhow!(
					"name a `board`, by its id in `pinterest/boards`, here or \
					 on the tag"
				)
			}),
		}
	}

	pub(crate) fn receipts(&self, caller: &AsyncEntity) -> CallReceipts {
		CallReceipts::nearest(
			caller.clone(),
			Pinterest::ID,
			self.account.name(),
		)
	}

	pub(crate) async fn read<T: DeserializeOwned>(
		&self,
		action: &'static str,
		path: Url,
	) -> Result<T> {
		self.reads
			.send(action, Request::get(path), Resend::Safe)
			.await?
			.json()
	}

	/// What is at `path`, `None` where nothing is.
	pub(crate) async fn find<T: DeserializeOwned>(
		&self,
		action: &'static str,
		path: Url,
	) -> Result<Option<T>> {
		match self.read::<T>(action, path).await {
			Ok(found) => found.xsome().xok(),
			Err(err)
				if err.downcast_ref::<ApiError>().is_some_and(|err| {
					err.failure.kind == ApiFailureKind::NotFound
				}) =>
			{
				None.xok()
			}
			Err(err) => Err(err),
		}
	}

	/// A page of the listing at `path`.
	pub(crate) async fn page<T: DeserializeOwned>(
		&self,
		action: &'static str,
		path: Url,
		page: Option<PageCursor>,
	) -> Result<Paged<T>> {
		let path = path.with_param("page_size", Self::PAGE);
		self.cursor_page(action, path, page).await
	}

	/// [`page`](Self::page) of a listing that takes no size, ie a search.
	pub(crate) async fn cursor_page<T: DeserializeOwned>(
		&self,
		action: &'static str,
		path: Url,
		page: Option<PageCursor>,
	) -> Result<Paged<T>> {
		let path = match &page {
			Some(page) => path.with_param("bookmark", page.as_str()),
			None => path,
		};
		let WirePage { items, bookmark } = self.read(action, path).await?;
		Paged {
			items,
			next: bookmark
				.filter(|bookmark| !bookmark.is_empty())
				.map(PageCursor::new),
		}
		.xok()
	}

	/// Make something at `path`, Pinterest taking no key a request may be known
	/// by.
	pub(crate) async fn create<T: DeserializeOwned>(
		&self,
		action: &'static str,
		path: Url,
		body: &impl Serialize,
		look: &'static str,
	) -> Result<T> {
		let request = Request::post(path).with_json_body(body)?;
		self.writes
			.send(action, request, Resend::Once { look })
			.await?
			.json()
	}
}
