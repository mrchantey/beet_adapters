//! [`GoogleSlidesApi`], every request the adapter makes.
use super::draft::*;
use super::product::*;
use super::types::*;
use super::verbs::*;
use super::write::*;
use crate::editor::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// The presentations one person reaches.
#[derive(Clone, Component)]
pub(super) struct GoogleSlidesApi {
	/// `slides.googleapis.com`, held to what one person may read.
	pub read: ApiClient,
	/// The same, held to what one person may write.
	pub write: ApiClient,
	/// The same, held to how many pictures of slides one person may ask for.
	pub picture: ApiClient,
	/// Reads a picture where Google keeps it.
	pub files: LinkedFiles,
	pub drive: DriveEditor,
	pub account: VendorAccount,
}

impl GoogleSlidesApi {
	/// What is read of a presentation, a theme being most of it
	/// ([Use field masks](https://developers.google.com/workspace/slides/api/guides/field-masks)).
	const FIELDS: &'static str = "presentationId,title,revisionId,slides,\
		masters(objectId),\
		layouts(objectId,layoutProperties,pageElements(objectId,shape(placeholder)))";

	/// The path of a presentation.
	fn path(presentation: &GoogleSlidesId) -> Url {
		Url::coerce("v1/presentations").push(presentation.as_str())
	}

	/// A presentation, without its comments
	/// ([get](https://developers.google.com/workspace/slides/api/reference/rest/v1/presentations/get)).
	async fn get(
		&self,
		action: &'static str,
		presentation: &GoogleSlidesId,
		fields: &str,
	) -> Result<WirePresentation> {
		let request =
			Request::get(Self::path(presentation)).with_param("fields", fields);
		self.read.send(action, request, Resend::Safe).await?.json()
	}

	pub async fn read(
		&self,
		presentation: &GoogleSlidesId,
	) -> Result<WirePresentation> {
		self.get("read presentation", presentation, Self::FIELDS)
			.await
	}

	/// Its title and its revision, and none of its slides.
	pub async fn heading(
		&self,
		presentation: &GoogleSlidesId,
	) -> Result<WirePresentation> {
		let fields = "presentationId,title,revisionId";
		self.get("read title", presentation, fields).await
	}

	pub async fn list(
		&self,
		title: Option<&str>,
		page: Option<PageCursor>,
	) -> Result<Paged<GoogleSlidesEntry>> {
		let (files, next) = self.drive.list(title, page).await?;
		Paged {
			items: files
				.into_iter()
				.map(|file| {
					let id = GoogleSlidesId::parse(&file.id)?;
					GoogleSlidesEntry {
						url: id.url(),
						id,
						modified: file.modified(),
						title: file.name,
					}
					.xok()
				})
				.collect::<Result<_>>()?,
			next,
		}
		.xok()
	}

	/// Copy a presentation into the folder it is in, where the account can find
	/// that, and none of its comments.
	pub async fn copy(
		&self,
		presentation: &GoogleSlidesId,
		title: &str,
	) -> Result<GoogleSlidesWritten> {
		// Drive copies any file it is given, a picture as soon as this
		self.heading(presentation).await?;
		let made = self.drive.copy(presentation.as_str(), title).await?;
		let id = GoogleSlidesId::parse(&made.id)?;
		GoogleSlidesWritten {
			url: id.url(),
			id,
			title: made.name,
			revision: None,
			slides: default(),
		}
		.xok()
	}

	/// A presentation of `title` whose slides are `drafts`, and the one Google
	/// begins it with where there are none
	/// ([create](https://developers.google.com/workspace/slides/api/reference/rest/v1/presentations/create)).
	pub async fn create(
		&self,
		title: &str,
		drafts: &[SlideDraft],
		token: &CallToken,
	) -> Result<GoogleSlidesWritten> {
		// anything but its title, and an id, would be ignored
		let request = Request::post("v1/presentations")
			.with_json_body(&json!({ "title": title }))?;
		let made = self
			.write
			.send("create presentation", request, Resend::Once {
				look: "look for the presentation by its title",
			})
			.await?
			.json::<WirePresentation>()?;
		let id = GoogleSlidesId::parse(&made.presentation_id)?;
		if drafts.is_empty() {
			return GoogleSlidesWritten {
				url: id.url(),
				id,
				title: made.title,
				revision: made.revision_id,
				slides: default(),
			}
			.xok();
		}
		let written = match self.read(&id).await {
			Ok(opened) => {
				let begun = opened
					.slides
					.iter()
					.map(|slide| slide.object_id.clone())
					.collect();
				let place = SlidesPlace { begun, ..default() };
				self.add(&id, &place, drafts, token).await
			}
			Err(err) => Err(err),
		};
		written.map_err(|err| {
			Self::in_part(
				format!("`{title}` was made, `{id}`, and not all of it"),
				&err,
			)
		})
	}

