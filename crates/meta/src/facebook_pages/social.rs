//! [`FacebookSocial`], a Page's posts on the `social` contract.
use super::types::*;
use super::video::*;
use crate::graph::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The posts of the Page whose token is held, which `/me` is
/// ([Overview](https://developers.facebook.com/docs/graph-api/overview#me)).
#[derive(Clone)]
pub(super) struct FacebookSocial {
	pub graph: ApiClient,
	pub videos: FacebookVideos,
}

impl FacebookSocial {
	/// Where a post shows whose answer was lost.
	pub const LOOK: &'static str =
		"look on the Page and among its scheduled posts";
	/// Posts on a page of a listing, of the 100 the reference allows.
	const PAGE: &'static str = "25";
	/// The largest photo
	/// ([Page photos](https://developers.facebook.com/docs/graph-api/reference/page/photos/#photo-specifications)).
	const LARGEST_PHOTO: usize = 10 * 1024 * 1024;
	/// When a scheduled post may go out, by the guide
	/// ([Posts](https://developers.facebook.com/documentation/pages-api/posts)).
	/// The reference of the feed allows 75 days and that of videos six months,
	/// and what all three allow is held to.
	const SOONEST: Duration = Duration::from_secs(10 * 60);
	const LATEST: Duration = Duration::from_secs(30 * 24 * 60 * 60);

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

