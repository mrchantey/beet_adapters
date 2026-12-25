//! What Google Photos does, no contract being about a library of pictures.
use super::client::*;
use super::product::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Begin a session for the account's owner to pick pictures and videos in,
/// answering the address they pick them at. Nothing is read until they do.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GooglePhotosPick(
	cx: ActionContext<GooglePhotosPickInput>,
) -> Result<MediaBytes> {
	let most = cx.input.most.unwrap_or(GooglePhotosClient::MOST_PICKED);
	let session = ProductMount::own_of::<GooglePhotosClient>(&cx.caller)
		.await?
		.pick(most)
		.await?;
	MediaBytes::serialize(MediaType::Json, &session)
}

/// What [`GooglePhotosPick`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct GooglePhotosPickInput {
	/// How many may be picked, 2000 being the most and what it is where left
	/// out.
	#[serde(default)]
	pub most: Option<u32>,
}

impl GooglePhotosPick {
	/// Whose pictures a call would ask for, for whoever is asked to consent to
	/// it.
	pub(crate) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let GooglePhotosPickInput { most } = cx.input.body.into_json().await?;
		let most = most.unwrap_or(GooglePhotosClient::MOST_PICKED);
		GooglePhotosClient::check_most(most)?;
		let client =
			ProductMount::own_of::<GooglePhotosClient>(&cx.caller).await?;
		format!(
			"{most} at most of the pictures of `{}`, whichever its owner picks",
			client.account.name()
		)
		.xok()
	}
}

/// How a session's picking goes: whether they are done, and how long to wait
/// before asking again.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GooglePhotosSession(
	/// The session's id, as `google_photos/pick` answers it.
	#[param(path)]
	session: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let session = ProductMount::own_of::<GooglePhotosClient>(&cx.caller)
		.await?
		.session(&session)
		.await?;
	MediaBytes::serialize(MediaType::Json, &session)
}

/// What was picked in a session, once they are done.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GooglePhotosPicked(
	/// The session's id, as `google_photos/pick` answers it.
	#[param(path)]
	session: SmolStr,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let picked = ProductMount::own_of::<GooglePhotosClient>(&cx.caller)
		.await?
		.picked(&session, page.map(PageCursor::new))
		.await?
		.map(|one| one.item);
	MediaBytes::serialize(MediaType::Json, &picked)
}

/// A picture, without where it was taken, or a video, that was picked. Answers
/// the file itself.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GooglePhotosPickedFile(
	/// The session's id, as `google_photos/pick` answers it.
	#[param(path)]
	session: SmolStr,
	/// Its id, as `google_photos/picked` lists it.
	#[param(path)]
	photo: SmolStr,
	/// Scaled to so many pixels a side at most, ie `1024`, and of a video a
	/// still of it. The whole of either where left out.
	#[param]
	within: Option<u32>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	ProductMount::own_of::<GooglePhotosClient>(&cx.caller)
		.await?
		.picked_file(&session, &photo, within)
		.await
}

/// End a session once what was picked is read, which nothing reads after. One
/// already over is a success.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GooglePhotosEndSession(
	/// The session's id, as `google_photos/pick` answers it.
	#[param(path)]
	session: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let ended = ProductMount::own_of::<GooglePhotosClient>(&cx.caller)
		.await?
		.end_session(&session)
		.await?;
	MediaBytes::serialize(MediaType::Json, &ended)
}

/// Add a picture or a video to the account's Google Photos, which its owner
/// alone may remove, there. The same bytes twice are one item.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GooglePhotosUpload(
	cx: ActionContext<GooglePhotosUploadInput>,
) -> Result<MediaBytes> {
	let upload = cx.input.prepare(&cx.caller).await?;
	let item = ProductMount::own_of::<GooglePhotosClient>(&cx.caller)
		.await?
		.upload(upload)
		.await?;
	MediaBytes::serialize(MediaType::Json, &item)
}

/// What [`GooglePhotosUpload`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct GooglePhotosUploadInput {
	/// A picture of 200 MB at most, or a video.
	pub file: FileArgument,
	/// What a person wrote of it, ie `Holiday dinner`, in under 1000
	/// characters. Google has no made up text here, ie a file's name or tags.
	#[serde(default)]
	pub description: Option<String>,
}

impl GooglePhotosUploadInput {
	async fn prepare(self, caller: &AsyncEntity) -> Result<PhotosUpload> {
		let bytes = self.file.read(caller).await?;
		PhotosUpload::new(self.file.name(), bytes, self.description)
	}
}

impl GooglePhotosUpload {
	/// What a call would upload, for whoever is asked to consent to it.
	pub(crate) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let input: GooglePhotosUploadInput = cx.input.body.into_json().await?;
		let upload = input.prepare(&cx.caller).await?;
		let client =
			ProductMount::own_of::<GooglePhotosClient>(&cx.caller).await?;
		format!(
			"{}, into the Google Photos of `{}`, counting towards its storage",
			upload.describe(),
			client.account.name()
		)
		.xok()
	}
}

