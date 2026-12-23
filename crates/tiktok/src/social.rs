//! [`TikTokSocial`], an account's posts on the `social` contract.
use crate::api::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The posts of the account signed in. A video is uploaded and posted as its
/// last byte arrives, and photos are fetched by TikTok from their public
/// addresses.
#[derive(Clone)]
pub(crate) struct TikTokSocial {
	pub api: TikTokApi,
	/// What the tag says of every post.
	pub choices: TikTok,
}

impl TikTokSocial {
	/// The most UTF-16 units of a video's caption, photos taking more, and of
	/// the title photos have
	/// ([PostInfo](https://developers.tiktok.com/doc/content-posting-api-reference-direct-post#postinfo),
	/// [PhotoPostInfo](https://developers.tiktok.com/doc/content-posting-api-reference-photo-post#photopostinfo)).
	const LONGEST_TEXT: usize = 2_200;
	const LONGEST_TITLE: usize = 90;
	/// ([Photo requirements](https://developers.tiktok.com/doc/content-posting-api-media-requirements#photo_requirements))
	const MOST_PHOTOS: usize = 35;
	/// How long before each look for photos whose answer was lost, listed once
	/// they are moderated, which "usually finishes within 1 minute"
	/// ([Track Post Status](https://developers.tiktok.com/doc/content-posting-api-track-post-status)).
	const LOOKS: [Duration; 5] = [
		Duration::ZERO,
		Duration::from_secs(10),
		Duration::from_secs(20),
		Duration::from_secs(30),
		Duration::from_secs(30),
	];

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

	/// TikTok's refusal of a post as what it refused, any other error as it is.
	fn explain(err: BevyError) -> BevyError {
		let Some(ApiError { failure, .. }) = err.downcast_ref::<ApiError>()
		else {
			return err;
		};
		let reason = match (failure.kind, failure.code.as_str()) {
			(ApiFailureKind::QuotaSpent, _) => SocialRefusal::Quota,
			(_, "url_ownership_unverified" | "invalid_file_upload") => {
				SocialRefusal::Media
			}
			// the address a video goes to, which says no code
			(ApiFailureKind::Forbidden | ApiFailureKind::NotFound, "") => {
				return bevyhow!(
					"the prepared post lapsed, TikTok keeping one for an \
					 hour: prepare it again"
				);
			}
			(ApiFailureKind::Forbidden, _) => SocialRefusal::NotAllowed,
			(ApiFailureKind::Invalid | ApiFailureKind::Unknown, code)
				if !code.is_empty() =>
			{
				SocialRefusal::Unknown(code.into())
			}
			_ => return err,
		};
		let message = match failure.message.is_empty() {
			true => failure.code.as_str(),
			false => failure.message.as_str(),
		};
		Self::refused(reason, message)
	}

