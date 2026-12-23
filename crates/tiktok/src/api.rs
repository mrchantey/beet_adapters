//! [`TikTokApi`], the calls of the
//! [Content Posting API](https://developers.tiktok.com/doc/content-posting-api-overview)
//! and of the [Display API](https://developers.tiktok.com/doc/tiktok-api-v2-video-list)
//! made here.
use crate::prelude::*;
use crate::types::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// The account signed in.
#[derive(Clone)]
pub(crate) struct TikTokApi {
	/// What is read, at a pace of its own.
	reads: ApiClient,
	/// What is asked of a post, before it is begun and after.
	posts: ApiClient,
	/// Where a post is begun.
	inits: ApiClient,
	/// Where a video's bytes go, its address being its credential.
	uploads: ApiClient,
}

/// A video whose upload is begun, and which TikTok posts once its last byte
/// arrives.
pub(crate) struct VideoUpload {
	pub publish_id: SmolStr,
	url: Url,
}

impl VideoUpload {
	/// As [`PreparedSocialPost::upload_ids`] holds it.
	pub fn into_ids(self) -> Vec<SmolStr> {
		vec![self.publish_id, self.url.to_string().into()]
	}

	/// # Errors
	/// Errors for ids that are no upload's.
	pub fn from_ids(ids: &[SmolStr]) -> Result<Self> {
		match ids {
			[publish_id, url] => Self {
				publish_id: publish_id.clone(),
				url: Url::parse_absolute(url)?,
			}
			.xok(),
			_ => bevybail!("a video is published once it is prepared"),
		}
	}
}

impl TikTokApi {
	pub const BASE: &'static str = "https://open.tiktokapis.com/v2/";
	/// Where a post shows whose answer was lost.
	const LOOK: &'static str = "look among the account's posts";
	/// The size of each chunk but the last, which takes what is left over,
	/// between the 5 MB and the 64 MB allowed
	/// ([Chunk restrictions](https://developers.tiktok.com/doc/content-posting-api-reference-send-video-file#chunk_restrictions)).
	pub const CHUNK: usize = 10_000_000;
	/// How often the end of a video is sent before it is given up.
	const ATTEMPTS: usize = 3;
	/// Posts on a page of a listing, the most TikTok gives.
	const PAGE: usize = 20;
	/// The six hundred reads a minute of
	/// [Rate limits](https://developers.tiktok.com/doc/tiktok-api-v2-rate-limit).
	const READ_PACE: Pace = Pace {
		at_once: 10,
		per_minute: 600,
		..Pace::UNLIMITED
	};
	/// The twenty a minute of asking what a creator may post
	/// ([Query Creator Info](https://developers.tiktok.com/doc/content-posting-api-reference-query-creator-info)),
	/// within which the thirty of asking what became of a post are kept too
	/// ([Get Post Status](https://developers.tiktok.com/doc/content-posting-api-reference-get-video-status)).
	const POST_PACE: Pace = Pace {
		at_once: 5,
		per_minute: 20,
		..Pace::UNLIMITED
	};
	/// The six posts a minute that may be begun, of a video
	/// ([Post a Video Directly](https://developers.tiktok.com/doc/content-posting-api-reference-direct-post))
	/// or of photos
	/// ([Post or Upload Photos](https://developers.tiktok.com/doc/content-posting-api-reference-photo-post)).
	const INIT_PACE: Pace = Pace {
		at_once: 5,
		per_minute: 6,
		..Pace::UNLIMITED
	};

	pub fn new(mount: &ProductMount) -> Result<Self> {
		let api = || {
			mount.api(Url::parse(Self::BASE)?, Audience::Account, TikTokReader)
		};
		// an upload is wherever TikTok says, under its own domain
		let uploads = mount
			.open_api(
				Url::parse("https://open-upload.tiktokapis.com/")?,
				TikTokReader,
			)?
			.with_shaper(Arc::new(|mut shaped: ApiRequest| {
				Box::pin(async move {
					let url = shaped.request.url();
					let host = url
						.host()
						.filter(|host| host.ends_with(".tiktokapis.com"))
						.filter(|_| url.scheme().is_secure())
						.ok_or_else(|| {
							bevyhow!("an upload is at no address of TikTok's")
						})?;
					shaped.base = Url::parse(format!("https://{host}/"))?;
					shaped.xok()
				})
			}));
		Self {
			reads: mount.paced(api()?, Self::READ_PACE)?,
			posts: mount.paced(api()?, Self::POST_PACE)?,
			inits: mount.paced(api()?, Self::INIT_PACE)?,
			uploads,
		}
		.xok()
	}

