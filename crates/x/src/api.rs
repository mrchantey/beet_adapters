//! [`XApi`], the calls of the
//! [X API](https://docs.x.com/x-api/introduction) made here.
use crate::social::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The API as the user signed in.
#[derive(Debug, Clone)]
pub(crate) struct XApi {
	pub api: ApiClient,
}

/// What a file is uploaded as.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct UploadKind {
	pub media_type: &'static str,
	/// By [Media categories](https://docs.x.com/x-api/media/quickstart/best-practices#media-categories),
	/// whose limits are the file's.
	pub category: &'static str,
}

impl UploadKind {
	/// One of the four images X takes, by the name of its file, a GIF being
	/// animated where it `is_alone`.
	pub fn image(path: &str, is_alone: bool) -> Option<Self> {
		let media_type = match MediaType::from_path(path) {
			MediaType::Jpeg => "image/jpeg",
			MediaType::Png => "image/png",
			MediaType::Webp => "image/webp",
			MediaType::Gif => "image/gif",
			_ => return None,
		};
		Self {
			media_type,
			category: match media_type {
				"image/gif" if is_alone => "tweet_gif",
				_ => "tweet_image",
			},
		}
		.xsome()
	}

	/// A video of a type
	/// [Initialize Media Upload](https://docs.x.com/x-api/media/initialize-media-upload)
	/// lists.
	pub fn video(path: &str) -> Option<Self> {
		let (_, extension) = path.rsplit_once('.')?;
		Self {
			media_type: match extension.to_ascii_lowercase().as_str() {
				"mp4" | "m4v" => "video/mp4",
				"mov" | "qt" => "video/quicktime",
				"webm" => "video/webm",
				"ts" => "video/mp2t",
				_ => return None,
			},
			category: "tweet_video",
		}
		.xsome()
	}
}

impl XApi {
	/// Where a post shows whose answer was lost.
	const LOOK: &'static str = "look among the account's posts";
	/// Posts on a page of a listing, of the 5 to 100 allowed, each one read
	/// being billed.
	pub const PAGE: usize = 20;
	/// The bytes of a segment, "up to 8 MB"
	/// ([Append Media Upload](https://docs.x.com/x-api/media/append-media-upload)).
	pub const SEGMENT: u64 = 8_000_000;
	/// How often a removal is tried.
	const ATTEMPTS: u32 = 3;
	/// How long X is given to process a file.
	const PATIENCE: Duration = Duration::from_secs(30 * 60);

	/// Who is signed in.
	pub async fn user(&self) -> Result<User> {
		self.api
			.send("read user", Request::get("users/me"), Resend::Safe)
			.await?
			.json::<Answered<User>>()?
			.data
			.xok()
	}

	/// Upload a file in segments and wait until a post may hold it, answering
	/// its id
	/// ([Chunked upload](https://docs.x.com/x-api/media/quickstart/media-upload-chunked)).
	pub async fn upload(
		&self,
		blob: &Blob,
		kind: UploadKind,
		alt_text: Option<&str>,
	) -> Result<SmolStr> {
		// 1. begin, one begun and left being nobody's to see
		let source = BlobSource::open_sized(blob.store(), blob.path())
			.await?
			.with_part_size(Self::SEGMENT);
		let new = NewUpload {
			media_type: kind.media_type,
			media_category: kind.category,
			total_bytes: source.size(),
		};
		let request =
			Request::post("media/upload/initialize").with_json_body(&new)?;
		let id = self
			.api
			.send("begin upload", request, Resend::Safe)
			.await?
			.json::<Answered<Upload>>()?
			.data
			.id;
		// 2. each segment, its index saying where it goes however often it is
		// sent
		let mut parts = source.parts();
		let mut index = 0_u64;
		while let Some(part) = parts.next().await? {
			let media = MediaBytes::new(MediaType::Bytes, part);
			let (content_type, body) = Multipart::default()
				.with_part(MultipartPart::field(
					"segment_index",
					&index.to_string(),
				))
				.with_part(
					MultipartPart::new(media)
						.with_name("media")
						.with_filename("segment"),
				)
				.encode_form();
			let request = Request::post(Self::upload_path(&id, "append"))
				.with_header_raw("content-type", &content_type)
				.with_body(body);
			self.api
				.send("upload segment", request, Resend::Safe)
				.await?;
			index += 1;
		}
		// 3. end, and wait
		let ended = self
			.api
			.send(
				"end upload",
				Request::post(Self::upload_path(&id, "finalize")),
				Resend::Safe,
			)
			.await?
			.json::<Answered<Upload>>()?
			.data;
		self.processed(ended).await?;
		// 4. what it shows
		if let Some(text) = alt_text {
			let request = Request::post("media/metadata").with_json_body(
				&NewMetadata {
					id: &id,
					metadata: Metadata {
						alt_text: AltText { text },
					},
				},
			)?;
			self.api
				.send("describe media", request, Resend::Safe)
				.await?;
		}
		id.xok()
	}

