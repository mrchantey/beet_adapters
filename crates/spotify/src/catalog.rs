//! What there is in Spotify: a search, one thing, and what is in it.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Search everything Spotify has, one kind of thing at a time.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SpotifySearch(
	/// The words, which may hold filters, ie `artist:beethoven year:1990-2000`.
	#[param]
	query: String,
	/// `track`, `album`, `artist`, `playlist`, `show`, `episode` or
	/// `audiobook`, a track by default.
	#[param]
	kind: Option<SmolStr>,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let kind = kind.map_or(Ok(SpotifyKind::Track), |kind| {
		SpotifyKind::one_of(&kind, &SpotifyClient::SEARCHED)
	})?;
	let found = ProductMount::own_of::<SpotifyClient>(&cx.caller)
		.await?
		.search(&query, kind, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &found)
}

/// One thing, `null` where there is none.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SpotifyGetItem(
	/// Its uri, or the address it is shared by.
	#[param]
	item: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let found = ProductMount::own_of::<SpotifyClient>(&cx.caller)
		.await?
		.item(&SpotifyUri::parse(&item)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &found)
}

/// What is in a thing: the tracks of an album, the items of a playlist, the
/// episodes of a show, the chapters of an audiobook, or the albums of an artist.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SpotifyContents(
	/// Its uri, or the address it is shared by.
	#[param]
	item: SmolStr,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let found = ProductMount::own_of::<SpotifyClient>(&cx.caller)
		.await?
		.contents(&SpotifyUri::parse(&item)?, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &found)
}

/// One of what is in a thing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpotifyEntry {
	/// Its place from the start, zero the first, which counts what is no longer
	/// to be had and so is not listed.
	pub index: usize,
	/// When it was put in a playlist, where that is known.
	pub added: Option<Timestamp>,
	pub item: SpotifyItem,
}

impl SpotifyClient {
	const SEARCHED: [SpotifyKind; 7] = [
		SpotifyKind::Track,
		SpotifyKind::Album,
		SpotifyKind::Artist,
		SpotifyKind::Playlist,
		SpotifyKind::Show,
		SpotifyKind::Episode,
		SpotifyKind::Audiobook,
	];
	const LONGEST_QUERY: usize = 250;
	const SEARCH_REACH: usize = 1000;
	const HOLDING: [SpotifyKind; 5] = [
		SpotifyKind::Album,
		SpotifyKind::Playlist,
		SpotifyKind::Show,
		SpotifyKind::Audiobook,
		SpotifyKind::Artist,
	];
	/// Without these an episode is told of as a track
	/// ([Get playback state](https://developer.spotify.com/personal/documentation/web-api/reference/get-information-about-the-users-current-playback)).
	pub(crate) const TYPES: (&'static str, &'static str) =
		("additional_types", "track,episode");

	/// A page of what a search finds
	/// ([Search for item](https://developer.spotify.com/personal/documentation/web-api/reference/search)),
	/// ten at the most and none past the thousandth.
	///
	/// # Errors
	/// Errors where `query` is longer than 250 characters.
	pub async fn search(
		&self,
		query: &str,
		kind: SpotifyKind,
		page: Option<PageCursor>,
	) -> Result<Paged<SpotifyItem>> {
		const ACTION: &str = "search";
		if query.chars().count() > Self::LONGEST_QUERY {
			bevybail!(
				"Spotify searches for {} characters at most",
				Self::LONGEST_QUERY
			);
		}
		let params = [("q", query), ("type", kind.as_str()), ("limit", "10")];
		let request =
			Self::listing(Url::coerce("search"), &params, page.as_ref())?;
		let kinds = self
			.send::<WireKinds>(ACTION, request, Resend::Safe)
			.await?;
		let mut found = self.page(ACTION, kinds.found)?;
		// "the sum of offset and limit cannot exceed 1000", so a page past it
		// is not asked for
		found.next = found.next.filter(Self::within_search);
		found.map(|(_, item)| item.into()).xok()
	}

