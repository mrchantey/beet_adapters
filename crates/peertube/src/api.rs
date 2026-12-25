//! [`PeerTubeApi`], the calls of the
//! [REST API](https://docs.joinpeertube.org/api-rest-reference/api.html) made
//! here.
use crate::reader::*;
use crate::types::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// One channel of the account signed in.
#[derive(Debug, Clone)]
pub(crate) struct PeerTubeApi {
	pub api: ApiClient,
	/// Its handle, ie `garden_talks`.
	pub channel: SmolStr,
}

/// The file of a video, whole.
pub(crate) struct VideoFile {
	pub path: FwdPath,
	pub media_type: SmolStr,
	pub bytes: Bytes,
}

/// A video all but whole, and which there is nothing of on the platform before
/// its last byte arrives.
pub(crate) struct VideoUpload {
	id: SmolStr,
	/// How many bytes of it the platform holds.
	held: usize,
	/// What its file is called there, unlike any other's.
	filename: SmolStr,
}

impl VideoUpload {
	/// As [`PreparedSocialPost::upload_ids`] holds it.
	pub fn into_ids(self) -> Vec<SmolStr> {
		vec![self.id, self.held.to_string().into(), self.filename]
	}

	/// # Errors
	/// Errors for ids that are no upload's.
	pub fn from_ids(ids: &[SmolStr]) -> Result<Self> {
		match ids {
			[id, held, filename] => Self {
				id: id.clone(),
				held: held.parse()?,
				filename: filename.clone(),
			}
			.xok(),
			_ => bevybail!("a video is published once it is prepared"),
		}
	}
}

impl PeerTubeApi {
	/// Where a video shows whose answer was lost.
	const LOOK: &'static str = "look among the account's videos";
	/// How often an upload, its end or a removal is tried.
	const ATTEMPTS: u32 = 3;
	/// How many videos a page is asked for, the most being 100.
	const PAGE: usize = 50;
	/// Every use of AI a video may declare, by
	/// [VideoAIUsageSet](https://docs.joinpeertube.org/api-rest-reference/api/models/videoaiusageset.html).
	const AI_USAGES: [&str; 4] = ["1", "2", "3", "4"];

	/// A page of the channel's videos, the newest first, `start` being how many
	/// came before
	/// ([List videos of a video channel](https://docs.joinpeertube.org/api-rest-reference/api/video.html#operation-api-v1-video-channels-channelhandle-videos-get)).
	pub async fn videos(&self, start: usize) -> Result<PeerTubePage<Video>> {
		let request = Request::get(self.channel_path().push("videos"))
			.with_param("sort", "-publishedAt")
			.with_param("start", &start.to_string())
			.with_param("count", &Self::PAGE.to_string());
		let request = Self::unhidden(request);
		self.api
			.send("list videos", request, Resend::Safe)
			.await?
			.json()
	}

	/// One video, by its uuid, its short one or its number.
	pub async fn video(&self, id: &SocialPostId) -> Result<Video> {
		self.api
			.send(
				"get video",
				Request::get(Self::video_path(id.as_str())),
				Resend::Safe,
			)
			.await?
			.json()
	}

	/// Remove a video for good. An answer that was lost is settled by looking
	/// whether it is still there.
	pub async fn remove(&self, id: &SocialPostId) -> Result {
		let mut attempts = 0;
		loop {
			attempts += 1;
			let removed = self
				.api
				.send(
					"remove video",
					Request::delete(Self::video_path(id.as_str())),
					Resend::Once { look: Self::LOOK },
				)
				.await
				.map(drop);
			let Err(err) = removed else { return OK };
			if !Self::is(&err, ApiFailureKind::OutcomeUnknown) {
				return Err(err);
			}
			match self.video(id).await {
				Err(gone) if Self::is(&gone, ApiFailureKind::NotFound) => {
					return OK;
				}
				Ok(_) if attempts < Self::ATTEMPTS => {}
				_ => return Err(err),
			}
		}
	}

