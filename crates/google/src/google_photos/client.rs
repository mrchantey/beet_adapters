//! [`GooglePhotosClient`], what is asked of Google.
use super::types::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// The Google Photos of one account, which the verbs of
/// [`GooglePhotos`](super::GooglePhotos) act as.
#[derive(Clone, Component)]
pub struct GooglePhotosClient {
	/// Where its owner picks.
	pub(super) picker: ApiClient,
	/// What is made here.
	pub(super) library: ApiClient,
	/// The same, one at a time.
	pub(super) writes: ApiClient,
	/// The bytes of either.
	pub(super) files: ApiClient,
	pub(super) account: VendorAccount,
}

/// A picture or a video on its way to Google Photos.
#[derive(Debug, Clone)]
pub(super) struct PhotosUpload {
	name: SmolStr,
	bytes: MediaBytes,
	description: Option<String>,
}

impl PhotosUpload {
	/// By [Upload media](https://developers.google.com/photos/library/guides/upload-media).
	const MOST_PHOTO_BYTES: usize = 200 * 1000 * 1000;
	/// By [batchCreate](https://developers.google.com/photos/library/reference/rest/v1/mediaItems/batchCreate).
	const MOST_NAME: usize = 255;
	/// "Must be shorter than 1000 characters", by the same page.
	const MOST_DESCRIPTION: usize = 999;

	/// # Errors
	/// Errors where Google would not take it, before Google is asked.
	pub fn new(
		name: Option<SmolStr>,
		bytes: MediaBytes,
		description: Option<String>,
	) -> Result<Self> {
		let Some(name) = name else {
			bevybail!("say what the picture is called, its ending with it");
		};
		let kind = bytes.media_type();
		let is_photo =
			kind.as_str().starts_with("image/") && *kind != MediaType::Svg;
		if !is_photo && !kind.as_str().starts_with("video/") {
			bevybail!(
				"Google Photos takes pictures and videos, and `{name}` is \
				 `{kind}`: where it is one, say so by its `media_type`"
			);
		}
		let size = bytes.bytes().len();
		if size == 0 {
			bevybail!("`{name}` is empty");
		}
		if is_photo && size > Self::MOST_PHOTO_BYTES {
			bevybail!(
				"Google Photos takes a picture of 200 MB at most, and \
				 `{name}` is {} MB",
				size.div_ceil(1_000_000)
			);
		}
		if name.chars().count() > Self::MOST_NAME {
			bevybail!("a name is of {} characters at most", Self::MOST_NAME);
		}
		let description = description.filter(|text| !text.trim().is_empty());
		if let Some(text) = &description
			&& text.chars().count() > Self::MOST_DESCRIPTION
		{
			bevybail!(
				"a description is of {} characters at most",
				Self::MOST_DESCRIPTION
			);
		}
		Self {
			name,
			bytes,
			description,
		}
		.xok()
	}

	/// What it is, in one line.
	pub fn describe(&self) -> String {
		let size = self.bytes.bytes().len().div_ceil(1000);
		format!("`{}`, {size} KB", self.name)
	}
}

impl GooglePhotosClient {
	/// By the [reference](https://developers.google.com/photos/picker/reference/rest).
	pub(super) const PICKER: &'static str =
		"https://photospicker.googleapis.com/v1/";
	/// By the [reference](https://developers.google.com/photos/library/reference/rest).
	pub(super) const LIBRARY: &'static str =
		"https://photoslibrary.googleapis.com/v1/";
	/// Where the bytes are in every example of
	/// [Base URLs](https://developers.google.com/photos/picker/guides/media-items#base-urls),
	/// the credential being sent nowhere else.
	pub(super) const FILES: &'static str = "https://lh3.googleusercontent.com/";
	/// What a refusal of [`pick`](Self::pick) names.
	pub(super) const PICK: &'static str = "create session";
	/// What a refusal of [`picked`](Self::picked) names.
	pub(super) const LIST_PICKED: &'static str = "list picked photos";
	/// The most picked in one session, by the
	/// [reference](https://developers.google.com/photos/picker/reference/rest/v1/sessions#pickingconfig).
	pub(super) const MOST_PICKED: u32 = 2000;
	/// The most pixels of a side, by
	/// [Image base URLs](https://developers.google.com/photos/picker/guides/media-items#image-base-urls).
	const MOST_PIXELS: u32 = 16_383;
	/// By [Manage albums](https://developers.google.com/photos/library/guides/manage-albums).
	const MOST_TITLE: usize = 500;
	/// By [batchAddMediaItems](https://developers.google.com/photos/library/reference/rest/v1/albums/batchAddMediaItems).
	const MOST_ADDED: usize = 50;
	/// Where to see what became of an upload whose answer was lost.
	const LOOK_FOR_UPLOAD: &'static str = "`google_photos/uploads` lists it \
	                                       where it was made, and uploading it \
	                                       again makes no second";

