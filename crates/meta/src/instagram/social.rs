//! [`InstagramSocial`], an account's posts on the `social` contract.
use super::types::*;
use crate::graph::*;
use crate::inbox::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The posts of the account whose token is held.
///
/// A post is a *container* Instagram makes of files it fetches by their public
/// addresses, which is then published
/// ([Content publishing](https://developers.facebook.com/documentation/instagram-platform/content-publishing)).
#[derive(Clone)]
pub(super) struct InstagramSocial(pub MetaInbox);

impl InstagramSocial {
	/// "Maximum 2200 characters"
	/// ([Media](https://developers.facebook.com/documentation/instagram-platform/instagram-graph-api/reference/ig-user/media#query-string-parameters)).
	const LONGEST: usize = 2_200;
	/// "Alternative text, up to 1000 character" (the same page).
	const LONGEST_ALT: usize = 1_000;
	/// "Carousels are limited to 20 images"
	/// ([Content publishing](https://developers.facebook.com/documentation/instagram-platform/content-publishing#create-a-carousel-container)).
	/// The page of error codes has 10, which then is Instagram's to refuse.
	const MOST_IMAGES: usize = 20;
	/// Posts on a page of a listing.
	const PAGE: &'static str = "25";
	/// How long a container is waited for: "for no more than 5 minutes"
	/// ([Troubleshooting](https://developers.facebook.com/documentation/instagram-platform/content-publishing#container-publishing-status)).
	const PATIENCE: Duration = Duration::from_secs(5 * 60);

	fn graph(&self) -> &ApiClient { self.0.graph() }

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

	/// Instagram's refusal of a post as what it refused, any other error as it
	/// is
	/// ([Error codes](https://developers.facebook.com/documentation/instagram-platform/instagram-graph-api/reference/error-codes)).
	fn explain(err: BevyError) -> BevyError {
		let Some(ApiError { failure, .. }) = err.downcast_ref::<ApiError>()
		else {
			return err;
		};
		let code = failure.code.split('/').next().unwrap_or_default();
		let reason = match (failure.kind, code) {
			(ApiFailureKind::QuotaSpent, _) => SocialRefusal::Quota,
			(ApiFailureKind::Forbidden, _) => SocialRefusal::NotAllowed,
			// its format, an address nothing was found at, its size or its
			// shape
			(_, "352" | "9004" | "36000" | "36001" | "36003") => {
				SocialRefusal::Media
			}
			(ApiFailureKind::Invalid | ApiFailureKind::Unknown, code)
				if !code.is_empty() =>
			{
				SocialRefusal::Unknown(failure.code.clone())
			}
			_ => return err,
		};
		Self::refused(reason, failure.message.as_str())
	}

	/// An edge of the account itself.
	async fn edge(&self, name: &str) -> Result<Url> {
		Url::default()
			.push(self.0.owner().await?.id)
			.push(name)
			.xok()
	}

	// ---- containers ----

	/// The address Instagram fetches `blob` from.
	async fn address(blob: &Blob) -> Result<String> {
		blob.public_url().await?.ok_or_else(|| {
			Self::refused(
				SocialRefusal::Media,
				format!(
					"`{}` is served at no public address, which Instagram \
					 fetches it from",
					blob.path()
				),
			)
		})
	}

	/// A container Instagram is ready to publish. One made twice is seen by
	/// nobody, and lapses in a day.
	async fn make(&self, new: NewContainer) -> Result<SmolStr> {
		let request =
			Request::post(self.edge("media").await?).with_json_body(&new)?;
		let id = self
			.graph()
			.send("make container", request, Resend::Safe)
			.await
			.map_err(Self::explain)?
			.json::<Made>()?
			.id;
		self.ready(&id).await?;
		id.xok()
	}

