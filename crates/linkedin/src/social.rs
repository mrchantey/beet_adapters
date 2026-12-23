//! [`LinkedInSocial`], the posts of a page or a person on the `social`
//! contract.
use crate::client::*;
use crate::media::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The posts of one author, by the
/// [Posts API](https://learn.microsoft.com/en-us/linkedin/marketing/community-management/shares/posts-api).
#[derive(Clone)]
pub(crate) struct LinkedInSocial {
	client: LinkedInClient,
	author: LinkedInAuthor,
}

/// Whose posts they are.
#[derive(Clone)]
pub(crate) enum LinkedInAuthor {
	/// The organization of this id.
	Page(SmolStr),
	/// Whoever is signed in.
	Member,
}

impl LinkedInSocial {
	/// The most characters of a text, "The maximum length of the text of a UGC
	/// Post is 3000 characters"
	/// ([UGC posts](https://learn.microsoft.com/en-us/linkedin/marketing/community-management/shares/ugc-post-api)),
	/// which the page of what replaced it does not repeat.
	const LONGEST_TEXT: usize = 3_000;
	/// The most characters of a link's title, "less than 400"
	/// ([Article](https://learn.microsoft.com/en-us/linkedin/marketing/integrations/ads/advertising-targeting/version/article-ads-integrations)).
	const LONGEST_TITLE: usize = 399;
	/// The most images of a post and characters of the text of each
	/// ([MultiImage](https://learn.microsoft.com/en-us/linkedin/marketing/community-management/shares/multiimage-post-api#multiimage)).
	const MOST_IMAGES: usize = 20;
	const LONGEST_ALT: usize = 4_086;
	/// Said of a person's own posts, `r_member_social` being "a closed
	/// permission"
	/// ([Overview](https://learn.microsoft.com/en-us/linkedin/marketing/community-management/community-management-overview#frequently-asked-questions)).
	const UNREAD: &'static str = "LinkedIn lets no new app read the posts of a \
		person, only write them: look at the profile on LinkedIn";

	pub fn new(client: LinkedInClient, author: LinkedInAuthor) -> Self {
		Self { client, author }
	}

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

	/// LinkedIn's refusal of a post as what it refused, any other error as it
	/// is.
	fn explain(err: BevyError) -> BevyError {
		let Some(ApiError { failure, .. }) = err.downcast_ref::<ApiError>()
		else {
			return err;
		};
		let reason = match failure.kind {
			// the other conflict is LinkedIn's own, "retry the request"
			ApiFailureKind::Conflict if failure.status == 422 => {
				SocialRefusal::Duplicate
			}
			ApiFailureKind::QuotaSpent => SocialRefusal::Quota,
			ApiFailureKind::Forbidden | ApiFailureKind::MissingScope => {
				SocialRefusal::NotAllowed
			}
			ApiFailureKind::Invalid => {
				SocialRefusal::Unknown(failure.code.clone())
			}
			_ => return err,
		};
		Self::refused(reason, failure.message.as_str())
	}

	/// The id of the author, a person's asked each time since another may have
	/// signed in.
	async fn author(&self) -> Result<SmolStr> {
		match &self.author {
			LinkedInAuthor::Page(id) => {
				SmolStr::from(format!("urn:li:organization:{id}")).xok()
			}
			LinkedInAuthor::Member => self.client.member_urn().await,
		}
	}

	/// Where a post shows whose answer was lost.
	fn look(&self) -> &'static str {
		match self.author {
			LinkedInAuthor::Page(_) => "look among the page's posts",
			LinkedInAuthor::Member => "look at the profile on LinkedIn",
		}
	}

	/// What a link is called where a post does not say, LinkedIn asking for a
	/// title and reading none from the page: its address.
	fn link_title(url: &Url) -> SmolStr {
		let url = url.to_string();
		url.split_once("://")
			.map(|(_, address)| address)
			.unwrap_or(&url)
			.trim_end_matches('/')
			.chars()
			.take(Self::LONGEST_TITLE)
			.collect::<String>()
			.into()
	}

	/// What `post` holds, its files being those of `ids`.
	fn content(
		post: &SocialPost,
		ids: Vec<SmolStr>,
	) -> Result<Option<NewContent>> {
		let title = post.title.clone();
		match &post.embed {
			None => None,
			Some(SocialEmbed::Link(url)) => NewContent::Article {
				source: url.to_string(),
				title: title.unwrap_or_else(|| Self::link_title(url)),
			}
			.xsome(),
			Some(SocialEmbed::Images(images)) if images.len() == ids.len() => {
				let mut images = images
					.iter()
					.zip(ids)
					.map(|(image, id)| NewMedia {
						id,
						title: None,
						alt_text: Some(image.alt_text.clone()),
					})
					.collect::<Vec<_>>();
				// two are the fewest of an album
				match images.len() {
					1 => images.pop().map(NewContent::Media),
					_ => NewContent::MultiImage { images }.xsome(),
				}
			}
			Some(SocialEmbed::Video(_)) if ids.len() == 1 => {
				ids.into_iter().next().map(|id| {
					NewContent::Media(NewMedia {
						id,
						title,
						alt_text: None,
					})
				})
			}
			Some(SocialEmbed::Images(_) | SocialEmbed::Video(_)) => {
				bevybail!("a post with files is published once it is prepared")
			}
		}
		.xok()
	}

	/// Refuse a file whose name says it is of a type LinkedIn does not take,
	/// one that says nothing being LinkedIn's to judge.
	fn check_type(blob: &Blob, types: &[MediaType], expected: &str) -> Result {
		let media = MediaType::from_path(blob.path().as_str());
		match media == MediaType::Bytes || types.contains(&media) {
			true => OK,
			false => Err(Self::refused(
				SocialRefusal::Media,
				format!("`{}` is not {expected}", blob.path()),
			)),
		}
	}
}

