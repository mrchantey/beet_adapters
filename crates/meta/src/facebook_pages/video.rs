//! [`FacebookVideos`], a video uploaded in chunks and published by its last
//! call, so nobody sees it until then.
use super::social::*;
use super::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The videos of a Page
/// ([Page videos](https://developers.facebook.com/docs/graph-api/reference/page/videos/)).
///
/// The guide to publishing uploads through an app's own edge instead, which
/// takes a person's token and not a Page's.
#[derive(Clone)]
pub(super) struct FacebookVideos {
	api: ApiClient,
}

/// An upload its Page has not finished, as [`PreparedSocialPost::upload_ids`]
/// holds it.
pub(super) struct VideoUpload {
	session: SmolStr,
	video: SmolStr,
}

impl VideoUpload {
	pub fn into_ids(self) -> Vec<SmolStr> { vec![self.session, self.video] }

	/// # Errors
	/// Errors for ids that are no video's.
	pub fn from_ids(ids: &[SmolStr]) -> Result<Self> {
		match ids {
			[session, video] => Self {
				session: session.clone(),
				video: video.clone(),
			}
			.xok(),
			_ => bevybail!("a video is published once it is prepared"),
		}
	}
}

impl FacebookVideos {
	/// The host a video is uploaded to
	/// ([Publish a video](https://developers.facebook.com/documentation/video-api/guides/publishing)).
	pub const BASE: &'static str = "https://graph-video.facebook.com/v27.0";

	pub fn new(api: ApiClient) -> Self { Self { api } }

	/// Upload a video whole, in the chunks Facebook asks for.
	pub async fn upload(&self, blob: &Blob) -> Result<VideoUpload> {
		let video = blob.get().await?;
		let started = self
			.ask::<UploadStarted>(
				"start video",
				"start",
				Multipart::default().with_part(MultipartPart::field(
					"file_size",
					video.len().to_string(),
				)),
				Resend::Safe,
			)
			.await?;
		let mut next = started.next;
		while let Some(range) = next.of(video.len())? {
			let chunk = MediaBytes::new_octet(video.slice(range.clone()));
			let form = Self::session(&started.upload_session_id)
				.with_part(MultipartPart::field(
					"start_offset",
					range.start.to_string(),
				))
				.with_part(
					MultipartPart::new(chunk)
						.with_name("video_file_chunk")
						.with_filename("chunk"),
				);
			let after = self
				.ask::<UploadRange>(
					"upload video",
					"transfer",
					form,
					Resend::Safe,
				)
				.await?;
			if after == next {
				bevybail!("Facebook asked for the same part of a video again");
			}
			next = after;
		}
		VideoUpload {
			session: started.upload_session_id,
			video: started.video_id,
		}
		.xok()
	}

	/// Finish an upload, which publishes it or schedules it, answering the
	/// video's id.
	pub async fn publish(
		&self,
		upload: VideoUpload,
		post: &SocialPost,
		time: PublishTime,
	) -> Result<SmolStr> {
		let mut form = Self::session(&upload.session);
		if !post.text.is_empty() {
			form.push(MultipartPart::field("description", &post.text));
		}
		if let Some(title) = &post.title {
			form.push(MultipartPart::field("title", title));
		}
		if let PublishTime::At(at) = time {
			for (name, value) in [
				("published", "false".to_string()),
				("scheduled_publish_time", at.secs().to_string()),
				("unpublished_content_type", "SCHEDULED".to_string()),
			] {
				form.push(MultipartPart::field(name, value));
			}
		}
		let done = self
			.ask::<UploadDone>("publish video", "finish", form, Resend::Once {
				look: FacebookSocial::LOOK,
			})
			.await?;
		match done.success {
			true => upload.video.xok(),
			false => Err(FacebookSocial::refused(
				SocialRefusal::Media,
				"Facebook did not finish the video",
			)),
		}
	}

	/// Give an upload up.
	pub async fn cancel(&self, upload: VideoUpload) -> Result {
		self.ask::<UploadDone>(
			"cancel video",
			"cancel",
			Self::session(&upload.session),
			Resend::Safe,
		)
		.await
		.map(drop)
	}

	fn session(id: &SmolStr) -> Multipart {
		Multipart::default()
			.with_part(MultipartPart::field("upload_session_id", id))
	}

	/// Post `form` as a phase of an upload.
	async fn ask<T: DeserializeOwned>(
		&self,
		action: &'static str,
		phase: &str,
		form: Multipart,
		resend: Resend,
	) -> Result<T> {
		let form = form.with_part(MultipartPart::field("upload_phase", phase));
		self.api
			.send(action, FacebookSocial::form("me/videos", &form), resend)
			.await
			.map_err(FacebookSocial::explain)?
			.json::<T>()
	}
}