	/// Upload all of `file` but its end, as a video that `about` describes from
	/// its channel's number and its file's name.
	pub async fn begin(
		&self,
		about: impl Fn(u64, SmolStr) -> NewVideo,
		file: &VideoFile,
	) -> Result<VideoUpload> {
		let channel = self
			.api
			.send(
				"get channel",
				Request::get(self.channel_path()),
				Resend::Safe,
			)
			.await?
			.json::<Channel>()?
			.id;
		let piece = self
			.api
			.send("get config", Request::get("config"), Resend::Safe)
			.await?
			.json::<ServerConfig>()?
			.pieces()
			.size(file.bytes.len());
		let mut attempts = 0;
		loop {
			attempts += 1;
			let filename = file.unlike_any_other();
			let about = about(channel, filename.clone());
			let mut upload = VideoUpload {
				id: self.open(&about, file).await?,
				held: 0,
				filename,
			};
			let Err(err) = self.hold(&mut upload, file, piece).await else {
				return upload.xok();
			};
			// what is left there lapses in an hour, should this fail too
			self.cancel(&upload).await.ok();
			// a piece is out of place where one sent twice was taken twice
			if attempts >= Self::ATTEMPTS
				|| !Self::is(&err, ApiFailureKind::Conflict)
			{
				return Err(err);
			}
		}
	}

	/// By [Initialize the resumable upload](https://docs.joinpeertube.org/api-rest-reference/api/video.html#operation-api-v1-videos-upload-resumable-post),
	/// answering its id.
	async fn open(
		&self,
		about: &NewVideo,
		file: &VideoFile,
	) -> Result<SmolStr> {
		let request = Request::post(Self::upload_path())
			.with_header_raw(
				"x-upload-content-length",
				&file.bytes.len().to_string(),
			)
			.with_header_raw("x-upload-content-type", &file.media_type)
			.with_json_body(about)?;
		// one whose answer was lost holds nothing, and lapses in an hour
		let answer =
			self.api.send("open upload", request, Resend::Safe).await?;
		answer
			.headers
			.first_raw("location")
			.map(Url::coerce)
			.and_then(|url| url.get_param("upload_id").map(SmolStr::new))
			.ok_or_else(|| {
				bevyhow!("the platform names no upload to send a video to")
			})
	}

	/// Send every piece of `file` before its last. None of them makes a video,
	/// and one sent again is the same bytes in the same place.
	async fn hold(
		&self,
		upload: &mut VideoUpload,
		file: &VideoFile,
		piece: usize,
	) -> Result {
		let end = file.bytes.len().saturating_sub(1) / piece * piece;
		while upload.held < end {
			let range = upload.held..(upload.held + piece).min(end);
			let answer =
				self.put(upload, file, range.clone(), Resend::Safe).await?;
			let held = Self::held(&answer, range.end)?;
			if held <= upload.held {
				bevybail!("the platform takes no more of `{}`", file.path);
			}
			upload.held = held;
		}
		OK
	}

	/// Send the end of a video, which makes it, answering its uuid. Where that
	/// answer is lost the video is looked for, and the end sent again only
	/// where there is none.
	pub async fn finish(
		&self,
		mut upload: VideoUpload,
		title: &str,
		file: &VideoFile,
	) -> Result<SmolStr> {
		let total = file.bytes.len();
		let mut lost = None;
		for attempt in 0..Self::ATTEMPTS {
			if attempt > 0 {
				time_ext::sleep(Duration::from_secs(1 << (attempt - 1))).await;
			}
			let sent = self
				.put(&upload, file, upload.held..total, Resend::Once {
					look: Self::LOOK,
				})
				.await
				.and_then(|answer| match answer.parts.status.as_u16() {
					PeerTubeReader::INCOMPLETE => {
						Self::held(&answer, upload.held).map(Err)
					}
					_ => answer
						.json::<Uploaded>()
						.map(|made| Ok(made.video.uuid)),
				});
			match sent {
				Ok(Ok(uuid)) => return uuid.xok(),
				Ok(Err(held)) => upload.held = held,
				Err(err) => {
					if Self::is(&err, ApiFailureKind::OutcomeUnknown) {
						lost.get_or_insert(err);
					} else if lost.is_none() {
						return Err(err);
					}
					if let Ok(Some(uuid)) = self.find(&upload, title).await {
						return uuid.xok();
					}
				}
			}
		}
		Err(lost.unwrap_or_else(|| {
			bevyhow!("the platform takes no more of `{}`", file.path)
		}))
	}

