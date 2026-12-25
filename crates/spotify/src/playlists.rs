//! A user's playlists, and what is put in and taken out of them.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// The playlists the user made or follows.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SpotifyPlaylists(
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let playlists = ProductMount::own_of::<SpotifyClient>(&cx.caller)
		.await?
		.playlists(page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &playlists)
}

/// One playlist, without what is in it, `null` where there is none.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SpotifyGetPlaylist(
	/// Its uri, or the address it is shared by.
	#[param]
	playlist: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let playlist = ProductMount::own_of::<SpotifyClient>(&cx.caller)
		.await?
		.playlist(&SpotifyUri::parse(&playlist)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &playlist)
}

/// Make an empty playlist, which nobody else can open unless it is said to be
/// public.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SpotifyCreatePlaylist(
	/// One the user has already is no reason not to.
	#[param]
	name: String,
	/// What it says beneath its name.
	#[param]
	description: Option<String>,
	/// Let anybody with its address open it, and show it on the user's profile.
	#[param]
	public: bool,
	/// Names this act, so asking again makes one playlist. Minted where left
	/// out.
	#[param]
	token: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let client = ProductMount::own_of::<SpotifyClient>(&cx.caller).await?;
	let playlist = client
		.create_playlist(
			&client.receipts(&cx.caller),
			SpotifyNewPlaylist {
				name,
				description: description.unwrap_or_default(),
				is_public: public,
			},
			token.map_or_else(CallToken::mint, CallToken::new),
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &playlist)
}

/// Change what a playlist of the user's is called or who may open it. What is
/// left out stays as it is.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SpotifyUpdatePlaylist(
	/// Its uri, or the address it is shared by.
	#[param]
	playlist: SmolStr,
	#[param] name: Option<String>,
	#[param] description: Option<String>,
	/// Whether anybody with its address may open it.
	#[param]
	public: Option<bool>,
	/// Whether anybody who may open it may change what is in it, which one that
	/// is public may not have.
	#[param]
	collaborative: Option<bool>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let update = SpotifyPlaylistUpdate {
		name,
		description,
		is_public: public,
		is_collaborative: collaborative,
	};
	ProductMount::own_of::<SpotifyClient>(&cx.caller)
		.await?
		.update_playlist(&SpotifyUri::parse(&playlist)?, update)
		.await?;
	MediaBytes::serialize(MediaType::Json, &())
}

/// Put up to a hundred tracks and episodes in a playlist, each though it is
/// there already.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SpotifyAddToPlaylist(
	/// Its uri, or the address it is shared by.
	#[param]
	playlist: SmolStr,
	/// A uri, or the address a thing is shared by, one for each.
	#[param]
	item: Vec<SmolStr>,
	/// The place of the first, zero being the start, after the last by default.
	#[param]
	index: Option<usize>,
	/// Names this act, so asking again adds them once. Minted where left out.
	#[param]
	token: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let client = ProductMount::own_of::<SpotifyClient>(&cx.caller).await?;
	let snapshot = client
		.add_to_playlist(
			&client.receipts(&cx.caller),
			&SpotifyUri::parse(&playlist)?,
			SpotifyClient::listed(&item)?,
			index,
			token.map_or_else(CallToken::mint, CallToken::new),
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &snapshot)
}

/// Take up to a hundred tracks and episodes out of a playlist, from every place
/// each is in it, as is assumed.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SpotifyRemoveFromPlaylist(
	/// Its uri, or the address it is shared by.
	#[param]
	playlist: SmolStr,
	/// A uri, or the address a thing is shared by, one for each.
	#[param]
	item: Vec<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let snapshot = ProductMount::own_of::<SpotifyClient>(&cx.caller)
		.await?
		.remove_from_playlist(
			&SpotifyUri::parse(&playlist)?,
			SpotifyClient::listed(&item)?,
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &snapshot)
}

/// Move items of a playlist to another place in it.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SpotifyMoveInPlaylist(
	/// Its uri, or the address it is shared by.
	#[param]
	playlist: SmolStr,
	/// The `index` of the first to move, as `spotify/contents` has it.
	#[param]
	index: usize,
	/// How many, one by default.
	#[param]
	count: Option<usize>,
	/// The `index` of the item to put them before, or the count of all there are
	/// for the end.
	#[param]
	before: usize,
	/// The `snapshot` the playlist had as it was read, so that one changed since
	/// is refused rather than the wrong items moved.
	#[param]
	snapshot: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let snapshot = ProductMount::own_of::<SpotifyClient>(&cx.caller)
		.await?
		.move_in_playlist(
			&SpotifyUri::parse(&playlist)?,
			index..index + count.unwrap_or(1),
			before,
			&snapshot,
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &snapshot)
}

