//! What is asked of a presentation: finding one, what is on its slides, and
//! making them.
use super::api::*;
use super::draft::*;
use super::text::*;
use super::types::*;
use crate::editor::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// A presentation's id, the part of its address between `/d/` and `/edit`.
#[derive(
	Debug,
	Clone,
	PartialEq,
	Eq,
	Hash,
	Reflect,
	StringPrimitive,
	Serialize,
	Deserialize,
)]
#[serde(try_from = "SmolStr", into = "SmolStr")]
pub struct GoogleSlidesId(SmolStr);

impl GoogleSlidesId {
	/// Errors where `id` is no such part, ie a whole address.
	pub fn parse(id: &str) -> Result<Self> {
		let is_id = !id.is_empty()
			&& id.chars().all(|letter| {
				letter.is_ascii_alphanumeric() || "-_".contains(letter)
			});
		if !is_id {
			bevybail!(
				"`{id}` is no presentation's id, the part of its address \
				 between `/d/` and `/edit`"
			);
		}
		Self(id.into()).xok()
	}

	/// Where a person opens it.
	pub(super) fn url(&self) -> SmolStr {
		format!("https://docs.google.com/presentation/d/{self}/edit").into()
	}
}

/// A presentation of a list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GoogleSlidesEntry {
	pub id: GoogleSlidesId,
	pub title: String,
	pub url: SmolStr,
	pub modified: Option<Timestamp>,
}

/// What is on a presentation's slides.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GooglePresentation {
	pub id: GoogleSlidesId,
	pub title: String,
	pub url: SmolStr,
	/// Names it as it stands, for a write to go through only while it does,
	/// absent where the account may not edit it. Good for a day.
	pub revision: Option<SmolStr>,
	/// The names of what a slide can be made of.
	pub layouts: Vec<SmolStr>,
	pub slides: Vec<GoogleSlide>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GoogleSlide {
	pub id: SmolStr,
	/// Which it is, the first being 1.
	pub number: usize,
	/// The name of the layout it was made of.
	pub layout: Option<SmolStr>,
	pub title: Option<String>,
	/// Everything else on it, as Markdown.
	pub text: String,
	/// What its speaker is told, as plain text.
	pub notes: String,
	/// Whether it is passed over as the slides are presented.
	pub is_skipped: bool,
}

/// What writing to a presentation left.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GoogleSlidesWritten {
	pub id: GoogleSlidesId,
	pub title: String,
	pub url: SmolStr,
	/// As [`GooglePresentation::revision`], where it is known.
	pub revision: Option<SmolStr>,
	/// The id of each slide made or written to, in order.
	pub slides: Vec<SmolStr>,
}

/// What replacing words of a presentation came to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GoogleSlidesReplaced {
	pub id: GoogleSlidesId,
	pub title: String,
	pub url: SmolStr,
	/// As [`GooglePresentation::revision`], where it is known.
	pub revision: Option<SmolStr>,
	/// How many places each replacement changed, in the order given.
	pub replaced: Vec<usize>,
}

/// The presentations the account may see, those last changed first.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleSlidesList(
	/// Only those whose title Google matches to this, by the beginning of it
	/// and never the middle of a word.
	#[param]
	title: Option<SmolStr>,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let presentations = ProductMount::own_of::<GoogleSlidesApi>(&cx.caller)
		.await?
		.list(title.as_deref(), page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &presentations)
}

/// What is on a presentation's slides as Markdown, and what their speaker is
/// told, without its comments.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleSlidesRead(
	/// Its id, the part of its address between `/d/` and `/edit`.
	#[param(path)]
	presentation: SmolStr,
	/// The id of the one slide to read, every one where left out.
	#[param]
	slide: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let id = GoogleSlidesId::parse(&presentation)?;
	let presentation = ProductMount::own_of::<GoogleSlidesApi>(&cx.caller)
		.await?
		.read(&id)
		.await?;
	let presentation = cx
		.caller
		.world()
		.with(move |world: &mut World| {
			GooglePresentation::read(world, id, &presentation, slide.as_deref())
		})
		.await?;
	MediaBytes::serialize(MediaType::Json, &presentation)
}

/// A slide as it looks, a PNG.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleSlidesPicture(
	/// The id of its presentation.
	#[param(path)]
	presentation: SmolStr,
	/// Its own id, as `google_slides/read` gives it.
	#[param(path)]
	slide: SmolStr,
	/// `small`, `medium` or `large`, ie 200, 800 or 1600 pixels wide, medium
	/// where left out.
	#[param]
	size: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let presentation = GoogleSlidesId::parse(&presentation)?;
	let size = SlidePictureSize::parse(size.as_deref())?;
	ProductMount::own_of::<GoogleSlidesApi>(&cx.caller)
		.await?
		.picture(&presentation, &slide, size)
		.await
}