	/// Put `drafts` in as slides at `place`, then what their speaker is told,
	/// which has no id until the slide it is of has been made.
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::OutcomeUnknown`] where the slides were
	/// made and what is told of them was not written.
	pub async fn add(
		&self,
		presentation: &GoogleSlidesId,
		place: &SlidesPlace,
		drafts: &[SlideDraft],
		token: &CallToken,
	) -> Result<GoogleSlidesWritten> {
		let slides = (0..drafts.len())
			.map(|number| SlidesWriter::slide_id(token, number))
			.collect::<Vec<_>>();
		let (title, mut revision) =
			self.add_slides(presentation, place, drafts, token).await?;
		let notes = slides
			.iter()
			.zip(drafts)
			.filter(|(_, draft)| !draft.notes.is_empty())
			.map(|(slide, draft)| (slide.clone(), draft.notes.clone()))
			.collect::<Vec<_>>();
		if !notes.is_empty() {
			revision = self
				.write_notes(presentation, None, &notes)
				.await
				.map_err(|err| {
					Self::in_part(
						format!(
							"the slides are in `{presentation}`, {}, and what \
							 their speaker is told is not: give it by \
							 `google_slides/notes`",
							slides.join(", ")
						),
						&err,
					)
				})?
				.1;
		}
		GoogleSlidesWritten {
			url: presentation.url(),
			id: presentation.clone(),
			title,
			revision,
			slides,
		}
		.xok()
	}

	/// All of `drafts` or none, and the title and the revision since.
	async fn add_slides(
		&self,
		presentation: &GoogleSlidesId,
		place: &SlidesPlace,
		drafts: &[SlideDraft],
		token: &CallToken,
	) -> Result<(String, Option<SmolStr>)> {
		let revision = place.revision.as_deref();
		let mut tries =
			WriteTries::new(GoogleSlides::ID, presentation.as_str(), revision);
		loop {
			let opened = self.open_at(presentation, revision).await?;
			let index = match &place.after {
				Some(slide) => opened.slide(slide)?.0 + 1,
				None => opened.slides.len(),
			};
			let mut writer =
				SlidesWriter::slides(&opened, index, drafts, token)?;
			for slide in &place.begun {
				writer.remove(slide);
			}
			let err = match self
				.batch(
					"add slides",
					presentation,
					writer,
					&opened,
					Resend::Safe,
				)
				.await
			{
				Ok(written) => {
					let revision = written.write_control.required_revision_id;
					return (opened.title, revision).xok();
				}
				Err(err) => err,
			};
			// one done whose reply was lost is refused when it is sent again,
			// and told by the ids it chose
			let first = SlidesWriter::slide_id(token, 0);
			match self.read(presentation).await {
				Ok(now) if now.slide(&first).is_ok() => {
					return (now.title, now.revision_id).xok();
				}
				Ok(_) => {}
				Err(_) => {
					return Err(Self::in_part(
						format!(
							"whether slides were put in `{presentation}` \
							 cannot be told: look there for slide `{first}`"
						),
						&err,
					));
				}
			}
			tries
				.or_moved(
					opened.revision_id.as_ref(),
					err,
					self.revision(presentation),
				)
				.await?;
		}
	}

	/// Have each of `notes`, a slide and a text, be all its speaker is told,
	/// and the title and the revision since. The same text is what it comes to
	/// however often it is sent.
	pub async fn write_notes(
		&self,
		presentation: &GoogleSlidesId,
		revision: Option<&str>,
		notes: &[(SmolStr, String)],
	) -> Result<(String, Option<SmolStr>)> {
		let mut tries =
			WriteTries::new(GoogleSlides::ID, presentation.as_str(), revision);
		loop {
			let opened = self.open_at(presentation, revision).await?;
			let mut writer = SlidesWriter::default();
			for (slide, text) in notes {
				writer.notes(opened.slide(slide)?.1, text)?;
			}
			if writer.is_empty() {
				// the one named may be past, with nothing asked to say so
				let now = self.revision(presentation).await?;
				return (opened.title, now).xok();
			}
			let err = match self
				.batch(
					"write notes",
					presentation,
					writer,
					&opened,
					Resend::Safe,
				)
				.await
			{
				Ok(written) => {
					let revision = written.write_control.required_revision_id;
					return (opened.title, revision).xok();
				}
				Err(err) => err,
			};
			// one done whose reply was lost is refused at the revision it was
			// sent for, and told by what the notes say
			if let Ok(now) = self.read(presentation).await
				&& notes.iter().all(|(slide, text)| {
					now.slide(slide)
						.is_ok_and(|(_, slide)| slide.has_notes(text))
				}) {
				return (now.title, now.revision_id).xok();
			}
			tries
				.or_moved(
					opened.revision_id.as_ref(),
					err,
					self.revision(presentation),
				)
				.await?;
		}
	}

	/// Replace words of the slides, each found again as they stand.
	pub async fn replace(
		&self,
		presentation: &GoogleSlidesId,
		input: &GoogleSlidesReplaceInput,
	) -> Result<GoogleSlidesReplaced> {
		let revision = input.revision.as_deref();
		let mut tries =
			WriteTries::new(GoogleSlides::ID, presentation.as_str(), revision);
		loop {
			// 1. each is where it is said to be, before anything is sent
			let opened = self.open_at(presentation, revision).await?;
			let slides = match &input.slide {
				Some(slide) => vec![opened.slide(slide)?.1],
				None => opened.slides.iter().collect(),
			};
			let passages = slides
				.iter()
				.flat_map(|slide| slide.texts())
				.flat_map(|text| text.passages())
				.collect::<Vec<_>>();
			for GoogleReplacement { find, every, .. } in &input.replacements {
				let count = passages
					.iter()
					.map(|passage| passage.matches(find.as_str()).count())
					.sum();
				let whole = if input.slide.is_some() {
					"slide"
				} else {
					"presentation's slides"
				};
				GoogleReplacement::require_places(find, count, *every, whole)?;
			}
			GoogleReplacement::require_apart(&input.replacements, passages)?;
			// 2. all of them or none, on the slides alone and not their layouts
			let pages = slides
				.iter()
				.map(|slide| slide.object_id.as_str())
				.collect::<Vec<_>>();
			let mut writer = SlidesWriter::default();
			for replacement in &input.replacements {
				writer.replace(&pages, replacement);
			}
			let written = match self
				.batch(
					"replace text",
					presentation,
					writer,
					&opened,
					Resend::Once {
						look: "read the presentation again",
					},
				)
				.await
			{
				Ok(written) => written,
				Err(err) => {
					tries
						.or_moved(
							opened.revision_id.as_ref(),
							err,
							self.revision(presentation),
						)
						.await?;
					continue;
				}
			};
			// 3. what Google says it changed
			let replaced = written
				.replies
				.iter()
				.map(|reply| reply.replace_all_text.occurrences_changed)
				.collect::<Vec<_>>();
			if let Some(missed) =
				GoogleReplacement::missed(&input.replacements, &replaced)
			{
				return Err(Self::in_part(
					format!(
						"Google replaced nothing for {missed}, and whatever \
						 else was asked for is done"
					),
					&"it counts none",
				));
			}
			return GoogleSlidesReplaced {
				url: presentation.url(),
				id: presentation.clone(),
				title: opened.title,
				revision: written.write_control.required_revision_id,
				replaced,
			}
			.xok();
		}
	}

	/// A slide as it looks. Whoever has its address reaches it as the account
	/// does, so the address is told to nobody
	/// ([getThumbnail](https://developers.google.com/workspace/slides/api/reference/rest/v1/presentations.pages/getThumbnail)).
	pub async fn picture(
		&self,
		presentation: &GoogleSlidesId,
		slide: &str,
		size: SlidePictureSize,
	) -> Result<MediaBytes> {
		let path = Self::path(presentation)
			.push("pages")
			.push(slide)
			.push("thumbnail");
		let request = Request::get(path)
			.with_param("thumbnailProperties.mimeType", "PNG")
			.with_param("thumbnailProperties.thumbnailSize", size.as_wire());
		let thumbnail = self
			.picture
			.send("picture slide", request, Resend::Safe)
			.await?
			.json::<WireThumbnail>()?;
		self.files.read(&Url::parse(&thumbnail.content_url)?).await
	}

	/// Make the requests in order, all or none, only while the presentation is
	/// as it was `opened`
	/// ([batchUpdate](https://developers.google.com/workspace/slides/api/reference/rest/v1/presentations/batchUpdate)).
	async fn batch(
		&self,
		action: &'static str,
		presentation: &GoogleSlidesId,
		writer: SlidesWriter,
		opened: &WirePresentation,
		resend: Resend,
	) -> Result<WireWritten> {
		let path = Url::coerce("v1/presentations")
			.push(&format!("{presentation}:batchUpdate"));
		let request = Request::post(path).with_json_body(&json!({
			"requests": writer.into_requests(),
			"writeControl": { "requiredRevisionId": opened.revision_id },
		}))?;
		self.write.send(action, request, resend).await?.json()
	}

	/// The presentation as a write goes by it, held to `revision` where one is
	/// named, of which Google is the judge.
	///
	/// # Errors
	/// Errors where the account may not edit it, which alone is given no
	/// revision.
	async fn open_at(
		&self,
		presentation: &GoogleSlidesId,
		revision: Option<&str>,
	) -> Result<WirePresentation> {
		let mut opened = self.read(presentation).await?;
		if opened.revision_id.is_none() {
			return Err(Self::error(
				ApiFailureKind::Forbidden,
				format!(
					"the account may read `{presentation}` and not edit it"
				),
			));
		}
		if let Some(revision) = revision {
			opened.revision_id = Some(revision.into());
		}
		opened.xok()
	}

	/// The revision it is at.
	async fn revision(
		&self,
		presentation: &GoogleSlidesId,
	) -> Result<Option<SmolStr>> {
		self.heading(presentation).await?.revision_id.xok()
	}

	/// The error of an act done in part, or that may have been, which asking
	/// again could do twice.
	fn in_part(done: String, err: &impl core::fmt::Display) -> BevyError {
		Self::error(ApiFailureKind::OutcomeUnknown, format!("{done}: {err}"))
	}

	fn error(kind: ApiFailureKind, message: impl Into<String>) -> BevyError {
		ApiError {
			product: GoogleSlides::ID.into(),
			action: "write presentation".into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}
}

/// Where slides are put in.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub(super) struct SlidesPlace {
	/// The slide they come after, the last where left out.
	pub after: Option<SmolStr>,
	pub revision: Option<SmolStr>,
	/// Those a new presentation began with, which they take the place of.
	pub begun: Vec<SmolStr>,
}

/// How large a slide is pictured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SlidePictureSize {
	Small,
	Medium,
	Large,
}

impl SlidePictureSize {
	/// Medium where none is named.
	pub fn parse(size: Option<&str>) -> Result<Self> {
		match size {
			Some("small") => Self::Small,
			Some("medium") | None => Self::Medium,
			Some("large") => Self::Large,
			Some(other) => bevybail!(
				"`{other}` is no size: name `small`, `medium` or `large`"
			),
		}
		.xok()
	}

	/// A
	/// [ThumbnailSize](https://developers.google.com/workspace/slides/api/reference/rest/v1/presentations.pages/getThumbnail#thumbnailsize)
	fn as_wire(&self) -> &'static str {
		match self {
			Self::Small => "SMALL",
			Self::Medium => "MEDIUM",
			Self::Large => "LARGE",
		}
	}
}