/// A playlist, without what is in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpotifyPlaylist {
	pub uri: SpotifyUri,
	pub name: String,
	pub description: Option<String>,
	/// Whose it is, by the name they go by, else their user id.
	pub owner: Option<String>,
	/// Whether anybody with its address may open it, `None` where Spotify does
	/// not say.
	pub is_public: Option<bool>,
	/// Whether anybody who may open it may change what is in it.
	pub is_collaborative: bool,
	/// How many items it has, `None` where Spotify does not tell what is in it.
	pub count: Option<u64>,
	/// Names it as it is now, another taking its place at each change.
	pub snapshot: Option<SmolStr>,
	pub url: Option<Url>,
}

/// What a playlist is after a change to what is in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpotifySnapshot {
	pub playlist: SpotifyUri,
	pub snapshot: SmolStr,
}

/// A playlist to make.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SpotifyNewPlaylist {
	pub name: String,
	/// Empty for none.
	pub description: String,
	pub is_public: bool,
}

/// What to change of a playlist, `None` staying as it is.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct SpotifyPlaylistUpdate {
	pub name: Option<String>,
	pub description: Option<String>,
	pub is_public: Option<bool>,
	pub is_collaborative: Option<bool>,
}

/// The lines shown to whoever is asked to consent.
impl SpotifyClient {
	pub(crate) async fn describe_create(
		cx: ActionContext<Request>,
	) -> Result<String> {
		let name = Verb::argument(&cx.input, "name")?;
		let seen = match Self::opens(&cx.input) {
			true => ", which anybody may open",
			false => "",
		};
		format!("a new playlist called `{name}`{seen}").xok()
	}

	/// Whether a call would have a playlist be public.
	fn opens(call: &Request) -> bool {
		match call.params().last("public") {
			Some(ParamInput::Bare) => true,
			Some(ParamInput::Text(text) | ParamInput::Json(text)) => {
				!["false", "null"].contains(&text.trim())
			}
			Some(ParamInput::Remove) | None => false,
		}
	}

	/// The playlist a call would change.
	pub(crate) async fn describe_change(
		cx: ActionContext<Request>,
	) -> Result<String> {
		let uri = SpotifyUri::parse(&Verb::argument(&cx.input, "playlist")?)?;
		let playlist = ProductMount::own_of::<SpotifyClient>(&cx.caller)
			.await?
			.playlist(&uri)
			.await?
			.ok_or_else(|| bevyhow!("there is no playlist `{uri}`"))?;
		let seen = match (playlist.is_public, Self::opens(&cx.input)) {
			(Some(true), _) => ", which anybody may open",
			(_, true) => ", which anybody may then open",
			_ => "",
		};
		format!("the playlist `{}`{seen}", playlist.name).xok()
	}
}

impl SpotifyClient {
	/// The most items one request about a playlist may name.
	const MOST_LISTED: usize = 100;
	const LOOK: Resend = Resend::Once {
		look: "read the playlist by `spotify/contents`",
	};

	/// What a playlist takes, which is no file of the user's own.
	fn listed(items: &[SmolStr]) -> Result<Vec<SpotifyUri>> {
		Self::uris(items, &Self::PLAYED, Self::MOST_LISTED)
	}

	fn receipts(&self, caller: &AsyncEntity) -> CallReceipts {
		CallReceipts::nearest(caller.clone(), Spotify::ID, self.account.name())
	}

	/// A page of the playlists the user made or follows
	/// ([Get current user's playlists](https://developer.spotify.com/personal/documentation/web-api/reference/get-a-list-of-current-users-playlists)).
	pub async fn playlists(
		&self,
		page: Option<PageCursor>,
	) -> Result<Paged<SpotifyPlaylist>> {
		const ACTION: &str = "list playlists";
		let path = Url::coerce("me/playlists");
		let request = Self::listing(path, &[("limit", "50")], page.as_ref())?;
		let found = self
			.send::<WirePage<WireItem>>(ACTION, request, Resend::Safe)
			.await?;
		self.page(ACTION, found)?
			.map(|(_, playlist)| playlist.into())
			.xok()
	}