impl ProductProvider for LinkedInSocial {
	fn id(&self) -> &'static str { LinkedInAccount::VENDOR }
	fn describe(&self) -> String {
		match &self.author {
			LinkedInAuthor::Page(id) => format!("linkedin page {id}"),
			LinkedInAuthor::Member => "linkedin profile".into(),
		}
	}
}

impl SocialProvider for LinkedInSocial {
	fn lacks(&self, ability: SocialAbility) -> Option<&'static str> {
		match ability {
			SocialAbility::Schedule => Some(
				"LinkedIn's api publishes a post as it is made: `PUBLISHED` is \
				 the only state one may be given, and no time is taken",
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
		// 1. a title, of a link or a video
		if let Some(title) = &post.title {
			let shows_title = matches!(
				post.embed,
				Some(SocialEmbed::Link(_) | SocialEmbed::Video(_))
			);
			let found = title.chars().count();
			if !shows_title || found > Self::LONGEST_TITLE {
				let message = match shows_title {
					true => format!(
						"the title is {found} characters and at most {}",
						Self::LONGEST_TITLE
					),
					false => "LinkedIn shows the title of a link or a video \
						alone"
						.into(),
				};
				return Err(Self::refused(SocialRefusal::NotAllowed, message));
			}
		}
		// 2. what each file is
		match &post.embed {
			Some(SocialEmbed::Images(images)) => {
				if images.len() > Self::MOST_IMAGES {
					return Err(Self::refused(
						SocialRefusal::Media,
						format!(
							"{} images, and a post holds at most {}",
							images.len(),
							Self::MOST_IMAGES
						),
					));
				}
				for image in images {
					Self::check_type(
						&image.blob,
						&[MediaType::Jpeg, MediaType::Png, MediaType::Gif],
						"a JPEG, PNG or GIF",
					)?;
					if image.alt_text.chars().count() > Self::LONGEST_ALT {
						return Err(Self::refused(
							SocialRefusal::Media,
							format!(
								"the alt text of `{}` is over {} characters",
								image.blob.path(),
								Self::LONGEST_ALT
							),
						));
					}
				}
				OK
			}
			Some(SocialEmbed::Video(blob)) => {
				Self::check_type(blob, &[MediaType::Mp4], "an MP4")
			}
			Some(SocialEmbed::Link(_)) | None => OK,
		}
	}

	fn prepare(
		&self,
		post: SocialPost,
		time: PublishTime,
	) -> Reply<PreparedSocialPost> {
		let this = self.clone();
		Box::pin(async move {
			let media = LinkedInMedia {
				client: this.client.clone(),
			};
			let mut upload_ids = Vec::new();
			match &post.embed {
				Some(SocialEmbed::Images(images)) => {
					let owner = this.author().await?;
					for image in images {
						let id = media.image(&owner, image).await;
						upload_ids.push(id.map_err(Self::explain)?);
					}
				}
				Some(SocialEmbed::Video(blob)) => {
					let owner = this.author().await?;
					let id = media.video(&owner, blob).await;
					upload_ids.push(id.map_err(Self::explain)?);
				}
				Some(SocialEmbed::Link(_)) | None => {}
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
		_token: CallToken,
	) -> Reply<SocialReceipt> {
		let this = self.clone();
		Box::pin(async move {
			let PreparedSocialPost {
				post, upload_ids, ..
			} = prepared;
			let content = Self::content(&post, upload_ids)?;
			let new = NewPost::new(this.author().await?, &post.text, content);
			let id = this
				.client
				.publish(&new, this.look())
				.await
				.map_err(Self::explain)?;
			SocialReceipt {
				id: SocialPostId::parse(&id)?,
				state: SocialPostState::Published {
					url: Some(LinkedInPost::url(&id)?),
				},
			}
			.xok()
		})
	}

	fn status(&self, id: SocialPostId) -> Reply<SocialPostState> {
		let this = self.clone();
		Box::pin(async move {
			match this.author {
				LinkedInAuthor::Page(_) => this.client.post(&id).await?.state(),
				LinkedInAuthor::Member => {
					SocialPostState::Unknown(Self::UNREAD.into()).xok()
				}
			}
		})
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<SocialPostEntry>> {
		let this = self.clone();
		Box::pin(async move {
			match this.author {
				LinkedInAuthor::Page(_) => {
					let author = this.author().await?;
					this.client.posts(&author, page).await?.paged()
				}
				LinkedInAuthor::Member => bevybail!("{}", Self::UNREAD),
			}
		})
	}

	fn remove(&self, id: SocialPostId) -> Reply {
		let this = self.clone();
		Box::pin(async move { this.client.remove(&id).await })
	}
}