	/// Who may see a post, as TikTok calls it.
	fn level(&self) -> Result<&'static str> {
		self.choices
			.visibility
			.map(|visibility| visibility.level())
			.ok_or_else(|| {
				Self::refused(
					SocialRefusal::NotAllowed,
					"TikTok wants it chosen who may see a post: say so on the \
					 tag, ie `visibility=Everyone`",
				)
			})
	}

	/// Refuse an account that may post nothing now, or nothing for those who
	/// are to see it
	/// ([UX requirements](https://developers.tiktok.com/doc/content-sharing-guidelines)).
	async fn allowed(&self) -> Result {
		let creator = self.api.creator().await.map_err(Self::explain)?;
		let level = self.level()?;
		match creator
			.privacy_level_options
			.iter()
			.any(|option| option == level)
		{
			true => OK,
			false => Err(Self::refused(
				SocialRefusal::NotAllowed,
				format!(
					"`{}` posts to {} and not to `{level}`",
					creator.creator_username,
					creator
						.privacy_level_options
						.iter()
						.map(|option| format!("`{option}`"))
						.collect::<Vec<_>>()
						.join(", ")
				),
			)),
		}
	}

	// ---- a video ----

	fn video_info<'a>(&self, post: &'a SocialPost) -> Result<NewVideoInfo<'a>> {
		let choices = &self.choices;
		NewVideoInfo {
			title: &post.text,
			privacy_level: self.level()?,
			disable_comment: !choices.comments,
			disable_duet: !choices.duets,
			disable_stitch: !choices.stitches,
			brand_content_toggle: choices.paid_partnership,
			brand_organic_toggle: choices.own_brand,
			is_aigc: choices.ai_generated,
		}
		.xok()
	}

	async fn file(blob: &Blob) -> Result<VideoFile> {
		let name = blob.path().as_str();
		let Some(media_type) = VideoFile::media_type(name) else {
			return Err(Self::refused(
				SocialRefusal::Media,
				format!("`{name}` is no MP4, WebM or MOV"),
			));
		};
		let bytes = blob.get().await?;
		match bytes.is_empty() {
			true => Err(Self::refused(
				SocialRefusal::Media,
				format!("`{name}` is empty"),
			)),
			false => VideoFile { media_type, bytes }.xok(),
		}
	}

	// ---- photos ----

	/// Where TikTok fetches a photo from, following no redirect.
	async fn address(image: &SocialImage) -> Result<SmolStr> {
		image
			.blob
			.public_url()
			.await?
			.filter(|url| url.starts_with("https://"))
			.map(SmolStr::from)
			.ok_or_else(|| {
				Self::refused(
					SocialRefusal::Media,
					format!(
						"`{}` is served at no public `https` address, which \
						 TikTok fetches it from",
						image.blob.path()
					),
				)
			})
	}

	async fn publish_photos(
		&self,
		post: &SocialPost,
		addresses: &[SmolStr],
	) -> Result<SocialReceipt> {
		let choices = &self.choices;
		let photos = NewPhotos {
			media_type: "PHOTO",
			post_mode: "DIRECT_POST",
			post_info: NewPhotosInfo {
				title: post.title.as_deref(),
				description: &post.text,
				privacy_level: self.level()?,
				disable_comment: !choices.comments,
				auto_add_music: choices.music,
				brand_content_toggle: choices.paid_partnership,
				brand_organic_toggle: choices.own_brand,
			},
			source_info: NewPhotosSource {
				source: "PULL_FROM_URL",
				photo_images: addresses,
				photo_cover_index: 0,
			},
			is_aigc: choices.ai_generated,
		};
		let asked = Timestamp::now();
		match self.api.post_photos(&photos).await {
			Ok(begun) => Self::begun(&begun.publish_id),
			Err(err) if TikTokApi::is_lost(&err) => {
				match self.look_for(&post.text, asked).await {
					Some(video) => SocialReceipt {
						id: SocialPostId::parse(&video.id)?,
						state: SocialPostState::Published { url: video.url()? },
					}
					.xok(),
					None => Err(err),
				}
			}
			Err(err) => Err(Self::explain(err)),
		}
	}

	/// The post captioned `text` and made since `asked`, looked for while
	/// TikTok may be moderating it. `None` says nothing of whether it was made.
	async fn look_for(&self, text: &str, asked: Timestamp) -> Option<Video> {
		/// How far TikTok's clock may be behind this one's.
		const SKEW: Duration = Duration::from_secs(60);
		let is_listed =
			self.choices.visibility == Some(TikTokVisibility::Everyone);
		if !is_listed || text.trim().is_empty() {
			return None;
		}
		for wait in Self::LOOKS {
			Self::wait(wait).await;
			let found = self.api.videos(None).await.ok().and_then(|page| {
				page.videos.into_iter().find(|video| {
					video.created() + SKEW >= asked && video.says(text)
				})
			});
			if found.is_some() {
				return found;
			}
		}
		None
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

	/// The receipt of a post TikTok has all of, whose own id it gives once it
	/// has moderated it.
	fn begun(publish_id: &str) -> Result<SocialReceipt> {
		SocialReceipt {
			id: SocialPostId::parse(publish_id)?,
			state: SocialPostState::Processing,
		}
		.xok()
	}

	/// Whether `id` is a post's own, and not that of its publishing, ie
	/// `v_pub_file~v2-1.123456789`.
	fn is_post(id: &SocialPostId) -> bool {
		id.as_str().bytes().all(|byte| byte.is_ascii_digit())
	}

	fn is_missing(err: &BevyError) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.kind == ApiFailureKind::NotFound)
	}
}

impl ProductProvider for TikTokSocial {
	fn id(&self) -> &'static str { TikTok::ID }
	fn describe(&self) -> String { "tiktok account".into() }
}

