//! [`XSocial`], an account's posts on the `social` contract.
use crate::api::*;
use crate::prelude::*;
use crate::types::*;
use crate::weighed_text::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::borrow::Cow;

#[derive(Debug, Clone)]
pub(crate) struct XSocial {
	pub api: XApi,
	/// The most characters of a post, as X counts them.
	pub longest_text: usize,
}

impl XSocial {
	/// "A Post may include up to 20 photos"
	/// ([Create Post](https://docs.x.com/x-api/posts/create-post)).
	const MOST_IMAGES: usize = 20;
	/// The most characters of an image's alt text
	/// ([Create Media Metadata](https://docs.x.com/x-api/media/create-media-metadata)).
	const LONGEST_ALT: usize = 1_000;

	pub fn refused(
		reason: SocialRefusal,
		message: impl Into<SmolStr>,
	) -> BevyError {
		SocialRefused {
			reason,
			message: message.into(),
		}
		.into()
	}

	/// X's refusal as what it refused, `invalid` being what it takes no other
	/// of, any other error as it is.
	fn explain(err: BevyError, invalid: Option<SocialRefusal>) -> BevyError {
		let Some(ApiError { failure, .. }) = err.downcast_ref::<ApiError>()
		else {
			return err;
		};
		let reason = match failure.kind {
			ApiFailureKind::Invalid => invalid.unwrap_or_else(|| {
				SocialRefusal::Unknown(failure.code.clone())
			}),
			ApiFailureKind::Forbidden | ApiFailureKind::MissingScope => {
				SocialRefusal::NotAllowed
			}
			ApiFailureKind::QuotaSpent => SocialRefusal::Quota,
			_ => return err,
		};
		Self::refused(reason, failure.message.as_str())
	}

	/// What each file of `post` is uploaded as.
	///
	/// # Errors
	/// Errors for a file of a type X does not list, by its name.
	fn uploads(
		post: &SocialPost,
	) -> Result<Vec<(&Blob, UploadKind, Option<&str>)>> {
		let files = post.files();
		let is_alone = files.len() == 1;
		files
			.into_iter()
			.map(|(blob, alt_text)| {
				let path = blob.path().as_str();
				let (kind, expected) = match post.embed {
					Some(SocialEmbed::Video(_)) => {
						(UploadKind::video(path), "an MP4, MOV, WebM or TS")
					}
					_ => (
						UploadKind::image(path, is_alone),
						"a JPEG, PNG, WEBP or GIF",
					),
				};
				match kind {
					Some(kind) => (blob, kind, alt_text).xok(),
					None => Err(Self::refused(
						SocialRefusal::Media,
						format!("`{path}` is not {expected}, by its name"),
					)),
				}
			})
			.collect()
	}
}

/// A page of the posts of one user, whose id it keeps, since asking for it
/// again is billed.
struct PageOf {
	user_id: SmolStr,
	token: SmolStr,
}

impl PageOf {
	fn read(cursor: &PageCursor) -> Result<Self> {
		match cursor.as_str().split_once(':') {
			Some((user_id, token)) => Self {
				user_id: user_id.into(),
				token: token.into(),
			}
			.xok(),
			None => bevybail!("`{}` is no page of X's", cursor.as_str()),
		}
	}

	fn cursor(&self) -> PageCursor {
		PageCursor::new(format!("{}:{}", self.user_id, self.token))
	}
}

impl ProductProvider for XSocial {
	fn id(&self) -> &'static str { XPosts::ID }
	fn describe(&self) -> String { "x account".into() }
}

impl SocialProvider for XSocial {
	fn lacks(&self, ability: SocialAbility) -> Option<&'static str> {
		match ability {
			SocialAbility::Schedule => Some(
				"X's API v2 publishes a post as it is made, and takes no time",
			),
			SocialAbility::TextAlone
			| SocialAbility::Link
			| SocialAbility::Images
			| SocialAbility::PrivateImages
			| SocialAbility::Video
			| SocialAbility::Remove => None,
		}
	}

	fn text_limit(&self) -> TextLimit {
		TextLimit {
			chars: self.longest_text,
			..TextLimit::UNLIMITED
		}
	}

	fn counted<'a>(&self, post: &'a SocialPost) -> Cow<'a, str> {
		"-".repeat(WeighedText::weigh(&post.text_with_link()))
			.into()
	}

	fn check(&self, post: &SocialPost, _: PublishTime) -> Result {
		// "Title for the media, rendered on the Post card for video"
		// (https://docs.x.com/x-api/posts/create-post)
		if post.title.is_some()
			&& !matches!(post.embed, Some(SocialEmbed::Video(_)))
		{
			return Err(Self::refused(
				SocialRefusal::NotAllowed,
				"X shows a title on a video alone",
			));
		}
		let uploads = Self::uploads(post)?;
		if uploads.len() > Self::MOST_IMAGES {
			return Err(Self::refused(
				SocialRefusal::Media,
				format!(
					"{} images, and a post holds at most {}",
					uploads.len(),
					Self::MOST_IMAGES
				),
			));
		}
		for (blob, _, alt_text) in uploads {
			if alt_text
				.is_some_and(|text| text.chars().count() > Self::LONGEST_ALT)
			{
				return Err(Self::refused(
					SocialRefusal::Media,
					format!(
						"the alt text of `{}` is over {} characters",
						blob.path(),
						Self::LONGEST_ALT
					),
				));
			}
		}
		OK
	}

	fn prepare(
		&self,
		post: SocialPost,
		time: PublishTime,
	) -> Reply<PreparedSocialPost> {
		let this = self.clone();
		Box::pin(async move {
			let mut upload_ids = Vec::new();
			for (blob, kind, alt_text) in Self::uploads(&post)? {
				let id = this.api.upload(blob, kind, alt_text).await.map_err(
					|err| Self::explain(err, Some(SocialRefusal::Media)),
				)?;
				upload_ids.push(id);
			}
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
		token: CallToken,
	) -> Reply<SocialReceipt> {
		let this = self.clone();
		Box::pin(async move {
			let PreparedSocialPost {
				post, upload_ids, ..
			} = prepared;
			if upload_ids.len() != post.files().len() {
				bevybail!("a post with files is published once it is prepared");
			}
			let new = NewPost {
				text: post.text_with_link().into_owned(),
				media: (!upload_ids.is_empty()).then_some(NewPostMedia {
					media_ids: upload_ids,
					title: post.title,
				}),
			};
			this.api
				.publish(&new, token.vendor_key())
				.await
				.map_err(|err| Self::explain(err, None))?
				.receipt()
		})
	}

	fn status(&self, id: SocialPostId) -> Reply<SocialPostState> {
		let this = self.clone();
		Box::pin(async move { this.api.post(&id).await?.state() })
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<SocialPostEntry>> {
		let this = self.clone();
		Box::pin(async move {
			let page = page.as_ref().map(PageOf::read).transpose()?;
			let (user_id, token) = match page {
				Some(PageOf { user_id, token }) => (user_id, Some(token)),
				None => (this.api.user().await?.id, None),
			};
			let PostPage { data, meta } =
				this.api.posts(&user_id, token.as_deref()).await?;
			Paged {
				items: data
					.into_iter()
					.map(XPost::entry)
					.collect::<Result<Vec<_>>>()?,
				next: meta
					.next_token
					.map(|token| PageOf { user_id, token }.cursor()),
			}
			.xok()
		})
	}

	fn remove(&self, id: SocialPostId) -> Reply {
		let this = self.clone();
		Box::pin(async move { this.api.remove(&id).await })
	}
}