/// What was uploaded here, the latest first, or what is in one album, in its
/// order.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GooglePhotosUploads(
	/// An album's id, as `google_photos/albums` lists it.
	#[param]
	album: Option<SmolStr>,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let found = ProductMount::own_of::<GooglePhotosClient>(&cx.caller)
		.await?
		.uploads(album.as_deref(), page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &found)
}

/// A picture, without where it was taken, or a video, uploaded here. Answers
/// the file itself.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GooglePhotosUploadedFile(
	/// Its id, as `google_photos/uploads` lists it.
	#[param(path)]
	photo: SmolStr,
	/// Scaled to so many pixels a side at most, ie `1024`, and of a video a
	/// still of it. The whole of either where left out.
	#[param]
	within: Option<u32>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	ProductMount::own_of::<GooglePhotosClient>(&cx.caller)
		.await?
		.uploaded_file(&photo, within)
		.await
}

/// The albums made here, and how many are in each.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GooglePhotosAlbums(
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let albums = ProductMount::own_of::<GooglePhotosClient>(&cx.caller)
		.await?
		.albums(page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &albums)
}

/// Make an album, which its owner alone sees until they share it, and alone
/// may remove.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GooglePhotosCreateAlbum(
	cx: ActionContext<GooglePhotosCreateAlbumInput>,
) -> Result<MediaBytes> {
	let client = ProductMount::own_of::<GooglePhotosClient>(&cx.caller).await?;
	let receipts = receipts(&cx.caller, &client);
	let GooglePhotosCreateAlbumInput { title, token } = cx.input;
	let album = client
		.create_album(&receipts, title, act_token(token))
		.await?;
	MediaBytes::serialize(MediaType::Json, &album)
}

/// What [`GooglePhotosCreateAlbum`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct GooglePhotosCreateAlbumInput {
	/// 500 characters at most.
	pub title: String,
	/// Names this act, so asking again makes one album. Minted where left out.
	#[serde(default)]
	pub token: Option<SmolStr>,
}

impl GooglePhotosCreateAlbum {
	/// What a call would make, for whoever is asked to consent to it.
	pub(crate) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let GooglePhotosCreateAlbumInput { title, .. } =
			cx.input.body.into_json().await?;
		GooglePhotosClient::check_title(&title)?;
		let client =
			ProductMount::own_of::<GooglePhotosClient>(&cx.caller).await?;
		format!(
			"the album {title:?}, in the Google Photos of `{}`",
			client.account.name()
		)
		.xok()
	}
}

/// Put what was uploaded here at the end of an album made here, all of it or
/// none. Everybody its owner shared the album with sees it.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GooglePhotosAddToAlbum(
	cx: ActionContext<GooglePhotosAddToAlbumInput>,
) -> Result<MediaBytes> {
	let client = ProductMount::own_of::<GooglePhotosClient>(&cx.caller).await?;
	let receipts = receipts(&cx.caller, &client);
	let GooglePhotosAddToAlbumInput {
		album,
		photos,
		token,
	} = cx.input;
	let added = client
		.add_to_album(&receipts, album, photos, act_token(token))
		.await?;
	MediaBytes::serialize(MediaType::Json, &added)
}

/// What [`GooglePhotosAddToAlbum`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct GooglePhotosAddToAlbumInput {
	/// The album's id, as `google_photos/albums` lists it.
	pub album: SmolStr,
	/// The id of each, as `google_photos/uploads` lists it, 50 at most.
	pub photos: Vec<SmolStr>,
	/// Names this act, so asking again adds them once. Minted where left out.
	#[serde(default)]
	pub token: Option<SmolStr>,
}

impl GooglePhotosAddToAlbum {
	/// What a call would show and where, for whoever is asked to consent to it.
	pub(crate) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let GooglePhotosAddToAlbumInput { album, photos, .. } =
			cx.input.body.into_json().await?;
		GooglePhotosClient::check_added(&photos)?;
		let album = ProductMount::own_of::<GooglePhotosClient>(&cx.caller)
			.await?
			.album(&album)
			.await?;
		format!(
			"{} of what was uploaded, into the album {:?} of {}, where \
			 everybody it is shared with sees them",
			photos.len(),
			album.title,
			album.count
		)
		.xok()
	}
}

/// Where the acts of `client`'s account are remembered.
fn receipts(caller: &AsyncEntity, client: &GooglePhotosClient) -> CallReceipts {
	CallReceipts::nearest(
		caller.clone(),
		GooglePhotos::ID,
		client.account.name(),
	)
}

fn act_token(token: Option<SmolStr>) -> CallToken {
	token.map_or_else(CallToken::mint, CallToken::new)
}