/// Make a presentation of the slides given, in the root folder of the
/// account's own Drive.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleSlidesCreate(
	cx: ActionContext<GoogleSlidesCreateInput>,
) -> Result<MediaBytes> {
	let (api, receipts) = GoogleSlidesApi::with_receipts(&cx.caller).await?;
	let (title, drafts) = cx.input.read(&cx.caller).await?;
	let token = GoogleSlidesApi::token(cx.input.token);
	let written = api.create_once(&receipts, title, drafts, token).await?;
	MediaBytes::serialize(MediaType::Json, &written)
}

/// What [`GoogleSlidesCreate`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct GoogleSlidesCreateInput {
	/// Of the presentation.
	pub title: String,
	/// Left out, it has the slide Google begins one with.
	#[serde(default)]
	pub slides: Vec<GoogleSlideInput>,
	/// Names this act, so asking again makes one presentation. Minted where
	/// left out.
	#[serde(default)]
	pub token: Option<SmolStr>,
}

/// A slide to make, with a title, words or both.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct GoogleSlideInput {
	/// The `title` of the document's frontmatter where left out.
	pub title: Option<String>,
	/// What is beneath the title, ie as Markdown: words, or one table.
	pub document: Option<String>,
	/// What it is written in, Markdown where left out.
	pub media_type: Option<MediaType>,
	/// What its speaker is told, as plain text.
	pub notes: Option<String>,
	/// The name of the layout to make it of, one of those `google_slides/read`
	/// gives. Left out, the one that holds what is on it and no more.
	pub layout: Option<SmolStr>,
}

/// Copy a presentation, ie a template to fill by `google_slides/replace`,
/// without its comments. The copy is in the same folder where the account can
/// find that, whoever shares it seeing it.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleSlidesCopy(
	/// The id of the presentation to copy.
	#[param(path)]
	presentation: SmolStr,
	/// The title of the copy.
	#[param]
	title: SmolStr,
	/// Names this act, so asking again makes one copy. Minted where left out.
	#[param]
	token: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let presentation = GoogleSlidesId::parse(&presentation)?;
	let (api, receipts) = GoogleSlidesApi::with_receipts(&cx.caller).await?;
	let token = GoogleSlidesApi::token(token);
	let written = api.copy_once(&receipts, presentation, title, token).await?;
	MediaBytes::serialize(MediaType::Json, &written)
}

/// Put slides into a presentation, whoever can open it seeing them there. All
/// of them are made or none is.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleSlidesAdd(
	/// The id of the presentation to put them in.
	#[param(path)]
	presentation: SmolStr,
	cx: ActionContext<Request>,
) -> Result<MediaBytes> {
	let presentation = GoogleSlidesId::parse(&presentation)?;
	let (api, receipts) = GoogleSlidesApi::with_receipts(&cx.caller).await?;
	let input = cx.input.body.into_json::<GoogleSlidesAddInput>().await?;
	let drafts = GoogleSlideInput::read(&input.slides, &cx.caller).await?;
	let place = SlidesPlace {
		after: input.after,
		revision: input.revision,
		..default()
	};
	let token = GoogleSlidesApi::token(input.token);
	let written = api
		.add_once(&receipts, presentation, place, drafts, token)
		.await?;
	MediaBytes::serialize(MediaType::Json, &written)
}

/// What [`GoogleSlidesAdd`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct GoogleSlidesAddInput {
	pub slides: Vec<GoogleSlideInput>,
	/// The id of the slide they come after, the last where left out.
	#[serde(default)]
	pub after: Option<SmolStr>,
	/// The revision `google_slides/read` gave, for this to be refused where the
	/// presentation has changed since.
	#[serde(default)]
	pub revision: Option<SmolStr>,
	/// Names this act, so asking again adds once. Minted where left out.
	#[serde(default)]
	pub token: Option<SmolStr>,
}

/// Change words of a presentation's slides where they stand, in the format
/// they have, whoever can open it seeing them changed. All of the replacements
/// are made or none is.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleSlidesReplace(
	/// The id of the presentation to change.
	#[param(path)]
	presentation: SmolStr,
	cx: ActionContext<Request>,
) -> Result<MediaBytes> {
	let presentation = GoogleSlidesId::parse(&presentation)?;
	let (api, receipts) = GoogleSlidesApi::with_receipts(&cx.caller).await?;
	let input = cx
		.input
		.body
		.into_json::<GoogleSlidesReplaceInput>()
		.await?;
	GoogleReplacement::validate(&input.replacements)?;
	let token = GoogleSlidesApi::token(input.token.clone());
	let replaced = api
		.replace_once(&receipts, presentation, input, token)
		.await?;
	MediaBytes::serialize(MediaType::Json, &replaced)
}