impl SocialProvider for TikTokSocial {
	fn lacks(&self, ability: SocialAbility) -> Option<&'static str> {
		match ability {
			SocialAbility::TextAlone => {
				Some("every post is of a video or of photos")
			}
			SocialAbility::Link => {
				Some("no post holds a link, one in a caption being plain text")
			}
			SocialAbility::PrivateImages => Some(
				"TikTok fetches each photo from a public address: keep it in a \
				 store that serves one",
			),
			SocialAbility::Schedule => Some(
				"no call schedules a post, and a prepared one lapses in an hour",
			),
			SocialAbility::Remove => Some(
				"TikTok describes a scope that deletes posts and documents no \
				 call that does: remove it in TikTok",
			),
			SocialAbility::Images | SocialAbility::Video => None,
		}
	}

	fn text_limit(&self) -> TextLimit {
		TextLimit {
			utf16: Self::LONGEST_TEXT,
			..TextLimit::UNLIMITED
		}
	}

	fn check(&self, post: &SocialPost, _: PublishTime) -> Result {
		// 1. what the tag says of every post
		self.level()?;
		if self.choices.paid_partnership
			&& self.choices.visibility == Some(TikTokVisibility::Creator)
		{
			return Err(Self::refused(
				SocialRefusal::NotAllowed,
				"a paid partnership is seen by others than the account itself",
			));
		}
		match &post.embed {
			// 2. photos, one of an unknown type being TikTok's to judge
			Some(SocialEmbed::Images(images)) => {
				let title = post.title.as_deref().unwrap_or_default();
				let found = title.encode_utf16().count();
				if found > Self::LONGEST_TITLE {
					return Err(Self::refused(
						SocialRefusal::NotAllowed,
						format!(
							"the title is {found} characters and at most {}",
							Self::LONGEST_TITLE
						),
					));
				}
				if images.len() > Self::MOST_PHOTOS {
					return Err(Self::refused(
						SocialRefusal::Media,
						format!(
							"a post holds {} photos at most, and this has {}",
							Self::MOST_PHOTOS,
							images.len()
						),
					));
				}
				for SocialImage { blob, .. } in images {
					if !matches!(
						MediaType::from_path(blob.path().as_str()),
						MediaType::Jpeg | MediaType::Webp | MediaType::Bytes
					) {
						return Err(Self::refused(
							SocialRefusal::Media,
							format!("`{}` is no JPEG or WebP", blob.path()),
						));
					}
				}
			}
			// 3. a video
			Some(SocialEmbed::Video(blob)) => {
				if post.title.is_some() {
					return Err(Self::refused(
						SocialRefusal::NotAllowed,
						"TikTok shows the title of photos alone",
					));
				}
				if VideoFile::media_type(blob.path().as_str()).is_none() {
					return Err(Self::refused(
						SocialRefusal::Media,
						format!("`{}` is no MP4, WebM or MOV", blob.path()),
					));
				}
			}
			Some(SocialEmbed::Link(_)) | None => {}
		}
		OK
	}

	/// All of a video but its last chunk is uploaded, and it is posted once that
	/// arrives. One never published lapses in an hour.
	fn prepare(
		&self,
		post: SocialPost,
		time: PublishTime,
	) -> Reply<PreparedSocialPost> {
		let this = self.clone();
		Box::pin(async move {
			this.allowed().await?;
			let upload_ids = match &post.embed {
				Some(SocialEmbed::Video(blob)) => {
					let file = Self::file(blob).await?;
					this.api
						.begin(this.video_info(&post)?, &file)
						.await
						.map_err(Self::explain)?
						.into_ids()
				}
				Some(SocialEmbed::Images(images)) => {
					let mut addresses = Vec::with_capacity(images.len());
					for image in images {
						addresses.push(Self::address(image).await?);
					}
					addresses
				}
				Some(SocialEmbed::Link(_)) | None => {
					bevybail!("a post on TikTok is of a video or of photos")
				}
			};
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
		_: CallToken,
	) -> Reply<SocialReceipt> {
		let this = self.clone();
		Box::pin(async move {
			let PreparedSocialPost {
				post, upload_ids, ..
			} = &prepared;
			let Some(SocialEmbed::Video(blob)) = &post.embed else {
				return this.publish_photos(post, upload_ids).await;
			};
			let upload = VideoUpload::from_ids(upload_ids)?;
			let file = Self::file(blob).await?;
			this.api
				.finish(&upload, &file)
				.await
				.map_err(Self::explain)?;
			Self::begun(&upload.publish_id)
		})
	}

	fn status(&self, id: SocialPostId) -> Reply<SocialPostState> {
		let this = self.clone();
		Box::pin(async move {
			// 1. a post by its own id
			if Self::is_post(&id) {
				let url = this.api.video(id.as_str()).await?.url()?;
				return SocialPostState::Published { url }.xok();
			}
			// 2. one by that of its publishing, once it has its own
			let status = this.api.publish_status(id.as_str()).await?;
			let Some(post) = status.post_id() else {
				return status.state(this.choices.visibility).xok();
			};
			let url = match this.api.video(&post).await {
				Ok(video) => video.url()?,
				Err(err) if Self::is_missing(&err) => None,
				Err(err) => return Err(err),
			};
			SocialPostState::Published { url }.xok()
		})
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<SocialPostEntry>> {
		let this = self.clone();
		Box::pin(async move {
			let page = this.api.videos(page).await?;
			Paged {
				items: page
					.videos
					.into_iter()
					.map(Video::entry)
					.collect::<Result<Vec<_>>>()?,
				next: page
					.has_more
					.then(|| PageCursor::new(page.cursor.to_string())),
			}
			.xok()
		})
	}
}