	/// Wait until a file is processed, by
	/// [Get Media Upload Status](https://docs.x.com/x-api/media/get-media-upload-status).
	async fn processed(&self, mut upload: Upload) -> Result {
		const PAUSE: u64 = 5;
		let mut waited = Duration::ZERO;
		while let Some(processing) = &upload.processing_info {
			match processing.state.as_str() {
				"succeeded" => return OK,
				"pending" | "in_progress" => {}
				"failed" => {
					return Err(XSocial::refused(
						SocialRefusal::Media,
						"X could not process a file",
					));
				}
				state => bevybail!("a file is `{state}`, which X never said"),
			}
			if waited >= Self::PATIENCE {
				bevybail!(
					"X is still processing a file after {:?}",
					Self::PATIENCE
				);
			}
			let pause = processing.check_after_secs.unwrap_or(PAUSE).max(1);
			let pause = Duration::from_secs(pause);
			time_ext::sleep(pause).await;
			waited += pause;
			let request = Request::get("media/upload")
				.with_param("command", "STATUS")
				.with_param("media_id", &upload.id);
			upload = self
				.api
				.send("read upload", request, Resend::Safe)
				.await?
				.json::<Answered<Upload>>()?
				.data;
		}
		OK
	}

	/// Make a post. X honors `key` for some apps and ignores it for the rest,
	/// telling neither which it is, so one whose answer was lost is not sent
	/// again
	/// ([Create Post](https://docs.x.com/x-api/posts/create-post)).
	pub async fn publish(
		&self,
		new: &NewPost,
		key: Uuid,
	) -> Result<PublicPost> {
		let request = Request::post("tweets")
			.with_header_raw("idempotency-key", &key.to_string())
			.with_json_body(new)?;
		self.api
			.send("publish post", request, Resend::Once { look: Self::LOOK })
			.await?
			.json::<Answered<PublicPost>>()?
			.data
			.xok()
	}

	pub async fn post(&self, id: &SocialPostId) -> Result<PublicPost> {
		self.api
			.send("get post", Request::get(Self::path(id)), Resend::Safe)
			.await?
			.json::<Answered<PublicPost>>()?
			.data
			.xok()
	}

	/// A page of the posts of the user of this id, the newest first, without
	/// what they repeat or answer
	/// ([Get Posts](https://docs.x.com/x-api/users/get-posts)).
	///
	/// The fields go by the names the reference of this call and X's own
	/// [`@xdevplatform/xdk`](https://www.npmjs.com/package/@xdevplatform/xdk)
	/// have, `post.fields` and `note_post`. The guides still say `tweet.fields`
	/// and `note_tweet`.
	pub async fn posts(
		&self,
		user_id: &str,
		token: Option<&str>,
	) -> Result<PostPage> {
		let path = Url::coerce("users").push(user_id).push("tweets");
		let mut request = Request::get(path)
			.with_param("max_results", &Self::PAGE.to_string())
			.with_param("exclude", "retweets,replies")
			.with_param("post.fields", "created_at,entities,note_post");
		if let Some(token) = token {
			request = request.with_param("pagination_token", token);
		}
		self.api
			.send("list posts", request, Resend::Safe)
			.await?
			.json()
	}

	/// Remove a post for good
	/// ([Delete Post](https://docs.x.com/x-api/posts/delete-post)). An answer
	/// that was lost is settled by looking whether the post is there still.
	pub async fn remove(&self, id: &SocialPostId) -> Result {
		let mut attempts = 0;
		loop {
			attempts += 1;
			let removed = self
				.api
				.send(
					"remove post",
					Request::delete(Self::path(id)),
					Resend::Once { look: Self::LOOK },
				)
				.await;
			let err = match removed {
				Ok(answer) => {
					let Removed { deleted } =
						answer.json::<Answered<Removed>>()?.data;
					return match deleted {
						true => OK,
						false => bevybail!("X did not remove the post"),
					};
				}
				Err(err) if Self::is(&err, ApiFailureKind::OutcomeUnknown) => {
					err
				}
				Err(err) => return Err(err),
			};
			match self.post(id).await {
				Err(err) if Self::is(&err, ApiFailureKind::NotFound) => {
					return OK;
				}
				Ok(_) if attempts < Self::ATTEMPTS => {}
				_ => return Err(err),
			}
		}
	}

	fn path(id: &SocialPostId) -> Url {
		Url::coerce("tweets").push(id.as_str())
	}

	fn upload_path(id: &str, step: &str) -> Url {
		Url::coerce("media/upload").push(id).push(step)
	}

	fn is(err: &BevyError, kind: ApiFailureKind) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.kind == kind)
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn names_the_kind_of_a_file() {
		for (path, is_alone, expected) in [
			("a.jpg", true, Some(("image/jpeg", "tweet_image"))),
			("a.JPEG", false, Some(("image/jpeg", "tweet_image"))),
			("beds/a.png", true, Some(("image/png", "tweet_image"))),
			("a.webp", true, Some(("image/webp", "tweet_image"))),
			("a.gif", true, Some(("image/gif", "tweet_gif"))),
			("a.gif", false, Some(("image/gif", "tweet_image"))),
			("a.avif", true, None),
			("a.mp4", true, None),
			("a", true, None),
		] {
			UploadKind::image(path, is_alone)
				.map(|kind| (kind.media_type, kind.category))
				.xpect_eq(expected);
		}
		for (path, expected) in [
			("a.mp4", Some("video/mp4")),
			("a.M4V", Some("video/mp4")),
			("a.mov", Some("video/quicktime")),
			("a.webm", Some("video/webm")),
			("a.ts", Some("video/mp2t")),
			("a.ogv", None),
			("mp4", None),
		] {
			let kind = UploadKind::video(path);
			kind.map(|kind| kind.media_type).xpect_eq(expected);
			kind.is_none_or(|kind| kind.category == "tweet_video")
				.xpect_true();
		}
	}
}