	/// Whether a search may still be asked for the page at `next`.
	fn within_search(next: &PageCursor) -> bool {
		let request = Request::get(format!("search?{}", next.as_str()));
		["offset", "limit"]
			.iter()
			.filter_map(|name| request.get_param(name)?.parse::<usize>().ok())
			.sum::<usize>()
			<= Self::SEARCH_REACH
	}

	/// One thing, `None` where there is none.
	///
	/// The reference names a
	/// [chapter](https://developer.spotify.com/personal/documentation/web-api/reference/get-a-chapter)
	/// by an episode's uri, so one that is no episode is asked for as a
	/// chapter.
	///
	/// # Errors
	/// Errors where `uri` is a file of the user's own.
	pub async fn item(&self, uri: &SpotifyUri) -> Result<Option<SpotifyItem>> {
		let (kind, id) = uri.among(&SpotifyKind::ALL)?;
		let find = |kind| {
			self.find::<WireItem>(
				"get item",
				Request::get(Self::path(kind, id)),
			)
		};
		let mut found = find(kind).await?;
		if found.is_none() && kind == SpotifyKind::Episode {
			found = find(SpotifyKind::Chapter).await?;
		}
		found.map(SpotifyItem::from).xok()
	}

	/// A page of what is in a thing.
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::NotFound`] where there is no such thing,
	/// or it is a playlist of Spotify's own, whose items it
	/// [does not tell](https://developer.spotify.com/personal/documentation/web-api/concepts/playlists).
	pub async fn contents(
		&self,
		uri: &SpotifyUri,
		page: Option<PageCursor>,
	) -> Result<Paged<SpotifyEntry>> {
		const ACTION: &str = "list contents";
		let (kind, id) = uri.among(&Self::HOLDING)?;
		let path = Self::path(kind, id);
		// 1. a playlist's, each with when it was put there
		if kind == SpotifyKind::Playlist {
			let mut request = Self::listing(
				path.push("items"),
				&[("limit", "100"), Self::TYPES],
				page.as_ref(),
			)?;
			// no page says the link of the next one holds it
			let (name, types) = Self::TYPES;
			if request.get_param(name).is_none() {
				request = request.with_param(name, types);
			}
			let found = self
				.send::<WirePage<WirePlaylistItem>>(
					ACTION,
					request,
					Resend::Safe,
				)
				.await?;
			let Paged { items, next } = self.page(ACTION, found)?;
			let items = items
				.into_iter()
				.filter_map(|(index, entry)| {
					let item = entry.item?.into();
					let added = entry
						.added_at
						.map(|added| SpotifyItem::time(&added))
						.transpose();
					added
						.map(|added| SpotifyEntry { index, added, item })
						.xsome()
				})
				.collect::<Result<_>>()?;
			return Paged { items, next }.xok();
		}
		// 2. any other's
		let (part, params): (_, &[_]) = match kind {
			SpotifyKind::Show => ("episodes", &[("limit", "50")]),
			SpotifyKind::Audiobook => ("chapters", &[("limit", "50")]),
			// those of others that the artist is on are left out
			SpotifyKind::Artist => ("albums", &[
				("limit", "10"),
				("include_groups", "album,single,compilation"),
			]),
			_ => ("tracks", &[("limit", "50")]),
		};
		let request = Self::listing(path.push(part), params, page.as_ref())?;
		let found = self
			.send::<WirePage<WireItem>>(ACTION, request, Resend::Safe)
			.await?;
		self.page(ACTION, found)?
			.map(|(index, item)| SpotifyEntry {
				index,
				added: None,
				item: item.into(),
			})
			.xok()
	}

	/// The address of one thing.
	pub(crate) fn path(kind: SpotifyKind, id: &str) -> Url {
		Url::coerce(kind.plural()).push(id)
	}
}
