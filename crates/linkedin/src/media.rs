//! [`LinkedInMedia`], the files of a post, uploaded before it is made.
use crate::client::*;
use crate::social::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Uploads what a post embeds until a post may hold it.
#[derive(Clone)]
pub(crate) struct LinkedInMedia {
	pub client: LinkedInClient,
}

impl LinkedInMedia {
	/// The smallest and the largest video, "between 75kb and 500MB"
	/// ([Videos](https://learn.microsoft.com/en-us/linkedin/marketing/community-management/shares/videos-api#video-file-size-specifications)).
	const VIDEO_BYTES: core::ops::RangeInclusive<usize> = 75_000..=500_000_000;
	/// How long LinkedIn is given to process a file.
	const PATIENCE: Duration = Duration::from_secs(10 * 60);

	/// Upload `image` as `owner`'s, answering its id.
	pub async fn image(
		&self,
		owner: &str,
		image: &SocialImage,
	) -> Result<SmolStr> {
		let bytes = image.blob.get().await?;
		let request = InitializeUpload {
			initialize_upload_request: NewImage { owner },
		};
		let Acted {
			value: ImageUpload { upload_url, image },
		} = self
			.client
			.act("open image upload", "images", "initializeUpload", &request)
			.await?
			.json()?;
		self.client.put_image(upload_url, bytes).await?;
		self.ready("images", &image).await?;
		image.xok()
	}

	/// Upload a video as `owner`'s, answering its id.
	pub async fn video(&self, owner: &str, blob: &Blob) -> Result<SmolStr> {
		let bytes = blob.get().await?;
		if !Self::VIDEO_BYTES.contains(&bytes.len()) {
			return Err(LinkedInSocial::refused(
				SocialRefusal::Media,
				format!(
					"`{}` is {} bytes, and a video is from 75 KB to 500 MB",
					blob.path(),
					bytes.len()
				),
			));
		}
		// 1. where its parts go
		let request = InitializeUpload {
			initialize_upload_request: NewVideo {
				owner,
				file_size_bytes: bytes.len(),
				upload_captions: false,
				upload_thumbnail: false,
			},
		};
		let Acted {
			value:
				VideoUpload {
					video,
					upload_token,
					upload_instructions,
				},
		} = self
			.client
			.act("open video upload", "videos", "initializeUpload", &request)
			.await?
			.json()?;
		// 2. the parts, whose names are given back in their order
		let mut uploaded_part_ids = Vec::new();
		for part in upload_instructions {
			let end = bytes.len().min(part.last_byte.saturating_add(1));
			if part.first_byte >= end {
				bevybail!("LinkedIn asked for a part a video has not got");
			}
			let bytes = bytes.slice(part.first_byte..end);
			uploaded_part_ids
				.push(self.client.put_part(part.upload_url, bytes).await?);
		}
		// 3. together
		let request = FinalizeUpload {
			finalize_upload_request: VideoParts {
				video: &video,
				upload_token: &upload_token,
				uploaded_part_ids,
			},
		};
		self.client
			.act("finish video upload", "videos", "finalizeUpload", &request)
			.await?;
		self.ready("videos", &video).await?;
		video.xok()
	}

	/// Wait until a post may hold a file, one made sooner being shown to
	/// nobody. LinkedIn does not say how far a file of a person's own is, and
	/// one it will not speak of is taken to be ready.
	async fn ready(&self, resource: &str, id: &str) -> Result {
		const LONGEST_PAUSE: Duration = Duration::from_secs(30);
		let mut waited = Duration::ZERO;
		let mut pause = Duration::from_secs(1);
		loop {
			let file = match self.client.file(resource, id).await {
				Err(err) if LinkedInClient::is_withheld(&err) => return OK,
				file => file?,
			};
			match file.status {
				MediaStatus::Available => return OK,
				MediaStatus::ProcessingFailed => {
					let reason = file
						.processing_failure_reason
						.unwrap_or("it did not say why".into());
					return Err(LinkedInSocial::refused(
						SocialRefusal::Media,
						format!("LinkedIn could not process a file: {reason}"),
					));
				}
				MediaStatus::Processing if waited >= Self::PATIENCE => {
					bevybail!(
						"LinkedIn is still processing a file after {:?}",
						Self::PATIENCE
					)
				}
				MediaStatus::Processing => {}
			}
			Self::wait(pause).await;
			waited += pause;
			pause = (pause * 2).min(LONGEST_PAUSE);
		}
	}

	/// The future `Send` on every target: a js timer is polled only on the
	/// thread that made it.
	async fn wait(pause: Duration) {
		let wait = time_ext::sleep(pause);
		cfg_if! {
			if #[cfg(target_arch = "wasm32")] {
				beet::exports::SendWrapper::new(wait).await;
			} else {
				wait.await;
			}
		}
	}
}
