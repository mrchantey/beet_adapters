//! [`PinterestSocial`], the pins of one board on the `social` contract.
use crate::prelude::*;
use crate::types::*;
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The pins the account made on one board, by the guide to
/// [boards and Pins](https://developers.pinterest.com/docs/work-with-organic-content-and-users/create-boards-and-pins/).
#[derive(Clone)]
pub(crate) struct PinterestSocial {
	pub client: PinterestClient,
	pub board: SmolStr,
}

impl PinterestSocial {
	/// The most pictures of a pin
	/// ([Create Pin](https://developers.pinterest.com/docs/api/v5/pins-create/)).
	const MOST_IMAGES: usize = 5;
	/// The files a video may be
	/// ([Creating video Pins](https://developers.pinterest.com/docs/work-with-organic-content-and-users/create-boards-and-pins/)).
	const VIDEOS: [&'static str; 3] = ["mp4", "mov", "m4v"];
	/// How long a video may take to be processed, no page saying how long one
	/// does.
	const PATIENCE: Duration = Duration::from_secs(10 * 60);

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

	/// Pinterest's refusal of a pin as what it refused, any other error as it
	/// is.
	fn explain(err: BevyError) -> BevyError {
		let Some(ApiError { failure, .. }) = err.downcast_ref::<ApiError>()
		else {
			return err;
		};
		let reason = match failure.kind {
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

	/// The type of a picture as a pin takes it, by its name.
	fn picture_type(blob: &Blob) -> Result<&'static str> {
		match MediaType::from_path(blob.path().as_str()) {
			MediaType::Jpeg => "image/jpeg".xok(),
			MediaType::Png => "image/png".xok(),
			_ => Err(Self::refused(
				SocialRefusal::Media,
				format!("`{}` is no JPEG or PNG by its name", blob.path()),
			)),
		}
	}

	fn check_video(blob: &Blob) -> Result {
		let path = blob.path().as_str();
		let is_taken = path.rsplit_once('.').is_some_and(|(_, extension)| {
			Self::VIDEOS
				.iter()
				.any(|taken| extension.eq_ignore_ascii_case(taken))
		});
		match is_taken {
			true => OK,
			false => Err(Self::refused(
				SocialRefusal::Media,
				format!("`{path}` is no MP4, MOV or M4V by its name"),
			)),
		}
	}

	/// The words for the pictures of a pin, which takes them for all of its
	/// pictures together.
	fn alt_text(images: &[SocialImage]) -> String {
		images
			.iter()
			.map(|image| image.alt_text.trim())
			.collect::<Vec<_>>()
			.join("\n")
	}

	async fn bytes(blob: &Blob) -> Result<MediaBytes> {
		let bytes = blob.get().await?;
		match bytes.is_empty() {
			true => Err(Self::refused(
				SocialRefusal::Media,
				format!("`{}` is empty", blob.path()),
			)),
			false => MediaBytes::new_octet(bytes).xok(),
		}
	}

	async fn picture(image: &SocialImage) -> Result<ImageData> {
		ImageData {
			content_type: Self::picture_type(&image.blob)?,
			data: BASE64_STANDARD
				.encode(Self::bytes(&image.blob).await?.bytes()),
		}
		.xok()
	}

	/// Refuse a board that is not there, and one whose pins nobody else sees.
	async fn check_board(&self) -> Result {
		let message = match self.client.board(&self.board).await? {
			Some(board) if board.is_public() => return OK,
			Some(board) => format!(
				"the board `{}` is `{}`, and a post is for one anybody may see",
				board.name, board.privacy
			),
			None => format!(
				"the account has no board `{}`: see `pinterest/boards`",
				self.board
			),
		};
		Err(Self::refused(SocialRefusal::NotAllowed, message))
	}

	// ---- a video ----

	/// Upload a video, answering its id once a pin may show it.
	async fn upload(&self, blob: &Blob) -> Result<SmolStr> {
		const ACTION: &str = "upload video";
		let video = Self::bytes(blob).await?;
		// 1. where it goes, nobody seeing it before a pin does
		let request = Request::post("media")
			.with_json_body(&serde_json::json!({ "media_type": "video" }))?;
		let WireUpload {
			media_id,
			upload_url,
			upload_parameters,
		} = self
			.client
			.writes
			.send(ACTION, request, Resend::Safe)
			.await?
			.json()?;
		// 2. its bytes, the storage reading nothing after the file
		let form = upload_parameters
			.iter()
			.fold(Multipart::default(), |form, (name, value)| {
				form.with_part(MultipartPart::field(name.as_str(), value))
			})
			.with_part(
				MultipartPart::new(video)
					.with_name("file")
					.with_filename("video"),
			);
		let (content_type, body) = form.encode_form();
		let request = Request::post(Url::parse_absolute(&upload_url)?)
			.with_header_raw("content-type", &content_type)
			.with_body(body);
		self.client
			.uploads
			.send(ACTION, request, Resend::Safe)
			.await?;
		// 3. processed
		self.ready(&media_id).await?;
		media_id.xok()
	}

	async fn ready(&self, media: &SmolStr) -> Result {
		const LONGEST_PAUSE: Duration = Duration::from_secs(30);
		let mut waited = Duration::ZERO;
		let mut pause = Duration::from_secs(1);
		loop {
			let path = Url::coerce("media").push(media.as_str());
			let WireMedia { status } =
				self.client.read("get video", path).await?;
			match status {
				MediaStatus::Succeeded => return OK,
				MediaStatus::Failed => {
					return Err(Self::refused(
						SocialRefusal::Media,
						"Pinterest could not process the video, and does not \
						 say why",
					));
				}
				MediaStatus::Registered | MediaStatus::Processing
					if waited >= Self::PATIENCE =>
				{
					bevybail!(
						"Pinterest is still processing the video after {:?}",
						Self::PATIENCE
					)
				}
				MediaStatus::Registered | MediaStatus::Processing => {}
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

	// ---- a pin ----

	/// `post` as Pinterest is sent it, its video being that of `ids`.
	async fn pin(&self, post: SocialPost, ids: &[SmolStr]) -> Result<NewPin> {
		let said = |text: String| Some(text).filter(|text| !text.is_empty());
		let (media_source, alt_text) = match (&post.embed, ids) {
			(Some(SocialEmbed::Images(images)), _) => {
				let mut items = Vec::with_capacity(images.len());
				for image in images {
					items.push(Self::picture(image).await?);
				}
				// two are the fewest of several
				let source = match items.len() {
					1 => MediaSource::ImageBase64(items.remove(0)),
					_ => MediaSource::MultipleImageBase64 { items },
				};
				(source, Some(Self::alt_text(images)))
			}
			(Some(SocialEmbed::Video(_)), [media_id]) => (
				MediaSource::VideoId {
					media_id: media_id.clone(),
					cover_image_key_frame_time: 0,
				},
				None,
			),
			(Some(SocialEmbed::Video(_)), _) => {
				bevybail!("a video is published once it is prepared")
			}
			(Some(SocialEmbed::Link(_)) | None, _) => {
				bevybail!("a pin shows a picture or a video")
			}
		};
		NewPin {
			board_id: self.board.clone(),
			board_section_id: None,
			title: post.title.map(String::from),
			description: said(post.text),
			alt_text,
			link: None,
			ai_disclosures: self.client.disclosures(),
			media_source,
		}
		.xok()
	}
}

impl ProductProvider for PinterestSocial {
	fn id(&self) -> &'static str { Pinterest::ID }
	fn describe(&self) -> String { format!("pinterest board {}", self.board) }
}

impl SocialProvider for PinterestSocial {
	fn lacks(&self, ability: SocialAbility) -> Option<&'static str> {
		match ability {
			SocialAbility::TextAlone => {
				Some("every pin shows a picture or a video")
			}
			SocialAbility::Link => Some(
				"a pin with a link shows a picture too, which \
				 `pinterest/create-pin` takes with it",
			),
			SocialAbility::Schedule => {
				Some("Pinterest's api makes a pin at once and takes no time")
			}
			SocialAbility::Images
			| SocialAbility::PrivateImages
			| SocialAbility::Video
			| SocialAbility::Remove => None,
		}
	}

	fn text_limit(&self) -> TextLimit {
		TextLimit {
			chars: PinterestClient::LONGEST_DESCRIPTION,
			..TextLimit::UNLIMITED
		}
	}

	fn check(&self, post: &SocialPost, _: PublishTime) -> Result {
		// 1. its title
		let title = post.title.as_deref().unwrap_or_default().chars().count();
		if title > PinterestClient::LONGEST_TITLE {
			return Err(Self::refused(
				SocialRefusal::NotAllowed,
				format!(
					"the title is {title} characters and at most {}",
					PinterestClient::LONGEST_TITLE
				),
			));
		}
		match &post.embed {
			// 2. its pictures, and the words for them
			Some(SocialEmbed::Images(images)) => {
				if images.len() > Self::MOST_IMAGES {
					return Err(Self::refused(
						SocialRefusal::Media,
						format!(
							"{} pictures, and a pin shows at most {}",
							images.len(),
							Self::MOST_IMAGES
						),
					));
				}
				for image in images {
					Self::picture_type(&image.blob)?;
				}
				let words = Self::alt_text(images).chars().count();
				match words > PinterestClient::LONGEST_ALT {
					true => Err(Self::refused(
						SocialRefusal::Media,
						format!(
							"the alt text is {words} characters, and a pin \
							 takes {} for all of its pictures",
							PinterestClient::LONGEST_ALT
						),
					)),
					false => OK,
				}
			}
			// 3. its video
			Some(SocialEmbed::Video(blob)) => Self::check_video(blob),
			Some(SocialEmbed::Link(_)) | None => OK,
		}
	}

	/// Pictures are sent with the pin itself, so here they are read alone.
	fn prepare(
		&self,
		post: SocialPost,
		time: PublishTime,
	) -> Reply<PreparedSocialPost> {
		let this = self.clone();
		Box::pin(async move {
			this.check_board().await?;
			let mut upload_ids = Vec::new();
			match &post.embed {
				Some(SocialEmbed::Images(images)) => {
					for image in images {
						Self::bytes(&image.blob).await?;
					}
				}
				Some(SocialEmbed::Video(blob)) => {
					let id = this.upload(blob).await;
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
			let pin = this.pin(prepared.post, &prepared.upload_ids).await?;
			let made = this.client.post(&pin).await.map_err(Self::explain)?;
			SocialReceipt {
				id: SocialPostId::parse(&made.id)?,
				state: SocialPostState::Published { url: None },
			}
			.xok()
		})
	}

	fn status(&self, id: SocialPostId) -> Reply<SocialPostState> {
		let this = self.clone();
		Box::pin(async move {
			let pin = PinterestClient::id(id.as_str())?;
			this.client.get_pin(&pin).await?;
			SocialPostState::Published { url: None }.xok()
		})
	}

	/// Those others put on the board are left out.
	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<SocialPostEntry>> {
		let this = self.clone();
		Box::pin(async move {
			let place = PinPlace::Board(this.board.clone());
			let Paged { items, next } = this.client.pins(&place, page).await?;
			let items = items
				.into_iter()
				.filter(|pin| pin.is_own != Some(false))
				.map(|pin| {
					SocialPostEntry {
						id: SocialPostId::parse(&pin.id)?,
						published_at: pin.created.ok_or_else(|| {
							bevyhow!("pin `{}` says not when", pin.id)
						})?,
						text: pin.description,
						url: None,
					}
					.xok()
				})
				.collect::<Result<Vec<_>>>()?;
			Paged { items, next }.xok()
		})
	}

	fn remove(&self, id: SocialPostId) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let pin = PinterestClient::id(id.as_str())?;
			this.client.remove_pin(&pin).await
		})
	}
}