	/// `segments` beneath a base, each one whole.
	fn path<'a>(segments: impl IntoIterator<Item = &'a str>) -> Url {
		segments.into_iter().fold(Url::default(), Url::push)
	}

	/// A place for its owner to pick `most` pictures
	/// ([sessions.create](https://developers.google.com/photos/picker/reference/rest/v1/sessions/create)).
	///
	/// Asked again where its answer was lost: nobody has the address of the
	/// other, which lapses unused.
	///
	/// # Errors
	/// Errors where `most` is none, which Google takes for the most there may
	/// be, or more than that.
	pub(super) async fn pick(&self, most: u32) -> Result<PhotosSession> {
		Self::check_most(most)?;
		let request = Request::post(Self::path(["sessions"])).with_json_body(
			&json!({"pickingConfig": {"maxItemCount": most.to_string()}}),
		)?;
		self.picker
			.send(Self::PICK, request, Resend::Safe)
			.await?
			.json::<WireSession>()
			.map(PhotosSession::from)
	}

	pub(super) fn check_most(most: u32) -> Result {
		if !(1..=Self::MOST_PICKED).contains(&most) {
			bevybail!(
				"from 1 to {} pictures are picked at a time, not {most}",
				Self::MOST_PICKED
			);
		}
		OK
	}

	/// How the picking goes
	/// ([sessions.get](https://developers.google.com/photos/picker/reference/rest/v1/sessions/get)).
	pub(super) async fn session(&self, session: &str) -> Result<PhotosSession> {
		self.picker
			.send(
				"get session",
				Request::get(Self::path(["sessions", session])),
				Resend::Safe,
			)
			.await?
			.json::<WireSession>()
			.map(PhotosSession::from)
	}

	/// End a session, what was picked in it no longer read. One already over,
	/// that never was, or that is another's, is a success, Google answering
	/// them alike
	/// ([sessions.delete](https://developers.google.com/photos/picker/reference/rest/v1/sessions/delete)).
	pub(super) async fn end_session(
		&self,
		session: &str,
	) -> Result<PhotosSessionEnded> {
		let request =
			Request::new(HttpMethod::Delete, Self::path(["sessions", session]));
		let answer = self
			.picker
			.send("delete session", request, GoogleReader::repeatable())
			.await;
		match answer {
			Err(err)
				if err.downcast_ref::<ApiError>().is_none_or(|err| {
					err.failure.kind != ApiFailureKind::NotFound
				}) =>
			{
				Err(err)
			}
			_ => PhotosSessionEnded {
				session: session.into(),
			}
			.xok(),
		}
	}

	/// A page of what was picked in a session
	/// ([mediaItems.list](https://developers.google.com/photos/picker/reference/rest/v1/mediaItems/list)).
	pub(super) async fn picked(
		&self,
		session: &str,
		page: Option<PageCursor>,
	) -> Result<Paged<WithBytes>> {
		let mut request = Request::get(Self::path(["mediaItems"]))
			.with_param("sessionId", session)
			.with_param("pageSize", "100");
		if let Some(page) = &page {
			request = request.with_param("pageToken", page.as_str());
		}
		self.picker
			.send(Self::LIST_PICKED, request, Resend::Safe)
			.await?
			.json::<WireItems<WirePicked>>()
			.map(Self::page)
	}

	fn page<T: Into<WithBytes>>(found: WireItems<T>) -> Paged<WithBytes> {
		Paged {
			items: found.media_items.into_iter().map(Into::into).collect(),
			next: Self::next(found.next_page_token),
		}
	}

	/// An empty token is none.
	fn next(token: Option<SmolStr>) -> Option<PageCursor> {
		token.filter(|token| !token.is_empty()).map(PageCursor::new)
	}

	/// The bytes of one picked in a session, found by going through them, since
	/// Google answers none by its id.
	pub(super) async fn picked_file(
		&self,
		session: &str,
		photo: &str,
		within: Option<u32>,
	) -> Result<MediaBytes> {
		Self::check_within(within)?;
		let mut page = None;
		loop {
			let found = self.picked(session, page).await?;
			let one = found.items.into_iter().find(|one| one.item.id == photo);
			match (one, found.next) {
				(Some(one), _) => return self.file(one, within).await,
				(None, Some(next)) => page = Some(next),
				(None, None) => {
					return Err(self.error(
						"get picked photo",
						ApiFailureKind::NotFound,
						format!("no `{photo}` was picked in this session"),
					));
				}
			}
		}
	}

	/// Whether `within` is a side Google scales a picture to.
	fn check_within(within: Option<u32>) -> Result {
		if let Some(within) = within
			&& !(1..=Self::MOST_PIXELS).contains(&within)
		{
			bevybail!(
				"a picture is scaled to within 1 to {} pixels, not {within}",
				Self::MOST_PIXELS
			);
		}
		OK
	}

	/// What is asked for after an address
	/// ([Base URLs](https://developers.google.com/photos/picker/guides/media-items#base-urls)).
	fn wanted(kind: PhotosItemKind, within: Option<u32>) -> String {
		match (kind, within) {
			// a still of it, without the button drawn over it
			(PhotosItemKind::Video, Some(side)) => {
				format!("w{side}-h{side}-no")
			}
			(_, Some(side)) => format!("w{side}-h{side}"),
			(PhotosItemKind::Video, None) => "dv".into(),
			(_, None) => "d".into(),
		}
	}

	/// The bytes of `one`, or a picture of it `within` so many pixels a side.
	async fn file(
		&self,
		one: WithBytes,
		within: Option<u32>,
	) -> Result<MediaBytes> {
		const ACTION: &str = "download photo";
		let WithBytes { item, base_url } = one;
		// a video not worked through may have no address at all, so no still
		if (within.is_none() || base_url.is_empty())
			&& let Some(state) = item.video
			&& matches!(
				state,
				PhotosVideoState::Processing | PhotosVideoState::Failed
			) {
			let (kind, message) = match state {
				PhotosVideoState::Failed => (
					ApiFailureKind::Invalid,
					"Google could not work through the video, and will not \
					 answer it",
				),
				_ => (
					ApiFailureKind::Unavailable,
					"Google is still working through the video: ask again in \
					 a few minutes",
				),
			};
			return Err(self.error(ACTION, kind, message));
		}
		if base_url.is_empty() {
			return Err(self.error(
				ACTION,
				ApiFailureKind::Invalid,
				"Google says nowhere its bytes are",
			));
		}
		let wanted = Self::wanted(item.kind, within);
		let answer = self
			.files
			.send(
				ACTION,
				Request::get(Url::parse(format!("{base_url}={wanted}"))?),
				Resend::Safe,
			)
			.await?;
		let media_type = answer
			.headers
			.first_raw("content-type")
			.or(item.media_type.as_deref())
			.map(MediaType::from_content_type)
			.unwrap_or(MediaType::Bytes);
		MediaBytes::new(media_type, answer.body).xok()
	}

	/// Add `upload` to the library
	/// ([Upload media](https://developers.google.com/photos/library/guides/upload-media)).
	///
	/// Where an answer was lost it is sent again from its bytes on, the same
	/// bytes being the same item under another token, and no page saying
	/// whether one token is taken twice.
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::OutcomeUnknown`] where the second was no
	/// success either.
	pub(super) async fn upload(
		&self,
		upload: PhotosUpload,
	) -> Result<PhotosItem> {
		let lost = match self.upload_once(&upload).await {
			Err(err)
				if err.downcast_ref::<ApiError>().is_some_and(|err| {
					err.failure.kind == ApiFailureKind::OutcomeUnknown
				}) =>
			{
				err
			}
			answer => return answer,
		};
		self.upload_once(&upload).await.map_err(|_| lost)
	}

	async fn upload_once(&self, upload: &PhotosUpload) -> Result<PhotosItem> {
		const ACTION: &str = "create photo";
		let PhotosUpload {
			name,
			bytes,
			description,
		} = upload;
		// 1. its bytes, which are nothing until they are named
		let request = Request::post(Self::path(["uploads"]))
			.with_header_raw("content-type", "application/octet-stream")
			.with_header_raw("x-goog-upload-protocol", "raw")
			.with_header_raw(
				"x-goog-upload-content-type",
				bytes.media_type().as_str(),
			)
			.with_body(bytes.bytes().to_vec());
		let answer = self
			.library
			.send("upload photo", request, Resend::Safe)
			.await?;
		let token = core::str::from_utf8(&answer.body)
			.unwrap_or_default()
			.trim();
		if token.is_empty() || token.starts_with(['{', '<']) {
			return Err(self.error(
				"upload photo",
				ApiFailureKind::Invalid,
				"the answer is no upload token",
			));
		}
		// 2. the item of them
		let mut item = json!({
			"simpleMediaItem": {"fileName": name, "uploadToken": token},
		});
		if let Some(description) = description {
			item["description"] = description.as_str().into();
		}
		let request = Request::post(Self::path(["mediaItems:batchCreate"]))
			.with_json_body(&json!({ "newMediaItems": [item] }))?;
		let [created] = self
			.writes
			.send(ACTION, request, Resend::Once {
				look: Self::LOOK_FOR_UPLOAD,
			})
			.await?
			.json::<WireCreated>()?
			.new_media_item_results;
		// 3. which a success may hold a refusal of
		match (created.status, created.media_item) {
			(WireStatus { code: 0, .. }, Some(item)) => {
				WithBytes::from(item).item.xok()
			}
			(WireStatus { code: 0, .. }, None) => Err(self.error(
				ACTION,
				ApiFailureKind::OutcomeUnknown,
				format!(
					"Google says it was made, and not what: {}",
					Self::LOOK_FOR_UPLOAD
				),
			)),
			(WireStatus { code, message }, _) => {
				Err(self.error(ACTION, Self::kind_of(code), message))
			}
		}
	}

	/// By those the guides show
	/// ([Upload media](https://developers.google.com/photos/library/guides/upload-media),
	/// [Access media items](https://developers.google.com/photos/library/guides/access-media-items)),
	/// the message telling of any other.
	fn kind_of(code: u32) -> ApiFailureKind {
		match code {
			3 => ApiFailureKind::Invalid,
			13 => ApiFailureKind::Unavailable,
			_ => ApiFailureKind::Unknown,
		}
	}

	/// A page of what was uploaded here, the latest first
	/// ([mediaItems.list](https://developers.google.com/photos/library/reference/rest/v1/mediaItems/list)),
	/// or of what is in `album`, in its order
	/// ([mediaItems.search](https://developers.google.com/photos/library/reference/rest/v1/mediaItems/search)).
	pub(super) async fn uploads(
		&self,
		album: Option<&str>,
		page: Option<PageCursor>,
	) -> Result<Paged<PhotosItem>> {
		let request = match album {
			Some(album) => {
				let mut body = json!({"albumId": album, "pageSize": 100});
				if let Some(page) = &page {
					body["pageToken"] = page.as_str().into();
				}
				Request::post(Self::path(["mediaItems:search"]))
					.with_json_body(&body)?
			}
			None => {
				let request = Request::get(Self::path(["mediaItems"]))
					.with_param("pageSize", "100");
				match &page {
					Some(page) => {
						request.with_param("pageToken", page.as_str())
					}
					None => request,
				}
			}
		};
		self.library
			.send("list uploads", request, Resend::Safe)
			.await?
			.json::<WireItems<WireUploaded>>()
			.map(Self::page)?
			.map(|one| one.item)
			.xok()
	}

	/// The bytes of one uploaded here
	/// ([mediaItems.get](https://developers.google.com/photos/library/reference/rest/v1/mediaItems/get)).
	pub(super) async fn uploaded_file(
		&self,
		photo: &str,
		within: Option<u32>,
	) -> Result<MediaBytes> {
		Self::check_within(within)?;
		let one = self
			.library
			.send(
				"get photo",
				Request::get(Self::path(["mediaItems", photo])),
				Resend::Safe,
			)
			.await?
			.json::<WireUploaded>()?;
		self.file(one.into(), within).await
	}

	/// A page of the albums made here
	/// ([albums.list](https://developers.google.com/photos/library/reference/rest/v1/albums/list)).
	pub(super) async fn albums(
		&self,
		page: Option<PageCursor>,
	) -> Result<Paged<PhotosAlbum>> {
		let mut request =
			Request::get(Self::path(["albums"])).with_param("pageSize", "50");
		if let Some(page) = &page {
			request = request.with_param("pageToken", page.as_str());
		}
		let found = self
			.library
			.send("list albums", request, Resend::Safe)
			.await?
			.json::<WireAlbums>()?;
		Paged {
			items: found.albums.into_iter().map(PhotosAlbum::from).collect(),
			next: Self::next(found.next_page_token),
		}
		.xok()
	}

	/// ([albums.get](https://developers.google.com/photos/library/reference/rest/v1/albums/get)).
	pub(super) async fn album(&self, album: &str) -> Result<PhotosAlbum> {
		self.library
			.send(
				"get album",
				Request::get(Self::path(["albums", album])),
				Resend::Safe,
			)
			.await?
			.json::<WireAlbum>()
			.map(PhotosAlbum::from)
	}

	/// # Errors
	/// Errors where Google would not take `title`.
	pub(super) fn check_title(title: &str) -> Result {
		if title.trim().is_empty() {
			bevybail!("an album has a title");
		}
		if title.chars().count() > Self::MOST_TITLE {
			bevybail!(
				"an album's title is of {} characters at most",
				Self::MOST_TITLE
			);
		}
		OK
	}

	/// Make an album, which its owner alone sees until they share it
	/// ([albums.create](https://developers.google.com/photos/library/reference/rest/v1/albums/create)).
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::OutcomeUnknown`] where no reply came,
	/// since asking again would make another of the same title.
	pub(super) fn create_album(
		&self,
		receipts: &CallReceipts,
		title: String,
		token: CallToken,
	) -> Reply<PhotosAlbum> {
		let (client, again) = (self.clone(), self.clone());
		CallReceipts::once(
			Some(receipts),
			"google_photos/create-album",
			token,
			title.clone(),
			move |_| {
				Box::pin(async move {
					Self::check_title(&title)?;
					let request = Request::post(Self::path(["albums"]))
						.with_json_body(&json!({"album": {"title": title}}))?;
					client
						.writes
						.send("create album", request, Resend::Once {
							look: "`google_photos/albums` lists it where it \
							       was made",
						})
						.await?
						.json::<WireAlbum>()
						.map(PhotosAlbum::from)
				})
			},
			|made| vec![made.id.clone()],
			move |made| {
				Box::pin(async move {
					let [id] = made.as_slice() else {
						bevybail!("its receipt names no album");
					};
					again.album(id).await
				})
			},
		)
	}

	/// # Errors
	/// Errors where Google would not take so many at a time.
	pub(super) fn check_added(photos: &[SmolStr]) -> Result {
		if !(1..=Self::MOST_ADDED).contains(&photos.len()) {
			bevybail!(
				"from 1 to {} pictures are added at a time, not {}",
				Self::MOST_ADDED,
				photos.len()
			);
		}
		OK
	}

	/// Put `photos` at the end of an album, all of them or none
	/// ([albums.batchAddMediaItems](https://developers.google.com/photos/library/reference/rest/v1/albums/batchAddMediaItems)).
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::OutcomeUnknown`] where no reply came, no
	/// page saying what adding one twice does.
	pub(super) fn add_to_album(
		&self,
		receipts: &CallReceipts,
		album: SmolStr,
		photos: Vec<SmolStr>,
		token: CallToken,
	) -> Reply<PhotosAdded> {
		let client = self.clone();
		let added = PhotosAdded { album, photos };
		let again = added.clone();
		CallReceipts::once(
			Some(receipts),
			"google_photos/add-to-album",
			token,
			added.clone(),
			move |_| {
				Box::pin(async move {
					Self::check_added(&added.photos)?;
					let method = format!("{}:batchAddMediaItems", added.album);
					let request =
						Request::post(Self::path(["albums", method.as_str()]))
							.with_json_body(
								&json!({"mediaItemIds": added.photos}),
							)?;
					client
						.writes
						.send("add to album", request, Resend::Once {
							look: "`google_photos/uploads --album` lists what \
							       is in it",
						})
						.await?;
					added.xok()
				})
			},
			|added| vec![added.album.clone()],
			move |_| Box::pin(async move { again.xok() }),
		)
	}

	fn error(
		&self,
		action: &'static str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: self.library.product().into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}
}
