//! [`YouTubeSocial`], a channel's videos on the `social` contract.
use super::api::*;
use super::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

#[derive(Clone)]
pub(super) struct YouTubeSocial {
	pub api: YouTubeApi,
}

impl YouTubeSocial {
	/// The most characters of a title and of a description
	/// ([Videos](https://developers.google.com/youtube/v3/docs/videos#properties)).
	const LONGEST_TITLE: usize = 100;
	const LONGEST_TEXT: usize = 5_000;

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

	/// YouTube's refusal of a video as what it refused, any other error as it is
	/// ([Errors](https://developers.google.com/youtube/v3/docs/errors#videos.insert)).
	fn explain(err: BevyError) -> BevyError {
		let Some(ApiError { failure, .. }) = err.downcast_ref::<ApiError>()
		else {
			return err;
		};
		let reason = match failure.code.as_str() {
			// the channel's own, and not the project's
			"uploadLimitExceeded" => SocialRefusal::Quota,
			"mediaBodyRequired" | "uploadTooLarge" => SocialRefusal::Media,
			"forbidden" | "forbiddenPrivacySetting" => {
				SocialRefusal::NotAllowed
			}
			code if code.starts_with("invalid")
				&& failure.kind == ApiFailureKind::Invalid =>
			{
				SocialRefusal::Unknown(code.into())
			}
			_ => return err,
		};
		Self::refused(reason, failure.message.as_str())
	}

	/// What the video of `post` is called, by default the first line of its
	/// text, YouTube calling one without a name `unknown`.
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
			_ => bevybail!("a post on YouTube is a video"),
		}
	}

	async fn file(blob: &Blob) -> Result<VideoFile> {
		VideoFile {
			name: blob.path().to_string().into(),
			media_type: MediaType::from_path(blob.path().as_str())
				.to_string()
				.into(),
			bytes: blob.get().await?,
		}
		.xok()
	}
}

impl ProductProvider for YouTubeSocial {
	fn id(&self) -> &'static str { "youtube" }
	fn describe(&self) -> String { "youtube channel".into() }
}

impl SocialProvider for YouTubeSocial {
	fn lacks(&self, ability: SocialAbility) -> Option<&'static str> {
		match ability {
			SocialAbility::TextAlone
			| SocialAbility::Link
			| SocialAbility::Images
			| SocialAbility::PrivateImages => Some(
				"YouTube's api makes videos alone: a post without one is made \
				 by projects it has approved for its pilot",
			),
			_ => None,
		}
	}

	fn text_limit(&self) -> TextLimit {
		TextLimit {
			chars: Self::LONGEST_TEXT,
			..TextLimit::UNLIMITED
		}
	}

	fn check(&self, post: &SocialPost, _time: PublishTime) -> Result {
		// 1. the file, one of an unknown type being YouTube's to judge
		let blob = Self::video(post)?;
		let media = MediaType::from_path(blob.path().as_str());
		if !media.is_video() && media != MediaType::Bytes {
			return Err(Self::refused(
				SocialRefusal::Media,
				format!("`{}` is not a video", blob.path()),
			));
		}
		// 2. what it is called
		let title = Self::title(post);
		if title.is_empty() {
			return Err(Self::refused(
				SocialRefusal::NotAllowed,
				"a video on YouTube has a title, or a text whose first line is",
			));
		}
		let found = title.chars().count();
		if found > Self::LONGEST_TITLE {
			return Err(Self::refused(
				SocialRefusal::NotAllowed,
				format!(
					"the title is {found} characters and at most {}: give one \
					 where the text's first line is too long to be it",
					Self::LONGEST_TITLE
				),
			));
		}
		// 3. what neither may hold
		if [title, &post.text]
			.iter()
			.any(|text| text.contains(['<', '>']))
		{
			return Err(Self::refused(
				SocialRefusal::NotAllowed,
				"YouTube takes no `<` or `>` in a title or a text",
			));
		}
		OK
	}

	/// Everything but the end of the file is uploaded, so nothing is on YouTube
	/// yet and little is left that may fail. One never published lapses by
	/// itself.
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
					format!("`{}` is empty", file.name),
				));
			}
			let about = NewVideo::new(Self::title(&post), &post.text, time);
			let upload_ids = this
				.api
				.begin(&about, &file)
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
			let session = VideoSession::from_ids(&prepared.upload_ids)?;
			let file = Self::file(Self::video(&prepared.post)?).await?;
			let video = this
				.api
				.finish(&session, &file)
				.await
				.map_err(Self::explain)?;
			SocialReceipt {
				id: SocialPostId::parse(&video.id)?,
				state: video.state(),
			}
			.xok()
		})
	}

	fn status(&self, id: SocialPostId) -> Reply<SocialPostState> {
		let this = self.clone();
		Box::pin(async move { this.api.video(&id).await?.state().xok() })
	}

	/// In the order YouTube has them, each page put by when its videos came
	/// out, one that waited having been uploaded before.
	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<SocialPostEntry>> {
		let this = self.clone();
		Box::pin(async move {
			let page = this.api.videos(page).await?;
			let mut items = page
				.items
				.into_iter()
				.filter_map(|item| item.entry().transpose())
				.collect::<Result<Vec<_>>>()?;
			items.sort_by_key(|item| core::cmp::Reverse(item.published_at));
			Paged {
				items,
				next: page.next_page_token.map(PageCursor::new),
			}
			.xok()
		})
	}

	fn remove(&self, id: SocialPostId) -> Reply {
		let this = self.clone();
		Box::pin(async move { this.api.remove(&id).await })
	}
}