	/// Whose account `api` is.
	pub async fn identity(api: &ApiClient) -> Result<VendorAccountIdentity> {
		let request =
			Request::get("user/info/").with_param("fields", User::FIELDS);
		let user = api
			.send("get user", request, Resend::Safe)
			.await?
			.json::<TikTokAnswer<UserInfo>>()?
			.data
			.user;
		VendorAccountIdentity {
			id: Some(user.open_id),
			name: user.display_name,
		}
		.xok()
	}

	async fn ask<T: DeserializeOwned>(
		api: &ApiClient,
		action: &'static str,
		path: &str,
		body: &impl Serialize,
		resend: Resend,
	) -> Result<T> {
		let request = Request::post(path).with_json_body(body)?;
		api.send(action, request, resend)
			.await?
			.json::<TikTokAnswer<T>>()?
			.data
			.xok()
	}

	fn failed(
		&self,
		action: &'static str,
		kind: ApiFailureKind,
		message: String,
	) -> BevyError {
		ApiError {
			product: self.reads.product().into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}

	fn failure(err: &BevyError) -> Option<&ApiFailure> {
		err.downcast_ref::<ApiError>().map(|err| &err.failure)
	}

	/// Whether nobody can say what became of the call.
	pub fn is_lost(err: &BevyError) -> bool {
		Self::failure(err).is_some_and(|failure| {
			failure.kind == ApiFailureKind::OutcomeUnknown
		})
	}

	// ---- posts ----

	/// A page of the account's public posts, the newest first.
	pub async fn videos(&self, page: Option<PageCursor>) -> Result<VideoPage> {
		#[derive(Serialize)]
		struct Query {
			max_count: usize,
			#[serde(skip_serializing_if = "Option::is_none")]
			cursor: Option<i64>,
		}
		let cursor = page
			.map(|page| page.as_str().parse::<i64>())
			.transpose()
			.map_err(|_| bevyhow!("the page asked for is none of TikTok's"))?;
		Self::ask(
			&self.reads,
			"list posts",
			&format!("video/list/?fields={}", Video::FIELDS),
			&Query {
				max_count: Self::PAGE,
				cursor,
			},
			Resend::Safe,
		)
		.await
	}

	/// One post, an unknown id being left out and not refused.
	pub async fn video(&self, id: &str) -> Result<Video> {
		const ACTION: &str = "get post";
		Self::ask::<FoundVideos>(
			&self.reads,
			ACTION,
			&format!("video/query/?fields={}", Video::FIELDS),
			&serde_json::json!({ "filters": { "video_ids": [id] } }),
			Resend::Safe,
		)
		.await?
		.videos
		.pop()
		.ok_or_else(|| {
			self.failed(
				ACTION,
				ApiFailureKind::NotFound,
				format!("there is no public post `{id}`"),
			)
		})
	}

	// ---- publishing ----

	/// What the account may post now, refused where that is nothing.
	pub async fn creator(&self) -> Result<CreatorInfo> {
		Self::ask(
			&self.posts,
			"get creator",
			"post/publish/creator_info/query/",
			&serde_json::json!({}),
			Resend::Safe,
		)
		.await
	}

	/// What became of a post begun.
	pub async fn publish_status(
		&self,
		publish_id: &str,
	) -> Result<PublishStatus> {
		Self::ask(
			&self.posts,
			"get post status",
			"post/publish/status/fetch/",
			&serde_json::json!({ "publish_id": publish_id }),
			Resend::Safe,
		)
		.await
	}

	/// Post photos TikTok fetches, which it begins to at once.
	pub async fn post_photos(&self, photos: &NewPhotos<'_>) -> Result<Begun> {
		Self::ask(
			&self.inits,
			"publish photos",
			"post/publish/content/init/",
			photos,
			Resend::Once { look: Self::LOOK },
		)
		.await
	}

	/// Upload all of a video but its last chunk, which leaves it unposted.
	pub async fn begin(
		&self,
		about: NewVideoInfo<'_>,
		file: &VideoFile,
	) -> Result<VideoUpload> {
		// 1. one begun twice is posted neither time
		let begun = Self::ask::<Begun>(
			&self.inits,
			"begin video",
			"post/publish/video/init/",
			&NewVideo {
				post_info: about,
				source_info: file.source(),
			},
			Resend::Safe,
		)
		.await?;
		let Some(url) = begun.upload_url else {
			bevybail!("TikTok names no address to upload the video to");
		};
		let upload = VideoUpload {
			publish_id: begun.publish_id,
			url: Url::parse_absolute(&url)?,
		};
		// 2. each chunk in its order
		for start in (0..file.held_back()).step_by(Self::CHUNK) {
			let range = start..start + Self::CHUNK;
			match self.put(&upload, file, range, Resend::Safe).await {
				Ok(_) => {}
				// one it has already, its first answer lost
				Err(err)
					if Self::failure(&err)
						.is_some_and(|failure| failure.status == 416) => {}
				Err(err) => return Err(err),
			}
		}
		upload.xok()
	}

	/// Send the last chunk of a video, which posts it. Where its answer is lost
	/// TikTok says how much of the video it has.
	pub async fn finish(
		&self,
		upload: &VideoUpload,
		file: &VideoFile,
	) -> Result {
		let total = file.bytes.len();
		let mut attempts = 0;
		loop {
			let sent = self
				.put(upload, file, file.held_back()..total, Resend::Once {
					look: Self::LOOK,
				})
				.await;
			let lost = match sent {
				Ok(answer) if answer.status == StatusCode::CREATED => {
					return OK;
				}
				Ok(_) => self.failed(
					"upload video",
					ApiFailureKind::OutcomeUnknown,
					format!("TikTok did not say it has it all: {}", Self::LOOK),
				),
				Err(err) if Self::is_lost(&err) => err,
				Err(err) => return Err(err),
			};
			attempts += 1;
			match self.publish_status(&upload.publish_id).await {
				Ok(status) if status.holds(total) => return OK,
				// it never arrived
				Ok(_) if attempts < Self::ATTEMPTS => {}
				_ => return Err(lost),
			}
		}
	}

	/// Send the bytes of `file` in `range`.
	async fn put(
		&self,
		upload: &VideoUpload,
		file: &VideoFile,
		range: core::ops::Range<usize>,
		resend: Resend,
	) -> Result<ApiResponse> {
		let request = Request::put(upload.url.clone())
			.with_header_raw("content-type", file.media_type)
			.with_header_raw(
				"content-range",
				&format!(
					"bytes {}-{}/{}",
					range.start,
					range.end - 1,
					file.bytes.len()
				),
			)
			.with_body(file.bytes.slice(range));
		self.uploads.send("upload video", request, resend).await
	}
}

/// The file of a video, whole.
pub(crate) struct VideoFile {
	pub media_type: &'static str,
	pub bytes: Bytes,
}

impl VideoFile {
	/// The type TikTok calls the file named `name`, `None` for one it does not
	/// take
	/// ([Video requirements](https://developers.tiktok.com/doc/content-posting-api-media-requirements#video_requirements)).
	pub fn media_type(name: &str) -> Option<&'static str> {
		let (_, extension) = name.rsplit_once('.')?;
		match extension.to_ascii_lowercase().as_str() {
			"mp4" | "m4v" => "video/mp4",
			"webm" => "video/webm",
			"mov" | "qt" => "video/quicktime",
			_ => return None,
		}
		.xsome()
	}

	/// "`total_chunk_count` must equal `video_size` divided by `chunk_size`,
	/// rounded down".
	fn chunks(&self) -> usize { (self.bytes.len() / TikTokApi::CHUNK).max(1) }

	/// Where the last chunk starts, which is all of a small file.
	fn held_back(&self) -> usize { (self.chunks() - 1) * TikTokApi::CHUNK }

	fn source(&self) -> NewVideoSource {
		let total = self.bytes.len();
		let chunks = self.chunks();
		NewVideoSource {
			source: "FILE_UPLOAD",
			video_size: total,
			chunk_size: match chunks {
				1 => total,
				_ => TikTokApi::CHUNK,
			},
			total_chunk_count: chunks,
		}
	}
}