	/// The uuid of the video `upload` made, among the account's newest, whoever
	/// may see them.
	async fn find(
		&self,
		upload: &VideoUpload,
		title: &str,
	) -> Result<Option<SmolStr>> {
		let request = Self::unhidden(
			Request::get("users/me/videos")
				.with_param("sort", "-createdAt")
				.with_param("count", &Self::PAGE.to_string()),
		);
		let newest = self
			.api
			.send("list my videos", request, Resend::Safe)
			.await?
			.json::<PeerTubePage<Video>>()?;
		for video in newest.data {
			if video.name != title {
				continue;
			}
			let source = self
				.api
				.send(
					"get source",
					Request::get(Self::video_path(&video.uuid).push("source")),
					Resend::Safe,
				)
				.await
				.and_then(|answer| answer.json::<VideoSource>());
			match source {
				Ok(source)
					if source.input_filename.as_ref()
						== Some(&upload.filename) =>
				{
					return video.uuid.xsome().xok();
				}
				Ok(_) => {}
				// a video another made has none
				Err(err) if Self::is(&err, ApiFailureKind::NotFound) => {}
				Err(err) => return Err(err),
			}
		}
		None.xok()
	}

	/// By [Cancel the resumable upload](https://docs.joinpeertube.org/api-rest-reference/api/video.html#operation-api-v1-videos-upload-resumable-delete),
	/// one that lapsed being no more there than one canceled.
	pub async fn cancel(&self, upload: &VideoUpload) -> Result {
		let request = Request::delete(
			Self::upload_path().with_param("upload_id", upload.id.as_str()),
		)
		.with_header_raw("content-length", "0");
		match self.api.send("cancel upload", request, Resend::Safe).await {
			Err(err) if !Self::is(&err, ApiFailureKind::NotFound) => Err(err),
			_ => OK,
		}
	}

	/// Send the bytes of `file` in `range`, by
	/// [Send chunk](https://docs.joinpeertube.org/api-rest-reference/api/video.html#operation-api-v1-videos-upload-resumable-put).
	async fn put(
		&self,
		upload: &VideoUpload,
		file: &VideoFile,
		range: core::ops::Range<usize>,
		resend: Resend,
	) -> Result<ApiResponse> {
		let content_range = format!(
			"bytes {}-{}/{}",
			range.start,
			range.end - 1,
			file.bytes.len()
		);
		let request = Request::put(
			Self::upload_path().with_param("upload_id", upload.id.as_str()),
		)
		.with_header_raw("content-type", "application/octet-stream")
		.with_header_raw("content-range", &content_range)
		.with_body(file.bytes.slice(range));
		self.api.send(PeerTubeReader::UPLOAD, request, resend).await
	}

	/// How many bytes the answer to a piece says are held, by its `Range` of
	/// `bytes=0-999999`, else `sent`, the reference having no such header and
	/// the [protocol](https://www.npmjs.com/package/@uploadx/core) it follows
	/// having it.
	fn held(answer: &ApiResponse, sent: usize) -> Result<usize> {
		if answer.parts.status.as_u16() != PeerTubeReader::INCOMPLETE {
			bevybail!("the platform took part of a video for the whole");
		}
		match answer.headers.first_raw("range") {
			None => sent.xok(),
			Some(range) => range
				.strip_prefix("bytes=0-")
				.and_then(|last| last.parse::<usize>().ok())
				.map(|last| last + 1)
				.ok_or_else(|| bevyhow!("`{range}` is no range of a video")),
		}
	}

	/// `request` for a listing, asking for what the account's own preferences
	/// may hide from it: sensitive videos, `both` being a word of PeerTube's
	/// published types which the reference lacks, and those made with AI.
	fn unhidden(request: Request) -> Request {
		Self::AI_USAGES
			.iter()
			.fold(request.with_param("nsfw", "both"), |request, usage| {
				request.with_param("aiUsageOneOf", usage)
			})
	}

	fn channel_path(&self) -> Url {
		Url::coerce("video-channels").push(self.channel.as_str())
	}

	fn video_path(id: &str) -> Url { Url::coerce("videos").push(id) }

	fn upload_path() -> Url { Url::coerce("videos/upload-resumable") }

	fn is(err: &BevyError, kind: ApiFailureKind) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.kind == kind)
	}
}

impl VideoFile {
	/// Its name with something in it no other upload has, by which the video
	/// made of it is found.
	fn unlike_any_other(&self) -> SmolStr {
		let stem = self.path.file_stem().unwrap_or("video");
		let mark = Uuid::new_v4().simple().to_string();
		match self.path.extension() {
			Some(extension) => format!("{stem}-{mark}.{extension}"),
			None => format!("{stem}-{mark}"),
		}
		.into()
	}
}
