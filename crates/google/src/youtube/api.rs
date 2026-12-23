//! [`YouTubeApi`], the calls of the
//! [Data API](https://developers.google.com/youtube/v3/docs) made here.
use super::types::*;
use crate::prelude::*;
use crate::upload::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The channel of the person signed in.
#[derive(Clone)]
pub(super) struct YouTubeApi {
	pub api: ApiClient,
}

/// A video whose upload is begun, and which there is nothing of on YouTube
/// before its last byte arrives.
pub(super) struct VideoSession {
	/// Where its bytes go, which answers what became of them however often it is
	/// asked.
	url: Url,
}

impl VideoSession {
	/// As [`PreparedSocialPost::upload_ids`] holds it.
	pub fn into_ids(self) -> Vec<SmolStr> { vec![self.url.to_string().into()] }

	/// # Errors
	/// Errors for ids that are no upload's.
	pub fn from_ids(ids: &[SmolStr]) -> Result<Self> {
		match ids {
			[url] => Self {
				url: Url::parse(url.as_str())?,
			}
			.xok(),
			_ => bevybail!("a video is published once it is prepared"),
		}
	}
}

impl YouTubeApi {
	/// The host the guide to uploads has
	/// ([Resumable uploads](https://developers.google.com/youtube/v3/guides/using_resumable_upload_protocol)),
	/// which serves the rest of the api too.
	pub const BASE: &'static str = "https://www.googleapis.com/";
	/// Where a video shows whose answer was lost.
	const LOOK: &'static str = "look among the channel's videos";
	/// What a part of an upload is a multiple of, but for the last.
	pub const CHUNK: usize = 256 * 1024;
	/// How often an upload is begun again before it is given up, a part whose
	/// answer was lost being safe to send only to a new one.
	const ATTEMPTS: usize = 3;
	/// What is answered while more of a video is expected, `308 Resume
	/// Incomplete`.
	const INCOMPLETE: u16 = 308;
	/// What to do where the account signed in has no channel.
	const NO_CHANNEL: &'static str = "the account has no YouTube channel: make \
		one on youtube.com, then sign in again";

	fn path(method: &str) -> Url {
		Url::coerce(&format!("youtube/v3/{method}"))
	}

	async fn list<T: DeserializeOwned>(
		&self,
		action: &'static str,
		path: Url,
	) -> Result<YouTubePage<T>> {
		self.api
			.send(action, Request::get(path), Resend::Safe)
			.await?
			.json::<YouTubePage<T>>()
	}

	/// The playlist of everything the channel uploaded, asked each time since
	/// another may be signed in to.
	async fn uploads(&self) -> Result<SmolStr> {
		let path = Self::path("channels")
			.with_param("part", "contentDetails")
			.with_param("mine", "true");
		self.list::<Channel>("get channel", path)
			.await?
			.items
			.pop()
			.ok_or_else(|| bevyhow!("{}", Self::NO_CHANNEL))?
			.content_details
			.related_playlists
			.uploads
			.xok()
	}

	/// A page of the channel's videos, whoever may see them.
	pub async fn videos(
		&self,
		page: Option<PageCursor>,
	) -> Result<YouTubePage<PlaylistItem>> {
		let mut path = Self::path("playlistItems")
			.with_param("part", PlaylistItem::PARTS)
			.with_param("playlistId", self.uploads().await?.as_str())
			.with_param("maxResults", "50");
		if let Some(page) = page {
			path = path.with_param("pageToken", page.as_str());
		}
		self.list("list videos", path).await
	}

	/// One video, an unknown id being left out and not refused.
	pub async fn video(&self, id: &SocialPostId) -> Result<Video> {
		const ACTION: &str = "get video";
		let path = Self::path("videos")
			.with_param("part", "status")
			.with_param("id", id.as_str());
		self.list::<Video>(ACTION, path)
			.await?
			.items
			.pop()
			.ok_or_else(|| {
				ApiError {
					product: self.api.product().into(),
					action: ACTION.into(),
					failure: ApiFailure::new(
						ApiFailureKind::NotFound,
						format!("there is no video `{id}`"),
					),
				}
				.into()
			})
	}

	pub async fn remove(&self, id: &SocialPostId) -> Result {
		let path = Self::path("videos").with_param("id", id.as_str());
		self.api
			.send(
				"remove video",
				Request::new(HttpMethod::Delete, path),
				GoogleReader::repeatable(),
			)
			.await
			.map(drop)
	}

	/// Upload all of a video but its end.
	pub async fn begin(
		&self,
		about: &NewVideo,
		file: &VideoFile,
	) -> Result<VideoSession> {
		let mut attempts = 0;
		loop {
			let session = self.open(about, file).await?;
			attempts += 1;
			match self.hold(&session, file).await {
				Ok(()) => return session.xok(),
				Err(err)
					if attempts < Self::ATTEMPTS && Self::is_lost(&err) => {}
				Err(err) => return Err(err),
			}
		}
	}

	/// Send what comes before the end of `file` until the session holds it,
	/// since it may hold less of a part than was sent.
	async fn hold(&self, session: &VideoSession, file: &VideoFile) -> Result {
		let end = file.held_back();
		let mut next = 0;
		while next < end {
			let answer = self
				.put(session, file, next..end, Resend::Once {
					look: Self::LOOK,
				})
				.await?;
			if answer.parts.status.as_u16() != Self::INCOMPLETE {
				bevybail!(
					"YouTube took part of `{}` for the whole",
					file.name
				);
			}
			let held = Uploaded::held(&answer);
			if held <= next {
				bevybail!("YouTube takes no more of `{}`", file.name);
			}
			next = held;
		}
		OK
	}

