//! What a user keeps and has heard: their library, their history and what they
//! play most.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// What the user has saved.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SpotifyLibrary(
	/// `track`, `album`, `episode`, `show`, `audiobook`, or `artist` for those
	/// followed, a track by default.
	#[param]
	kind: Option<SmolStr>,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let kind = kind.map_or(Ok(SpotifyKind::Track), |kind| {
		SpotifyKind::one_of(&kind, &SpotifyClient::LISTED)
	})?;
	let saved = ProductMount::own_of::<SpotifyClient>(&cx.caller)
		.await?
		.library(kind, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &saved)
}

/// Which of up to forty things are in the user's library, an artist or a
/// playlist being in it where it is followed.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SpotifyIsSaved(
	/// A uri, or the address a thing is shared by, one for each.
	#[param]
	item: Vec<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let uris = SpotifyClient::kept(&item)?;
	let saved = ProductMount::own_of::<SpotifyClient>(&cx.caller)
		.await?
		.is_saved(uris)
		.await?;
	MediaBytes::serialize(MediaType::Json, &saved)
}

/// Put up to forty things in the user's library, following an artist or a
/// playlist. One there already is assumed to be a success.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SpotifySave(
	/// A uri, or the address a thing is shared by, one for each.
	#[param]
	item: Vec<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let uris = SpotifyClient::kept(&item)?;
	ProductMount::own_of::<SpotifyClient>(&cx.caller)
		.await?
		.save(uris, true)
		.await?;
	MediaBytes::serialize(MediaType::Json, &())
}

/// Take up to forty things out of the user's library, which for a playlist of
/// their own is all that deleting it does. One not there is assumed to be a
/// success.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SpotifyUnsave(
	/// A uri, or the address a thing is shared by, one for each.
	#[param]
	item: Vec<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let uris = SpotifyClient::kept(&item)?;
	ProductMount::own_of::<SpotifyClient>(&cx.caller)
		.await?
		.save(uris, false)
		.await?;
	MediaBytes::serialize(MediaType::Json, &())
}

/// The tracks the user has heard. Episodes are not among them.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SpotifyHistory(
	/// Heard after this, ie `2026-12-24` or `2026-12-24T09:00:00+11:00`, the
	/// last ones there are by default.
	#[param]
	since: Option<PrecisionDate>,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let since = since.map(|since| since.timestamp()).transpose()?;
	let heard = ProductMount::own_of::<SpotifyClient>(&cx.caller)
		.await?
		.history(since, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &heard)
}

/// The user's top tracks or artists, by what Spotify calls their affinity, in
/// the order it gives them.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SpotifyTop(
	/// `track` or `artist`, a track by default.
	#[param]
	kind: Option<SmolStr>,
	/// Over about the last `month`, `half-year` or `year`, the second by
	/// default.
	#[param]
	during: Option<SmolStr>,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let kind = kind.map_or(Ok(SpotifyKind::Track), |kind| {
		SpotifyKind::one_of(&kind, &[SpotifyKind::Track, SpotifyKind::Artist])
	})?;
	let during = during
		.map(|during| SpotifySpan::parse(&during))
		.transpose()?
		.unwrap_or_default();
	let top = ProductMount::own_of::<SpotifyClient>(&cx.caller)
		.await?
		.top(kind, during, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &top)
}

/// One thing in a user's library.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpotifySaved {
	/// `None` where Spotify does not say, as of any artist or audiobook.
	pub saved: Option<Timestamp>,
	pub item: SpotifyItem,
}

/// Whether one thing is in a user's library.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpotifySavedState {
	pub uri: SpotifyUri,
	pub is_saved: bool,
}

/// One time a user heard a track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpotifyHeard {
	pub heard: Timestamp,
	pub item: SpotifyItem,
	/// The uri of what it was played from, ie a playlist's.
	pub context: Option<SmolStr>,
}

/// How far back a user's top items are reckoned from.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum SpotifySpan {
	/// About four weeks.
	Month,
	/// About six months.
	#[default]
	HalfYear,
	/// About a year.
	Year,
}

impl SpotifySpan {
	/// # Errors
	/// Errors where `span` is none of the three.
	pub fn parse(span: &str) -> Result<Self> {
		match span {
			"month" => Self::Month,
			"half-year" => Self::HalfYear,
			"year" => Self::Year,
			_ => bevybail!("`{span}` is none of `month`, `half-year`, `year`"),
		}
		.xok()
	}

	fn as_str(&self) -> &'static str {
		match self {
			Self::Month => "short_term",
			Self::HalfYear => "medium_term",
			Self::Year => "long_term",
		}
	}
}

impl SpotifyClient {
	/// What a library is listed by, a playlist being
	/// [`playlists`](Self::playlists)' to list.
	const LISTED: [SpotifyKind; 6] = [
		SpotifyKind::Track,
		SpotifyKind::Album,
		SpotifyKind::Episode,
		SpotifyKind::Show,
		SpotifyKind::Audiobook,
		SpotifyKind::Artist,
	];
	/// The most one request about a library may name.
	const MOST_KEPT: usize = 40;

	/// What a request to [`save`](Self::save) may name
	/// ([Save items to library](https://developer.spotify.com/personal/documentation/web-api/reference/save-library-items)).
	fn kept(items: &[SmolStr]) -> Result<Vec<SpotifyUri>> {
		let kinds = [Self::LISTED.as_slice(), &[SpotifyKind::Playlist]];
		Self::uris(items, &kinds.concat(), Self::MOST_KEPT)
	}

