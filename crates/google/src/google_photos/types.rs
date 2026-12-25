//! What the verbs answer, and the wire types they are read from, each the
//! fields read of a resource of the
//! [picker's reference](https://developers.google.com/photos/picker/reference/rest)
//! or the [library's](https://developers.google.com/photos/library/reference/rest).
use beet::prelude::*;

/// A chance for the account's owner to pick pictures in Google Photos.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhotosSession {
	pub id: SmolStr,
	/// Where they pick, in a browser signed in to the same account. It works
	/// until they are done, and in no frame of another page.
	pub address: Url,
	/// Whether they are done, and what they picked may be read.
	pub is_picked: bool,
	/// How many seconds to wait before asking again, `None` once they are done.
	pub ask_again_seconds: Option<f64>,
	/// How many seconds more to ask for at all, `None` once they are done.
	pub patience_seconds: Option<f64>,
	/// When it is over, and what was picked no longer read.
	#[serde(default, with = "timestamp_iso8601::option")]
	pub expiry: Option<Timestamp>,
}

/// A session that is over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotosSessionEnded {
	pub session: SmolStr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhotosItemKind {
	Photo,
	Video,
	/// Of a kind this does not know.
	Unknown,
}

impl PhotosItemKind {
	/// By what its file is, where Google does not say.
	fn or_of(self, media_type: Option<&SmolStr>) -> Self {
		match (self, media_type) {
			(Self::Unknown, Some(kind)) if kind.starts_with("video/") => {
				Self::Video
			}
			(Self::Unknown, Some(kind)) if kind.starts_with("image/") => {
				Self::Photo
			}
			_ => self,
		}
	}
}

/// Whether Google has worked through a video.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhotosVideoState {
	/// Not to be downloaded yet.
	Processing,
	Ready,
	/// Never to be.
	Failed,
	/// Not said, or in a word this does not know.
	Unknown,
}

/// A picture or a video, picked or uploaded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotosItem {
	/// The same in every session.
	pub id: SmolStr,
	pub kind: PhotosItemKind,
	pub name: Option<SmolStr>,
	/// Ie `image/jpeg`.
	pub media_type: Option<SmolStr>,
	/// When it was taken, which is not when it was uploaded.
	#[serde(default, with = "timestamp_iso8601::option")]
	pub taken: Option<Timestamp>,
	/// In pixels, as it was taken.
	pub width: Option<u32>,
	pub height: Option<u32>,
	/// `None` for a picture.
	pub video: Option<PhotosVideoState>,
	/// What its owner wrote of it, told of one uploaded here alone.
	pub description: Option<String>,
	/// Where its owner sees it, told of one uploaded here alone.
	pub address: Option<Url>,
}

/// An album made here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotosAlbum {
	pub id: SmolStr,
	pub title: String,
	/// How many are in it.
	pub count: u64,
	/// Where its owner sees it.
	pub address: Option<Url>,
}

/// What was put in an album.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotosAdded {
	pub album: SmolStr,
	pub photos: Vec<SmolStr>,
}

/// An item, and where its bytes are for the next hour, which wants what is
/// asked for after it.
pub(super) struct WithBytes {
	pub item: PhotosItem,
	pub base_url: String,
}

/// A span as `3.5s`.
#[derive(Deserialize)]
#[serde(try_from = "String")]
struct WireDuration(f64);

impl TryFrom<String> for WireDuration {
	type Error = String;
	fn try_from(text: String) -> Result<Self, String> {
		text.strip_suffix('s')
			.and_then(|seconds| seconds.parse().ok())
			.map(Self)
			.ok_or_else(|| "a span of time is seconds, ie `3.5s`".into())
	}
}

/// `PickingSession`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WireSession {
	id: SmolStr,
	picker_uri: Url,
	polling_config: Option<WirePolling>,
	#[serde(default, with = "timestamp_iso8601::option")]
	expire_time: Option<Timestamp>,
	#[serde(default)]
	media_items_set: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WirePolling {
	poll_interval: Option<WireDuration>,
	timeout_in: Option<WireDuration>,
}

impl From<WireSession> for PhotosSession {
	fn from(session: WireSession) -> Self {
		let (ask_again, patience) = session
			.polling_config
			.map(|polling| (polling.poll_interval, polling.timeout_in))
			.unwrap_or_default();
		Self {
			id: session.id,
			address: session.picker_uri,
			is_picked: session.media_items_set,
			ask_again_seconds: ask_again.map(|WireDuration(span)| span),
			patience_seconds: patience.map(|WireDuration(span)| span),
			expiry: session.expire_time,
		}
	}
}

/// A page of either api's items, each call leaving out what is empty.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", bound = "T: DeserializeOwned")]
pub(super) struct WireItems<T> {
	#[serde(default)]
	pub media_items: Vec<T>,
	pub next_page_token: Option<SmolStr>,
}

