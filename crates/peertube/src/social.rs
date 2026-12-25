//! [`PeerTubeSocial`], a channel's videos on the `social` contract.
use crate::api::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

#[derive(Debug, Clone)]
pub(crate) struct PeerTubeSocial {
	pub api: PeerTubeApi,
}

impl PeerTubeSocial {
	/// The fewest and the most characters of a title
	/// ([VideoUploadRequestCommon](https://docs.joinpeertube.org/api-rest-reference/api/models/videouploadrequestcommon.html))
	/// and of a description
	/// ([VideoDetails](https://docs.joinpeertube.org/api-rest-reference/api/models/videodetails.html)).
	const SHORTEST: usize = 3;
	const LONGEST_TITLE: usize = 120;
	const LONGEST_TEXT: usize = 1_000;

	fn refused(
		reason: SocialRefusal,
		message: impl Into<SmolStr>,
	) -> BevyError {
		SocialRefused {
			reason,
			message: message.into(),
		}
		.into()
	}

	/// The platform's refusal of a video as what it refused, any other error as
	/// it is.
	fn explain(err: BevyError) -> BevyError {
		let Some(ApiError { failure, .. }) = err.downcast_ref::<ApiError>()
		else {
			return err;
		};
		let reason = match (failure.code.as_str(), failure.status) {
			("quota_reached", _) => SocialRefusal::Quota,
			("max_file_size_reached", _) | (_, 413 | 415 | 422) => {
				SocialRefusal::Media
			}
			// the platform's upload filter, or a channel of somebody else's
			("", 403) => SocialRefusal::NotAllowed,
			(code, 400) if failure.kind == ApiFailureKind::Invalid => {
				SocialRefusal::Unknown(code.into())
			}
			_ => return err,
		};
		Self::refused(reason, failure.message.as_str())
	}

	/// What the video of `post` is called, by default the first line of its
	/// text.
	fn title(post: &SocialPost) -> &str {
		post.title
			.as_deref()
			.or(post.text.trim_start().lines().next())
			.unwrap_or_default()
			.trim()
	}

	fn video(post: &SocialPost) -> Result<&Blob> {
		match &post.embed {
			Some(SocialEmbed::Video(blob)) => blob.xok(),
			_ => bevybail!("a post on PeerTube is a video"),
		}
	}

	async fn file(blob: &Blob) -> Result<VideoFile> {
		VideoFile {
			media_type: MediaType::from_path(blob.path().as_str())
				.to_string()
				.into(),
			bytes: blob.get().await?,
			path: blob.path().clone(),
		}
		.xok()
	}
}

impl ProductProvider for PeerTubeSocial {
	fn id(&self) -> &'static str { PeerTube::ID }
	fn describe(&self) -> String {
		format!("peertube channel {}", self.api.channel)
	}
}

impl SocialProvider for PeerTubeSocial {
	fn lacks(&self, ability: SocialAbility) -> Option<&'static str> {
		match ability {
			SocialAbility::TextAlone
			| SocialAbility::Link
			| SocialAbility::Images
			| SocialAbility::PrivateImages => Some(
				"a PeerTube channel holds videos, and its api makes no post \
				 without one",
			),
			SocialAbility::Video
			| SocialAbility::Schedule
			| SocialAbility::Remove => None,
		}
	}

	fn text_limit(&self) -> TextLimit {
		TextLimit {
			chars: Self::LONGEST_TEXT,
			..TextLimit::UNLIMITED
		}
	}

	fn check(&self, post: &SocialPost, _time: PublishTime) -> Result {
		// 1. the file, one of an unknown type being the platform's to judge
		let blob = Self::video(post)?;
		let media = MediaType::from_path(blob.path().as_str());
		if !media.is_video() && media != MediaType::Bytes {
			return Err(Self::refused(
				SocialRefusal::Media,
				format!("`{}` is not a video", blob.path()),
			));
		}
		// 2. what it is called
		let found = Self::title(post).chars().count();
		if !(Self::SHORTEST..=Self::LONGEST_TITLE).contains(&found) {
			return Err(Self::refused(
				SocialRefusal::NotAllowed,
				format!(
					"the title is {found} characters, and of {} to {}: give \
					 one where the text's first line cannot be it",
					Self::SHORTEST,
					Self::LONGEST_TITLE
				),
			));
		}
		// 3. what is said of it, if anything is
		let found = post.text.chars().count();
		if (1..Self::SHORTEST).contains(&found) {
			return Err(Self::refused(
				SocialRefusal::NotAllowed,
				format!(
					"the text is {found} characters and at least {}, or none",
					Self::SHORTEST
				),
			));
		}
		OK
	}

	/// Everything but the end of the file is uploaded, so nothing is on the
	/// platform yet and little is left that may fail. One never published
	/// lapses within an hour.
	fn prepare(
		&self,
		post: SocialPost,
		time: PublishTime,
	) -> Reply<PreparedSocialPost> {
		let this = self.clone();
		Box::pin(async move {
			let file = Self::file(Self::video(&post)?).await?;
			if file.bytes.is_empty() {
				return Err(Self::refused(
					SocialRefusal::Media,
					format!("`{}` is empty", file.path),
				));
			}
			let about = |channel, filename| {
				NewVideo::new(
					Self::title(&post),
					&post.text,
					channel,
					filename,
					time,
				)
			};
			let upload_ids = this
				.api
				.begin(about, &file)
				.await
				.map_err(Self::explain)?
				.into_ids();
			PreparedSocialPost {
				post,
				time,
				upload_ids,
			}
			.xok()
		})
	}

	fn publish(
		&self,
		prepared: PreparedSocialPost,
		_token: CallToken,
	) -> Reply<SocialReceipt> {
		let this = self.clone();
		Box::pin(async move {
			let upload = VideoUpload::from_ids(&prepared.upload_ids)?;
			let file = Self::file(Self::video(&prepared.post)?).await?;
			let uuid = this
				.api
				.finish(upload, Self::title(&prepared.post), &file)
				.await
				.map_err(Self::explain)?;
			SocialReceipt {
				id: SocialPostId::parse(&uuid)?,
				state: match prepared.time {
					PublishTime::Now => SocialPostState::Processing,
					PublishTime::At(at) => SocialPostState::Scheduled(at),
				},
			}
			.xok()
		})
	}

	fn discard(&self, prepared: PreparedSocialPost) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let upload = VideoUpload::from_ids(&prepared.upload_ids)?;
			this.api.cancel(&upload).await
		})
	}

	fn status(&self, id: SocialPostId) -> Reply<SocialPostState> {
		let this = self.clone();
		Box::pin(async move { this.api.video(&id).await?.state().xok() })
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<SocialPostEntry>> {
		let this = self.clone();
		Box::pin(async move {
			let start = match &page {
				Some(page) => page.as_str().parse::<usize>()?,
				None => 0,
			};
			let page = this.api.videos(start).await?;
			let next = start + page.data.len();
			let has_more = !page.data.is_empty() && next < page.total;
			Paged {
				items: page
					.data
					.into_iter()
					.filter_map(|video| video.entry().transpose())
					.collect::<Result<Vec<_>>>()?,
				next: has_more.then(|| PageCursor::new(next.to_string())),
			}
			.xok()
		})
	}

	fn remove(&self, id: SocialPostId) -> Reply {
		let this = self.clone();
		Box::pin(async move { this.api.remove(&id).await })
	}
}