	/// The containers `post` is of, the last of them the one published.
	async fn containers(&self, post: &SocialPost) -> Result<Vec<SmolStr>> {
		let caption = Some(post.text.clone()).filter(|text| !text.is_empty());
		match &post.embed {
			Some(SocialEmbed::Images(images)) if let [image] = &images[..] => {
				let image = NewContainer {
					image_url: Some(Self::address(&image.blob).await?),
					alt_text: Some(image.alt_text.clone()),
					caption,
					..default()
				};
				vec![self.make(image).await?]
			}
			Some(SocialEmbed::Images(images)) => {
				let mut ids = Vec::with_capacity(images.len() + 1);
				for image in images {
					let image = NewContainer {
						image_url: Some(Self::address(&image.blob).await?),
						alt_text: Some(image.alt_text.clone()),
						is_carousel_item: Some(true),
						..default()
					};
					ids.push(self.make(image).await?);
				}
				let carousel = NewContainer {
					media_type: Some("CAROUSEL"),
					children: Some(ids.join(",")),
					caption,
					..default()
				};
				ids.push(self.make(carousel).await?);
				ids
			}
			Some(SocialEmbed::Video(blob)) => {
				let reel = NewContainer {
					media_type: Some("REELS"),
					video_url: Some(Self::address(blob).await?),
					caption,
					..default()
				};
				vec![self.make(reel).await?]
			}
			Some(SocialEmbed::Link(_)) | None => {
				bevybail!("a post of Instagram's is of images or a video")
			}
		}
		.xok()
	}

	async fn container(&self, id: &str) -> Result<Container> {
		let request = Request::get(Url::default().push(id))
			.with_param("fields", Container::FIELDS);
		self.graph()
			.send("get container", request, Resend::Safe)
			.await?
			.json()
	}