/// `PickedMediaItem`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WirePicked {
	id: SmolStr,
	#[serde(default, with = "timestamp_iso8601::option")]
	create_time: Option<Timestamp>,
	r#type: Option<SmolStr>,
	media_file: WirePickedFile,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WirePickedFile {
	base_url: String,
	mime_type: Option<SmolStr>,
	filename: Option<SmolStr>,
	#[serde(default)]
	media_file_metadata: WirePickedAbout,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WirePickedAbout {
	width: Option<u32>,
	height: Option<u32>,
	video_metadata: Option<WirePickedVideo>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WirePickedVideo {
	processing_status: Option<SmolStr>,
}

impl PhotosVideoState {
	fn from_wire(word: Option<SmolStr>) -> Self {
		match word.as_deref() {
			Some("PROCESSING") => Self::Processing,
			Some("READY") => Self::Ready,
			Some("FAILED") => Self::Failed,
			_ => Self::Unknown,
		}
	}
}

impl From<WirePicked> for WithBytes {
	fn from(picked: WirePicked) -> Self {
		let file = picked.media_file;
		let about = file.media_file_metadata;
		let kind = match picked.r#type.as_deref() {
			Some("PHOTO") => PhotosItemKind::Photo,
			Some("VIDEO") => PhotosItemKind::Video,
			_ => PhotosItemKind::Unknown,
		}
		.or_of(file.mime_type.as_ref());
		let state = about.video_metadata.and_then(|it| it.processing_status);
		Self {
			item: PhotosItem {
				id: picked.id,
				kind,
				name: file.filename,
				media_type: file.mime_type,
				taken: picked.create_time,
				width: about.width,
				height: about.height,
				video: (kind == PhotosItemKind::Video)
					.then(|| PhotosVideoState::from_wire(state)),
				description: None,
				address: None,
			},
			base_url: file.base_url,
		}
	}
}

/// `MediaItem`, its sizes text.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WireUploaded {
	id: SmolStr,
	description: Option<String>,
	product_url: Option<Url>,
	/// Left out of the answer to an upload.
	base_url: Option<String>,
	mime_type: Option<SmolStr>,
	#[serde(default)]
	media_metadata: WireUploadedAbout,
	filename: Option<SmolStr>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireUploadedAbout {
	#[serde(default, with = "timestamp_iso8601::option")]
	creation_time: Option<Timestamp>,
	width: Option<SmolStr>,
	height: Option<SmolStr>,
	photo: Option<serde::de::IgnoredAny>,
	video: Option<WireUploadedVideo>,
}

#[derive(Deserialize)]
struct WireUploadedVideo {
	status: Option<SmolStr>,
}

impl From<WireUploaded> for WithBytes {
	fn from(uploaded: WireUploaded) -> Self {
		let about = uploaded.media_metadata;
		let size = |size: Option<SmolStr>| size.and_then(|it| it.parse().ok());
		Self {
			item: PhotosItem {
				id: uploaded.id,
				kind: match (&about.video, &about.photo) {
					(Some(_), _) => PhotosItemKind::Video,
					(None, Some(_)) => PhotosItemKind::Photo,
					(None, None) => PhotosItemKind::Unknown,
				}
				.or_of(uploaded.mime_type.as_ref()),
				name: uploaded.filename,
				media_type: uploaded.mime_type,
				taken: about.creation_time,
				width: size(about.width),
				height: size(about.height),
				video: about
					.video
					.map(|video| PhotosVideoState::from_wire(video.status)),
				description: uploaded.description,
				address: uploaded.product_url,
			},
			base_url: uploaded.base_url.unwrap_or_default(),
		}
	}
}

/// `BatchCreateMediaItemsResponse`, of the one item sent.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WireCreated {
	pub new_media_item_results: [WireCreatedItem; 1],
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WireCreatedItem {
	#[serde(default)]
	pub status: WireStatus,
	pub media_item: Option<WireUploaded>,
}

/// `google.rpc.Status`, a code of zero left out.
#[derive(Default, Deserialize)]
pub(super) struct WireStatus {
	#[serde(default)]
	pub code: u32,
	#[serde(default)]
	pub message: String,
}

/// `Album`, an empty one having no count.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WireAlbum {
	id: SmolStr,
	#[serde(default)]
	title: String,
	product_url: Option<Url>,
	media_items_count: Option<SmolStr>,
}

impl From<WireAlbum> for PhotosAlbum {
	fn from(album: WireAlbum) -> Self {
		Self {
			id: album.id,
			title: album.title,
			count: album
				.media_items_count
				.and_then(|count| count.parse().ok())
				.unwrap_or_default(),
			address: album.product_url,
		}
	}
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WireAlbums {
	#[serde(default)]
	pub albums: Vec<WireAlbum>,
	pub next_page_token: Option<SmolStr>,
}