	async fn open(
		&self,
		about: &NewVideo,
		file: &VideoFile,
	) -> Result<VideoSession> {
		let path = Url::coerce("upload/youtube/v3/videos")
			.with_param("part", NewVideo::PARTS);
		let request = GoogleUpload::session(
			HttpMethod::Post,
			path,
			about,
			&file.media_type,
			file.bytes.len(),
		)?;
		let answer =
			self.api.send("open upload", request, Resend::Safe).await?;
		let Some(url) = answer.headers.first_raw("location") else {
			bevybail!("YouTube names no session to upload to");
		};
		VideoSession {
			url: Url::parse(url)?,
		}
		.xok()
	}

	/// Send the end of a video, which makes it. An answer that is lost is asked
	/// for again, "the same response that it sent when the upload originally
	/// completed".
	pub async fn finish(
		&self,
		session: &VideoSession,
		file: &VideoFile,
	) -> Result<Video> {
		let total = file.bytes.len();
		let mut start = file.held_back();
		let mut attempts = 0;
		loop {
			attempts += 1;
			let sent = self
				.put(session, file, start..total, Resend::Once {
					look: Self::LOOK,
				})
				.await
				.and_then(Uploaded::read);
			// where to go on from, and the answer that was lost, if one was
			let (held, lost) = match sent {
				Ok(Uploaded::Whole(video)) => return video.xok(),
				Ok(Uploaded::Part(held)) => (held, None),
				Err(err) if Self::is_lost(&err) => {
					match self.look(session, total).await {
						Ok(Uploaded::Whole(video)) => return video.xok(),
						Ok(Uploaded::Part(held)) => (held, Some(err)),
						Err(_) => return Err(err),
					}
				}
				Err(err) => return Err(err),
			};
			if attempts >= Self::ATTEMPTS {
				return Err(lost.unwrap_or_else(|| {
					bevyhow!("YouTube takes no more of `{}`", file.name)
				}));
			}
			start = held;
		}
	}

	/// Ask a session how much of its `total` bytes it holds.
	async fn look(
		&self,
		session: &VideoSession,
		total: usize,
	) -> Result<Uploaded> {
		let asked = Request::put(session.url.clone())
			.with_header_raw("content-range", &format!("bytes */{total}"));
		self.api
			.send("look for video", asked, Resend::Safe)
			.await
			.and_then(Uploaded::read)
	}

	/// Send the bytes of `file` in `range`.
	async fn put(
		&self,
		session: &VideoSession,
		file: &VideoFile,
		range: core::ops::Range<usize>,
		resend: Resend,
	) -> Result<ApiResponse> {
		let total = file.bytes.len();
		let content_range =
			format!("bytes {}-{}/{total}", range.start, range.end - 1);
		let request = Request::put(session.url.clone())
			.with_header_raw("content-type", &file.media_type)
			.with_header_raw("content-range", &content_range)
			.with_body(file.bytes.slice(range));
		self.api.send("upload video", request, resend).await
	}

	fn failure(err: &BevyError) -> Option<&ApiFailure> {
		err.downcast_ref::<ApiError>().map(|err| &err.failure)
	}

	/// Whether nobody can say what became of the call.
	fn is_lost(err: &BevyError) -> bool {
		Self::failure(err).is_some_and(|failure| {
			failure.kind == ApiFailureKind::OutcomeUnknown
		})
	}
}

/// What a session answers of the bytes it was sent.
enum Uploaded {
	/// They are all there, and made this video.
	Whole(Video),
	/// More is expected, from this byte on.
	Part(usize),
}

impl Uploaded {
	fn read(answer: ApiResponse) -> Result<Self> {
		match answer.parts.status.as_u16() {
			YouTubeApi::INCOMPLETE => Self::Part(Self::held(&answer)).xok(),
			_ => Self::Whole(answer.json::<Video>()?).xok(),
		}
	}

	/// How many bytes a `Range` of `bytes=0-999999` says are held, none where
	/// there is none
	/// ([Resumable uploads](https://developers.google.com/youtube/v3/guides/using_resumable_upload_protocol)).
	fn held(answer: &ApiResponse) -> usize {
		answer
			.headers
			.first_raw("range")
			.and_then(|range| range.strip_prefix("bytes=0-"))
			.and_then(|last| last.parse::<usize>().ok())
			.map_or(0, |last| last + 1)
	}
}

/// Reads a refusal as [`GoogleReader`] does, but for two answers of YouTube's.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct YouTubeReader;

impl ReplyReader for YouTubeReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		// an upload that expects more was refused nothing
		if status.as_u16() == YouTubeApi::INCOMPLETE {
			return None;
		}
		let mut failure = GoogleReader.read(action, status, headers, body)?;
		// a `401` which signing in again would not mend
		// ([Errors](https://developers.google.com/youtube/v3/docs/errors))
		if failure.code == "youtubeSignupRequired" {
			failure.kind = ApiFailureKind::Forbidden;
			failure.message = YouTubeApi::NO_CHANNEL.into();
		}
		Some(failure)
	}
}

/// The file of a video, whole.
pub(super) struct VideoFile {
	pub name: SmolStr,
	pub media_type: SmolStr,
	pub bytes: Bytes,
}

impl VideoFile {
	/// Where the end that is held back starts, which is all of a small one.
	fn held_back(&self) -> usize {
		self.bytes.len().saturating_sub(1) / YouTubeApi::CHUNK
			* YouTubeApi::CHUNK
	}
}