	/// ([Get playlist](https://developer.spotify.com/personal/documentation/web-api/reference/get-playlist))
	pub async fn playlist(
		&self,
		uri: &SpotifyUri,
	) -> Result<Option<SpotifyPlaylist>> {
		let request = Request::get(Self::playlist_path(uri)?);
		self.find::<WireItem>("get playlist", request)
			.await?
			.map(SpotifyPlaylist::from)
			.xok()
	}

	/// Make a playlist, once for each `token`
	/// ([Create playlist](https://developer.spotify.com/personal/documentation/web-api/reference/create-playlist)).
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::OutcomeUnknown`] where no reply came:
	/// Spotify takes no key a request may be known by.
	pub fn create_playlist(
		&self,
		receipts: &CallReceipts,
		playlist: SpotifyNewPlaylist,
		token: CallToken,
	) -> Reply<SpotifyPlaylist> {
		let (client, again) = (self.clone(), self.clone());
		let arguments = playlist.clone();
		CallReceipts::once(
			Some(receipts),
			"spotify/create-playlist",
			token,
			arguments,
			move |_| {
				Box::pin(async move {
					// public where it is not said
					let mut body = json!({
						"name": playlist.name,
						"public": playlist.is_public,
						"collaborative": false,
					});
					if !playlist.description.is_empty() {
						body["description"] = playlist.description.into();
					}
					let request =
						Request::post("me/playlists").with_json_body(&body)?;
					client
						.send::<WireItem>(
							"create playlist",
							request,
							Resend::Once {
								look: "look for it in `spotify/playlists`",
							},
						)
						.await
						.map(SpotifyPlaylist::from)
				})
			},
			|made| vec![made.uri.as_str().into()],
			move |made| {
				Box::pin(async move {
					let [uri] = made.as_slice() else {
						bevybail!("its receipt names no playlist");
					};
					again.playlist(&SpotifyUri::parse(uri)?).await?.ok_or_else(
						|| bevyhow!("the playlist made is there no more"),
					)
				})
			},
		)
	}

	/// Change what is said of a playlist
	/// ([Change playlist details](https://developer.spotify.com/personal/documentation/web-api/reference/change-playlist-details)).
	///
	/// # Errors
	/// Errors where nothing is changed, or it would be public and collaborative
	/// at once.
	pub async fn update_playlist(
		&self,
		uri: &SpotifyUri,
		update: SpotifyPlaylistUpdate,
	) -> Result {
		if update == default() {
			bevybail!("say what to change of the playlist");
		}
		if update.is_public == Some(true)
			&& update.is_collaborative == Some(true)
		{
			bevybail!("a playlist is not both public and collaborative");
		}
		let mut body = serde_json::Map::new();
		for (field, value) in [
			("name", update.name.map(serde_json::Value::from)),
			("description", update.description.map(Into::into)),
			("public", update.is_public.map(Into::into)),
			("collaborative", update.is_collaborative.map(Into::into)),
		] {
			if let Some(value) = value {
				body.insert(field.into(), value);
			}
		}
		let request =
			Request::put(Self::playlist_path(uri)?).with_json_body(&body)?;
		self.api
			.send("update playlist", request, Self::repeatable())
			.await?;
		OK
	}

	/// Put `items` in a playlist from `index` on, after its last for `None`,
	/// once for each `token`
	/// ([Add items to playlist](https://developer.spotify.com/personal/documentation/web-api/reference/add-items-to-playlist)).
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::OutcomeUnknown`] where no reply came:
	/// Spotify takes no key a request may be known by.
	pub fn add_to_playlist(
		&self,
		receipts: &CallReceipts,
		uri: &SpotifyUri,
		items: Vec<SpotifyUri>,
		index: Option<usize>,
		token: CallToken,
	) -> Reply<SpotifySnapshot> {
		let client = self.clone();
		let (uri, again) = (uri.clone(), uri.clone());
		let arguments = (uri.clone(), items.clone(), index);
		CallReceipts::once(
			Some(receipts),
			"spotify/add-to-playlist",
			token,
			arguments,
			move |_| {
				Box::pin(async move {
					let mut body = json!({ "uris": items });
					if let Some(index) = index {
						body["position"] = index.into();
					}
					let request = Request::post(Self::items_path(&uri)?)
						.with_json_body(&body)?;
					client.edit("add to playlist", request, &uri).await
				})
			},
			|made| vec![made.snapshot.clone()],
			move |made| {
				Box::pin(async move {
					let [snapshot] = made.as_slice() else {
						bevybail!("its receipt names no snapshot");
					};
					SpotifySnapshot {
						playlist: again,
						snapshot: snapshot.clone(),
					}
					.xok()
				})
			},
		)
	}

	/// Take `items` out of a playlist, wherever in it each is, as is assumed
	/// ([Remove playlist items](https://developer.spotify.com/personal/documentation/web-api/reference/remove-items-playlist)).
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::OutcomeUnknown`] where no reply came, since
	/// no page says what one that is gone already is answered.
	pub async fn remove_from_playlist(
		&self,
		uri: &SpotifyUri,
		items: Vec<SpotifyUri>,
	) -> Result<SpotifySnapshot> {
		let items = items
			.iter()
			.map(|item| json!({ "uri": item }))
			.collect::<Vec<_>>();
		let request = Request::delete(Self::items_path(uri)?)
			.with_json_body(&json!({ "items": items }))?;
		self.edit("remove from playlist", request, uri).await
	}

	/// Move the items at `range` before the one at `before`
	/// ([Update playlist items](https://developer.spotify.com/personal/documentation/web-api/reference/reorder-or-replace-playlists-items)).
	///
	/// Spotify reads places
	/// "[from the latest version, even when you send a `snapshot_id`](https://developer.spotify.com/personal/documentation/web-api/concepts/playlists)",
	/// so whether the playlist is still as it was at `snapshot` is asked first.
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::Conflict`] where it is not.
	pub async fn move_in_playlist(
		&self,
		uri: &SpotifyUri,
		range: core::ops::Range<usize>,
		before: usize,
		snapshot: &str,
	) -> Result<SpotifySnapshot> {
		const ACTION: &str = "move in playlist";
		// 1. somewhere else
		if range.is_empty() || (range.start..=range.end).contains(&before) {
			bevybail!("that moves nothing");
		}
		// 2. the playlist it was
		let found = self.playlist(uri).await?.ok_or_else(|| {
			self.error(
				ACTION,
				ApiFailureKind::NotFound,
				format!("there is no playlist `{uri}`"),
			)
		})?;
		if found.snapshot.as_deref() != Some(snapshot) {
			return Err(self.error(
				ACTION,
				ApiFailureKind::Conflict,
				"it has changed since that snapshot, so read it again",
			));
		}
		// 3. then
		let request =
			Request::put(Self::items_path(uri)?).with_json_body(&json!({
				"range_start": range.start,
				"range_length": range.len(),
				"insert_before": before,
				"snapshot_id": snapshot,
			}))?;
		self.edit(ACTION, request, uri).await
	}

	/// Send a change to what is in the playlist `uri`.
	async fn edit(
		&self,
		action: &'static str,
		request: Request,
		uri: &SpotifyUri,
	) -> Result<SpotifySnapshot> {
		let changed = self
			.send::<WireSnapshot>(action, request, Self::LOOK)
			.await?;
		SpotifySnapshot {
			playlist: uri.clone(),
			snapshot: changed.snapshot_id,
		}
		.xok()
	}

	fn playlist_path(uri: &SpotifyUri) -> Result<Url> {
		let (kind, id) = uri.among(&[SpotifyKind::Playlist])?;
		Self::path(kind, id).xok()
	}

	fn items_path(uri: &SpotifyUri) -> Result<Url> {
		Self::playlist_path(uri)?.push("items").xok()
	}
}

impl From<WireItem> for SpotifyPlaylist {
	fn from(playlist: WireItem) -> Self {
		Self {
			uri: playlist.uri,
			name: playlist.name.unwrap_or_default(),
			description: playlist.description.filter(|text| !text.is_empty()),
			owner: playlist.owner.and_then(|owner| {
				owner.display_name.or(owner.id.map(|id| id.to_string()))
			}),
			is_public: playlist.public,
			is_collaborative: playlist.collaborative,
			count: playlist.items.and_then(|items| items.total),
			snapshot: playlist.snapshot_id,
			url: playlist
				.external_urls
				.spotify
				.and_then(|url| Url::parse(url.as_str()).ok()),
		}
	}
}