	/// A page of what the user has saved, or of the artists they follow
	/// ([Get followed artists](https://developer.spotify.com/personal/documentation/web-api/reference/get-followed)).
	pub async fn library(
		&self,
		kind: SpotifyKind,
		page: Option<PageCursor>,
	) -> Result<Paged<SpotifySaved>> {
		const ACTION: &str = "list library";
		let unsaid = |(_, item): (usize, WireItem)| SpotifySaved {
			saved: None,
			item: item.into(),
		};
		let me = Url::coerce("me");
		let most = ("limit", "50");
		match kind {
			SpotifyKind::Artist => {
				let request = Self::listing(
					me.push("following"),
					&[("type", "artist"), most],
					page.as_ref(),
				)?;
				let kinds = self
					.send::<WireKinds>(ACTION, request, Resend::Safe)
					.await?;
				self.page(ACTION, kinds.found)?.map(unsaid).xok()
			}
			SpotifyKind::Audiobook => {
				let request = Self::listing(
					me.push(kind.plural()),
					&[most],
					page.as_ref(),
				)?;
				let found = self
					.send::<WirePage<WireItem>>(ACTION, request, Resend::Safe)
					.await?;
				self.page(ACTION, found)?.map(unsaid).xok()
			}
			_ => {
				let request = Self::listing(
					me.push(kind.plural()),
					&[most],
					page.as_ref(),
				)?;
				let found = self
					.send::<WirePage<WireSaved>>(ACTION, request, Resend::Safe)
					.await?;
				self.page(ACTION, found)?.try_map(|(_, saved)| {
					SpotifySaved {
						saved: saved
							.added_at
							.map(|added| SpotifyItem::time(&added))
							.transpose()?,
						item: saved.saved.into(),
					}
					.xok()
				})
			}
		}
	}

	/// Whether each of `uris` is saved or followed
	/// ([Check user's saved items](https://developer.spotify.com/personal/documentation/web-api/reference/check-library-contains)).
	pub async fn is_saved(
		&self,
		uris: Vec<SpotifyUri>,
	) -> Result<Vec<SpotifySavedState>> {
		const ACTION: &str = "check library";
		let request = Request::get("me/library/contains")
			.with_param("uris", &Self::joined(&uris));
		let saved = self
			.send::<Vec<bool>>(ACTION, request, Resend::Safe)
			.await?;
		if saved.len() != uris.len() {
			return Err(self.error(
				ACTION,
				ApiFailureKind::Invalid,
				"it answers of another number of items than it was asked",
			));
		}
		uris.into_iter()
			.zip(saved)
			.map(|(uri, is_saved)| SpotifySavedState { uri, is_saved })
			.collect::<Vec<_>>()
			.xok()
	}

	/// Save or follow `uris`, or have none of them so.
	pub async fn save(&self, uris: Vec<SpotifyUri>, is_saved: bool) -> Result {
		let (action, method) = match is_saved {
			true => ("save", HttpMethod::Put),
			false => ("unsave", HttpMethod::Delete),
		};
		let request = Request::new(method, "me/library")
			.with_param("uris", &Self::joined(&uris));
		self.api.send(action, request, Self::repeatable()).await?;
		OK
	}

	/// A page of the tracks the user has heard after `since`, the last there
	/// are for `None`
	/// ([Get recently played tracks](https://developer.spotify.com/personal/documentation/web-api/reference/get-recently-played)).
	///
	/// No page says whether the ones linked from the first keep to its `after`,
	/// so what is older is left out here and ends the listing.
	pub async fn history(
		&self,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Result<Paged<SpotifyHeard>> {
		const ACTION: &str = "list history";
		let after = since.map(|since| since.millis().max(0).to_string());
		let params = [
			Some(("limit", "50")),
			after.as_deref().map(|after| ("after", after)),
		]
		.into_iter()
		.flatten()
		.collect::<Vec<_>>();
		let path = Url::coerce("me/player/recently-played");
		let request = Self::listing(path, &params, page.as_ref())?;
		let found = self
			.send::<WirePage<WirePlay>>(ACTION, request, Resend::Safe)
			.await?;
		let mut heard = self.page(ACTION, found)?.try_map(|(_, play)| {
			SpotifyHeard {
				heard: SpotifyItem::time(&play.played_at)?,
				item: play.track.into(),
				context: play.context.map(|context| context.uri),
			}
			.xok()
		})?;
		if let Some(since) = since {
			let count = heard.items.len();
			heard.items.retain(|one| one.heard > since);
			if heard.items.len() < count {
				heard.next = None;
			}
		}
		heard.xok()
	}

	/// A page of the user's top tracks or artists
	/// ([Get user's top items](https://developer.spotify.com/personal/documentation/web-api/reference/get-users-top-artists-and-tracks)).
	pub async fn top(
		&self,
		kind: SpotifyKind,
		during: SpotifySpan,
		page: Option<PageCursor>,
	) -> Result<Paged<SpotifyItem>> {
		const ACTION: &str = "list top items";
		let request = Self::listing(
			Url::coerce("me/top").push(kind.plural()),
			&[("time_range", during.as_str()), ("limit", "50")],
			page.as_ref(),
		)?;
		let found = self
			.send::<WirePage<WireItem>>(ACTION, request, Resend::Safe)
			.await?;
		self.page(ACTION, found)?.map(|(_, item)| item.into()).xok()
	}

	fn joined(uris: &[SpotifyUri]) -> String {
		uris.iter()
			.map(SpotifyUri::as_str)
			.collect::<Vec<_>>()
			.join(",")
	}
}