	/// Facebook's refusal of a post as what it refused, any other error as it
	/// is.
	pub fn explain(err: BevyError) -> BevyError {
		let Some(ApiError { failure, .. }) = err.downcast_ref::<ApiError>()
		else {
			return err;
		};
		let code = failure.code.split('/').next().unwrap_or_default();
		let reason = match (failure.kind, code) {
			(ApiFailureKind::Conflict, _) => SocialRefusal::Duplicate,
			(ApiFailureKind::Forbidden, _) => SocialRefusal::NotAllowed,
			// a photo, then the errors of an uploaded video
			(_, "324" | "382" | "389" | "6000" | "6001") => {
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

	/// A `POST` of `form` to `path`.
	pub fn form(path: &str, form: &Multipart) -> Request {
		let (content_type, body) = form.encode_form();
		Request::post(path)
			.with_header_raw("content-type", &content_type)
			.with_body(body)
	}

	/// Whether an id is a video's, those of a post being the Page's id and its
	/// own.
	fn is_video(id: &SocialPostId) -> bool { !id.as_str().contains('_') }

	/// Upload a photo unpublished, which Facebook deletes in a day unless a
	/// post holds it.
	async fn upload_photo(
		&self,
		image: &SocialImage,
		time: PublishTime,
	) -> Result<SmolStr> {
		let photo = image.blob.get_media().await?;
		let found = photo.bytes().len();
		if found > Self::LARGEST_PHOTO {
			return Err(Self::refused(
				SocialRefusal::Media,
				format!(
					"`{}` is {found} bytes, and a photo is at most {}",
					image.blob.path(),
					Self::LARGEST_PHOTO
				),
			));
		}
		let mut form = Multipart::default()
			.with_part(
				MultipartPart::new(photo)
					.with_name("source")
					.with_filename("photo"),
			)
			.with_part(MultipartPart::field("published", "false"))
			.with_part(MultipartPart::field(
				"alt_text_custom",
				&image.alt_text,
			));
		if let PublishTime::At(_) = time {
			form.push(MultipartPart::field("temporary", "true"));
		}
		self.graph
			.send("upload photo", Self::form("me/photos", &form), Resend::Safe)
			.await
			.map_err(Self::explain)?
			.json::<Made>()?
			.id
			.xok()
	}

	/// Publish what is not a video, answering the post's id.
	async fn publish_post(
		&self,
		prepared: PreparedSocialPost,
	) -> Result<SmolStr> {
		let PreparedSocialPost {
			post,
			time,
			upload_ids,
		} = prepared;
		let has_photos = !upload_ids.is_empty();
		let new = NewFeedPost {
			message: post.text,
			link: match post.embed {
				Some(SocialEmbed::Link(url)) => Some(url.to_string()),
				_ => None,
			},
			attached_media: upload_ids
				.into_iter()
				.map(|media_fbid| AttachedMedia { media_fbid })
				.collect(),
			..default()
		};
		let new = match time {
			PublishTime::Now => new,
			PublishTime::At(at) => NewFeedPost {
				published: Some(false),
				scheduled_publish_time: Some(at.secs()),
				unpublished_content_type: has_photos.then_some("SCHEDULED"),
				..new
			},
		};
		self.graph
			.send(
				"publish post",
				Request::post("me/feed").with_json_body(&new)?,
				Resend::Once { look: Self::LOOK },
			)
			.await
			.map_err(Self::explain)?
			.json::<Made>()?
			.id
			.xok()
	}

	async fn read<T: DeserializeOwned>(
		&self,
		action: &'static str,
		path: impl Into<Url>,
		fields: &str,
	) -> Result<T> {
		self.graph
			.send(
				action,
				Request::get(path).with_param("fields", fields),
				Resend::Safe,
			)
			.await?
			.json::<T>()
	}
}

impl ProductProvider for FacebookSocial {
	fn id(&self) -> &'static str { "facebook_pages" }
	fn describe(&self) -> String { "facebook page".into() }
}

impl SocialProvider for FacebookSocial {
	fn lacks(&self, ability: SocialAbility) -> Option<&'static str> {
		match ability {
			SocialAbility::Remove => Some(
				"Meta's reference lets only select developers delete a post by \
				 its API, whatever its guide shows: remove it in Meta Business \
				 Suite",
			),
			_ => None,
		}
	}

	/// No page of Meta's names one, so a post too long is refused by Facebook.
	fn text_limit(&self) -> TextLimit { TextLimit::UNLIMITED }

	fn check(&self, post: &SocialPost, time: PublishTime) -> Result {
		// 1. a title is a video's
		if post.title.is_some()
			&& !matches!(post.embed, Some(SocialEmbed::Video(_)))
		{
			return Err(Self::refused(
				SocialRefusal::NotAllowed,
				"a Page shows the title of a video alone",
			));
		}
		// 2. what each file is, one of an unknown type being Facebook's to judge
		let wrong = match &post.embed {
			Some(SocialEmbed::Images(images)) => images
				.iter()
				.map(|image| &image.blob)
				.find(|blob| {
					!matches!(
						MediaType::from_path(blob.path().as_str()),
						MediaType::Jpeg
							| MediaType::Png | MediaType::Gif
							| MediaType::Bmp | MediaType::Tiff
					)
				})
				.map(|blob| (blob, "a JPEG, PNG, GIF, BMP or TIFF")),
			Some(SocialEmbed::Video(blob)) => {
				let media = MediaType::from_path(blob.path().as_str());
				let is_other = !media.is_video() && media != MediaType::Bytes;
				is_other.then_some((blob, "a video"))
			}
			Some(SocialEmbed::Link(_)) | None => None,
		};
		if let Some((blob, expected)) = wrong {
			return Err(Self::refused(
				SocialRefusal::Media,
				format!("`{}` is not {expected}", blob.path()),
			));
		}
		// 3. when it goes out
		if let PublishTime::At(at) = time {
			let now = Timestamp::now();
			if at < now + Self::SOONEST || at > now + Self::LATEST {
				return Err(Self::refused(
					SocialRefusal::NotAllowed,
					"a post is scheduled from 10 minutes to 30 days ahead",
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
			let upload_ids = match &post.embed {
				Some(SocialEmbed::Images(images)) => {
					let mut ids = Vec::new();
					for image in images {
						ids.push(this.upload_photo(image, time).await?);
					}
					ids
				}
				Some(SocialEmbed::Video(blob)) => {
					this.videos.upload(blob).await?.into_ids()
				}
				Some(SocialEmbed::Link(_)) | None => Vec::new(),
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
		_token: CallToken,
	) -> Reply<SocialReceipt> {
		let this = self.clone();
		Box::pin(async move {
			let time = prepared.time;
			let (id, state) = match prepared.post.embed {
				Some(SocialEmbed::Video(_)) => {
					let upload = VideoUpload::from_ids(&prepared.upload_ids)?;
					let id = this
						.videos
						.publish(upload, &prepared.post, time)
						.await?;
					(id, SocialPostState::Processing)
				}
				_ => {
					let id = this.publish_post(prepared).await?;
					// its permalink, by the guide's "Page Post URLs"
					let url =
						Url::parse(format!("https://www.facebook.com/{id}"))?;
					(id, SocialPostState::Published { url: Some(url) })
				}
			};
			SocialReceipt {
				id: SocialPostId::parse(&id)?,
				state: match time {
					PublishTime::Now => state,
					PublishTime::At(at) => SocialPostState::Scheduled(at),
				},
			}
			.xok()
		})
	}

	/// A video's upload is given up, and a photo's lapses by itself.
	fn discard(&self, prepared: PreparedSocialPost) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			match prepared.post.embed {
				Some(SocialEmbed::Video(_)) => {
					let upload = VideoUpload::from_ids(&prepared.upload_ids)?;
					this.videos.cancel(upload).await
				}
				_ => OK,
			}
		})
	}

	fn status(&self, id: SocialPostId) -> Reply<SocialPostState> {
		let this = self.clone();
		Box::pin(async move {
			let path = Url::default().push(id.as_str());
			match Self::is_video(&id) {
				true => this
					.read::<VideoNode>("get video", path, VideoNode::FIELDS)
					.await?
					.state(),
				false => this
					.read::<PagePostStatus>(
						"get post",
						path,
						PagePostStatus::FIELDS,
					)
					.await?
					.state(),
			}
			.xok()
		})
	}

	/// By `published_posts`, a Page's feed holding those that wait too, and
	/// what visitors wrote
	/// ([Published posts](https://developers.facebook.com/docs/graph-api/reference/page/published_posts/)).
	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<SocialPostEntry>> {
		let this = self.clone();
		Box::pin(async move {
			let mut path = Url::coerce("me/published_posts")
				.with_param("limit", Self::PAGE);
			if let Some(page) = page {
				path = path.with_param("after", page.as_str());
			}
			this.read::<GraphPage<PagePost>>(
				"list posts",
				path,
				PagePost::FIELDS,
			)
			.await?
			.paged(PagePost::entry)
		})
	}
}