/// What [`GoogleSlidesReplace`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct GoogleSlidesReplaceInput {
	/// Made in order.
	pub replacements: Vec<GoogleReplacement>,
	/// The id of the one slide to change, every one where left out.
	#[serde(default)]
	pub slide: Option<SmolStr>,
	/// The revision `google_slides/read` gave, for this to be refused where the
	/// presentation has changed since.
	#[serde(default)]
	pub revision: Option<SmolStr>,
	/// Names this act, so asking again changes nothing more. Minted where left
	/// out.
	#[serde(default)]
	pub token: Option<SmolStr>,
}

/// Write what a slide's speaker is told in place of what they were, whoever
/// can open the presentation being able to read it.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleSlidesNotes(
	/// The id of the presentation it is in.
	#[param(path)]
	presentation: SmolStr,
	/// The slide's own id, as `google_slides/read` gives it.
	#[param(path)]
	slide: SmolStr,
	cx: ActionContext<Request>,
) -> Result<MediaBytes> {
	let presentation = GoogleSlidesId::parse(&presentation)?;
	let (api, receipts) = GoogleSlidesApi::with_receipts(&cx.caller).await?;
	let input = cx.input.body.into_json::<GoogleSlidesNotesInput>().await?;
	let written = api
		.notes_once(
			&receipts,
			presentation,
			slide,
			SlideDraft::plain(&input.notes),
			input.revision,
			GoogleSlidesApi::token(input.token),
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &written)
}

/// What [`GoogleSlidesNotes`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct GoogleSlidesNotesInput {
	/// Plain text, empty to leave none.
	pub notes: String,
	/// The revision `google_slides/read` gave, for this to be refused where the
	/// presentation has changed since.
	#[serde(default)]
	pub revision: Option<SmolStr>,
	/// Names this act, so asking again writes once. Minted where left out.
	#[serde(default)]
	pub token: Option<SmolStr>,
}

impl GooglePresentation {
	fn read(
		world: &mut World,
		id: GoogleSlidesId,
		presentation: &WirePresentation,
		slide: Option<&str>,
	) -> Result<Self> {
		let slides = match slide {
			Some(slide) => vec![presentation.slide(slide)?],
			None => presentation.slides.iter().enumerate().collect(),
		};
		Self {
			url: id.url(),
			id,
			title: presentation.title.clone(),
			revision: presentation.revision_id.clone(),
			layouts: presentation
				.layouts
				.iter()
				.map(|layout| layout.layout_properties.display_name.clone())
				.collect(),
			slides: slides
				.into_iter()
				.map(|(index, slide)| {
					GoogleSlide::read(world, presentation, index, slide)
				})
				.collect::<Result<_>>()?,
		}
		.xok()
	}
}

impl GoogleSlide {
	fn read(
		world: &mut World,
		presentation: &WirePresentation,
		index: usize,
		slide: &WirePage,
	) -> Result<Self> {
		let text = SlideText::new(slide);
		let WireSlideProperties {
			layout_object_id,
			is_skipped,
			..
		} = &slide.slide_properties;
		Self {
			id: slide.object_id.clone(),
			number: index + 1,
			layout: presentation
				.layouts
				.iter()
				.find(|layout| layout.object_id == *layout_object_id)
				.map(|layout| layout.layout_properties.display_name.clone()),
			title: text.title.clone(),
			text: text.to_markdown(world)?,
			notes: slide.notes().map(WireText::plain).unwrap_or_default(),
			is_skipped: *is_skipped,
		}
		.xok()
	}
}

impl GoogleSlidesApi {
	/// How a presentation is named to whoever consents to a change of it.
	async fn named(caller: &AsyncEntity, request: &Request) -> Result<String> {
		let id =
			GoogleSlidesId::parse(&Verb::argument(request, "presentation")?)?;
		let api = ProductMount::own_of::<Self>(caller).await?;
		let title = api.heading(&id).await?.title;
		format!("`{title}` ({id}) of {}", api.account.name()).xok()
	}
}

impl GoogleSlideInput {
	/// Each of `slides` as it is written.
	///
	/// # Errors
	/// Errors where there is none, where one has nothing on it, and where
	/// [`EditorDraft::parse`] and [`SlideBody::new`] do.
	async fn read(
		slides: &[Self],
		caller: &AsyncEntity,
	) -> Result<Vec<SlideDraft>> {
		if slides.is_empty() {
			bevybail!("there is nothing to add: give a slide");
		}
		let mut drafts = Vec::with_capacity(slides.len());
		for (index, slide) in slides.iter().enumerate() {
			let draft = slide.draft(caller).await.map_err(|err| {
				bevyhow!("slide {} of these: {err}", index + 1)
			})?;
			drafts.push(draft);
		}
		drafts.xok()
	}