	/// Wait for a container's files to be fetched and processed.
	async fn ready(&self, id: &str) -> Result {
		const LONGEST_PAUSE: Duration = Duration::from_secs(30);
		let mut waited = Duration::ZERO;
		let mut pause = Duration::from_secs(1);
		loop {
			let Container {
				status_code,
				status,
			} = self.container(id).await?;
			match status_code {
				ContainerStatus::Finished | ContainerStatus::Published => {
					return OK;
				}
				ContainerStatus::Error => {
					return Err(Self::refused(
						SocialRefusal::Media,
						format!(
							"Instagram could not process a file: {}",
							status.unwrap_or("it did not say why".into())
						),
					));
				}
				ContainerStatus::Expired => {
					bevybail!("the prepared post lapsed: prepare it again")
				}
				ContainerStatus::InProgress if waited >= Self::PATIENCE => {
					bevybail!(
						"Instagram is still processing the post after {:?}",
						Self::PATIENCE
					)
				}
				ContainerStatus::InProgress => {}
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

	// ---- publishing ----

	/// The media made of `container`, whose caption is `text`. A container says
	/// whether it was published, so one is never published twice and an answer
	/// that was lost is found again.
	async fn publish_container(
		&self,
		container: &str,
		text: &str,
	) -> Result<SmolStr> {
		const LOOK: &str = "look among the account's posts";
		if self.is_published(container).await? {
			return self.newest(text).await?.ok_or_else(|| {
				bevyhow!(
					"the post went out already, and is not listed yet: {LOOK}"
				)
			});
		}
		let request = Request::post(self.edge("media_publish").await?)
			.with_json_body(&serde_json::json!({ "creation_id": container }))?;
		let sent = self
			.graph()
			.send("publish post", request, Resend::Once { look: LOOK })
			.await
			.and_then(|answer| answer.json::<Made>());
		let made = match sent {
			Ok(made) => made,
			Err(err) => {
				let is_unknown =
					err.downcast_ref::<ApiError>().is_some_and(|err| {
						err.failure.kind == ApiFailureKind::OutcomeUnknown
					});
				// neither read failing says more than that it is unknown
				return match is_unknown
					&& self.is_published(container).await.unwrap_or(false)
				{
					true => self.newest(text).await.ok().flatten().ok_or(err),
					false => Err(Self::explain(err)),
				};
			}
		};
		if let Some(issue) = made.config_issue {
			warn!("Instagram published {} incomplete: {issue}", made.id);
		}
		made.id.xok()
	}

	async fn is_published(&self, container: &str) -> Result<bool> {
		(self.container(container).await?.status_code
			== ContainerStatus::Published)
			.xok()
	}

	/// The newest post captioned `text`, `None` where none is yet.
	async fn newest(&self, text: &str) -> Result<Option<SmolStr>> {
		self.media(None)
			.await?
			.items
			.into_iter()
			.find(|media| media.says(text))
			.map(|media| media.id)
			.xok()
	}

	async fn media(&self, page: Option<PageCursor>) -> Result<Paged<Media>> {
		let mut request = Request::get(self.edge("media").await?)
			.with_param("fields", Media::FIELDS)
			.with_param("limit", Self::PAGE);
		if let Some(page) = page {
			request = request.with_param("after", page.as_str());
		}
		self.graph()
			.send("list posts", request, Resend::Safe)
			.await?
			.json::<GraphPage<Media>>()?
			.paged(Ok)
	}
}

impl ProductProvider for InstagramSocial {
	fn id(&self) -> &'static str { Instagram::ID }
	fn describe(&self) -> String { self.0.describe() }
}

impl SocialProvider for InstagramSocial {
	fn lacks(&self, ability: SocialAbility) -> Option<&'static str> {
		match ability {
			SocialAbility::TextAlone => {
				Some("every post is of an image or a video")
			}
			SocialAbility::Link => {
				Some("no post holds a link, one in a caption being plain text")
			}
			SocialAbility::PrivateImages => Some(
				"Instagram fetches each file from a public address: keep it in \
				 a store that serves one",
			),
			SocialAbility::Schedule => Some(
				"no call schedules a post, and a prepared one lapses in a day",
			),
			SocialAbility::Remove => Some(
				"a post is removed by a sign in with Facebook alone: remove it \
				 in Instagram",
			),
			SocialAbility::Images | SocialAbility::Video => None,
		}
	}

	fn text_limit(&self) -> TextLimit {
		TextLimit {
			chars: Self::LONGEST,
			..default()
		}
	}

	fn check(&self, post: &SocialPost, _: PublishTime) -> Result {
		if post.title.is_some() {
			return Err(Self::refused(
				SocialRefusal::NotAllowed,
				"Instagram shows no title",
			));
		}
		let media = |blob: &Blob| MediaType::from_path(blob.path().as_str());
		match &post.embed {
			Some(SocialEmbed::Images(images)) => {
				if images.len() > Self::MOST_IMAGES {
					return Err(Self::refused(
						SocialRefusal::Media,
						format!(
							"a post holds {} images at most, and this has {}",
							Self::MOST_IMAGES,
							images.len()
						),
					));
				}
				for SocialImage { blob, alt_text } in images {
					// one of an unknown type is Instagram's to judge
					if !matches!(
						media(blob),
						MediaType::Jpeg | MediaType::Bytes
					) {
						return Err(Self::refused(
							SocialRefusal::Media,
							format!("`{}` is not a JPEG", blob.path()),
						));
					}
					if alt_text.chars().count() > Self::LONGEST_ALT {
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
			}
			Some(SocialEmbed::Video(blob))
				if !media(blob).is_video()
					&& media(blob) != MediaType::Bytes =>
			{
				return Err(Self::refused(
					SocialRefusal::Media,
					format!("`{}` is not a video", blob.path()),
				));
			}
			_ => {}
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
			PreparedSocialPost {
				upload_ids: this.containers(&post).await?,
				post,
				time,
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
			let Some(container) = prepared.upload_ids.last() else {
				bevybail!("the post was not prepared");
			};
			let id = this
				.publish_container(container, &prepared.post.text)
				.await?;
			SocialReceipt {
				id: SocialPostId::parse(&id)?,
				// its address is told by its status alone
				state: SocialPostState::Published { url: None },
			}
			.xok()
		})
	}

	fn status(&self, id: SocialPostId) -> Reply<SocialPostState> {
		#[derive(Deserialize)]
		struct Published {
			permalink: Option<Url>,
		}
		let this = self.clone();
		Box::pin(async move {
			let request = Request::get(Url::default().push(id.as_str()))
				.with_param("fields", "permalink");
			let media = this
				.graph()
				.send("get post", request, Resend::Safe)
				.await?
				.json::<Published>()?;
			SocialPostState::Published {
				url: media.permalink,
			}
			.xok()
		})
	}

	/// No page says they come the newest first, as they do. Stories are not
	/// among them
	/// ([Media](https://developers.facebook.com/documentation/instagram-platform/instagram-graph-api/reference/ig-user/media#reading)).
	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<SocialPostEntry>> {
		let this = self.clone();
		Box::pin(async move {
			let Paged { items, next } = this.media(page).await?;
			Paged {
				items: items
					.into_iter()
					.map(Media::entry)
					.collect::<Result<Vec<_>>>()?,
				next,
			}
			.xok()
		})
	}
}