	async fn draft(&self, caller: &AsyncEntity) -> Result<SlideDraft> {
		let mut draft = match &self.document {
			Some(document) => {
				EditorDraft::of(caller, document, self.media_type.clone())
					.await?
			}
			None => default(),
		};
		let title = self
			.title
			.clone()
			.or(draft.title.take().map(Into::into))
			.unwrap_or_default();
		let draft = SlideDraft {
			title: SlideDraft::heading(&title),
			body: SlideBody::new(draft)?,
			notes: SlideDraft::plain(self.notes.as_deref().unwrap_or_default()),
			layout: self.layout.clone(),
		};
		// one named says that it is wanted empty
		if draft.title.is_empty()
			&& draft.body == SlideBody::Empty
			&& draft.layout.is_none()
		{
			bevybail!("it is empty: give it a title, a document or a layout");
		}
		draft.xok()
	}

	/// Each of `drafts`, for whoever consents to them.
	fn describe(drafts: &[SlideDraft]) -> String {
		let slides = drafts
			.iter()
			.map(SlideDraft::summary)
			.collect::<Vec<_>>()
			.join("; ");
		match drafts.len() {
			1 => format!("a slide, {slides}"),
			count => format!("{count} slides, {slides}"),
		}
	}
}

impl GoogleSlidesCreateInput {
	/// The title it is made under, and its slides.
	async fn read(
		&self,
		caller: &AsyncEntity,
	) -> Result<(String, Vec<SlideDraft>)> {
		let title = SlideDraft::heading(&self.title);
		if title.is_empty() {
			bevybail!("the presentation has no title: give it one");
		}
		let drafts = match self.slides.as_slice() {
			[] => default(),
			slides => GoogleSlideInput::read(slides, caller).await?,
		};
		(title, drafts).xok()
	}
}

impl GoogleSlidesCreate {
	pub(super) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let input =
			cx.input.body.into_json::<GoogleSlidesCreateInput>().await?;
		let (title, drafts) = input.read(&cx.caller).await?;
		let api = ProductMount::own_of::<GoogleSlidesApi>(&cx.caller).await?;
		let slides = match drafts.is_empty() {
			true => "no slides but what Google begins one with".to_string(),
			false => format!("of {}", GoogleSlideInput::describe(&drafts)),
		};
		format!(
			"a new presentation `{title}` of {}, {slides}",
			api.account.name()
		)
		.xok()
	}
}

impl GoogleSlidesCopy {
	pub(super) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let title = Verb::argument(&cx.input, "title")?;
		let named = GoogleSlidesApi::named(&cx.caller, &cx.input).await?;
		format!(
			"a copy called `{title}` of {named}, in its folder where the \
			 account can find that, and seen by whoever shares it"
		)
		.xok()
	}
}

impl GoogleSlidesAdd {
	pub(super) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let named = GoogleSlidesApi::named(&cx.caller, &cx.input).await?;
		let input = cx.input.body.into_json::<GoogleSlidesAddInput>().await?;
		let drafts = GoogleSlideInput::read(&input.slides, &cx.caller).await?;
		let place = match &input.after {
			Some(slide) => format!("after slide `{slide}`"),
			None => "at the end".into(),
		};
		format!(
			"add to {named}, {place}, {}",
			GoogleSlideInput::describe(&drafts)
		)
		.xok()
	}
}

impl GoogleSlidesReplace {
	pub(super) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let named = GoogleSlidesApi::named(&cx.caller, &cx.input).await?;
		let input = cx
			.input
			.body
			.into_json::<GoogleSlidesReplaceInput>()
			.await?;
		GoogleReplacement::validate(&input.replacements)?;
		let slide = match &input.slide {
			Some(slide) => format!("slide `{slide}` of "),
			None => String::new(),
		};
		format!(
			"replace in {slide}{named}: {}",
			GoogleReplacement::describe(&input.replacements)
		)
		.xok()
	}
}

impl GoogleSlidesNotes {
	pub(super) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let slide = Verb::argument(&cx.input, "slide")?;
		let named = GoogleSlidesApi::named(&cx.caller, &cx.input).await?;
		let input = cx.input.body.into_json::<GoogleSlidesNotesInput>().await?;
		match SlideDraft::plain(&input.notes).as_str() {
			"" => format!(
				"take out the notes to the speaker of slide `{slide}` of \
				 {named}"
			),
			notes => format!(
				"write over the notes to the speaker of slide `{slide}` of \
				 {named}: `{notes}`"
			),
		}
		.xok()
	}
}
