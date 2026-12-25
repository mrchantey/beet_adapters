//! [`SlidesWriter`], what is asked of Google to make a slide.
use super::draft::*;
use super::layout::*;
use super::types::*;
use crate::editor::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use core::ops::Range;
use serde_json::Value as Json;
use serde_json::json;

/// The requests of one batch.
#[derive(Default)]
pub(super) struct SlidesWriter(Vec<Json>);

impl SlidesWriter {
	/// The id of the `number`th slide of an act, by which it is told whether
	/// the act was done. Each thing on it has one that begins with this, an id
	/// being anybody's to choose
	/// ([CreateSlideRequest](https://developers.google.com/workspace/slides/api/reference/rest/v1/presentations/request#createsliderequest)).
	pub fn slide_id(token: &CallToken, number: usize) -> SmolStr {
		format!("s{}-{number}", token.vendor_key().simple()).into()
	}

	/// Make `drafts` slides from `index` on.
	///
	/// # Errors
	/// Errors where [`SlideLayout::new`] does.
	pub fn slides(
		presentation: &WirePresentation,
		index: usize,
		drafts: &[SlideDraft],
		token: &CallToken,
	) -> Result<Self> {
		// the master a layout is looked for in is that of the slide before
		let master = presentation
			.slides
			.get(index.saturating_sub(1))
			.map(|slide| &slide.slide_properties.master_object_id)
			.or(presentation.masters.first().map(|master| &master.object_id))
			.ok_or_else(|| bevyhow!("the presentation has no theme"))?;
		let mut this = Self::default();
		for (number, draft) in drafts.iter().enumerate() {
			let layout = SlideLayout::new(presentation, master, draft)?;
			let id = Self::slide_id(token, number);
			this.slide(&id, index + number, &layout, draft);
		}
		this.xok()
	}

	fn slide(
		&mut self,
		id: &str,
		index: usize,
		layout: &SlideLayout,
		draft: &SlideDraft,
	) {
		// 1. the slide, and each place of it to be filled
		let (title, body) = (format!("{id}-title"), format!("{id}-body"));
		let places = [(layout.title, &title), (layout.body, &body)]
			.into_iter()
			.filter_map(|(place, id)| {
				json!({
					"layoutPlaceholderObjectId": place?.as_str(),
					"objectId": id,
				})
				.xsome()
			})
			.collect::<Vec<_>>();
		self.0.push(json!({ "createSlide": {
			"objectId": id,
			"insertionIndex": index,
			"slideLayoutReference": { "layoutId": layout.id.as_str() },
			"placeholderIdMappings": places,
		}}));
		// 2. what is on it
		if !draft.title.is_empty() {
			self.insert(&title, &draft.title);
		}
		match &draft.body {
			SlideBody::Empty => {}
			SlideBody::Words(paragraphs) => self.fill(
				&TextPlace::shape(&body),
				&paragraphs.iter().collect::<Vec<_>>(),
			),
			SlideBody::Table(rows) => self.table(id, rows),
		}
	}

	/// A table where Google puts one and of the size it gives it, which is by
	/// what is in it.
	fn table(&mut self, slide: &str, rows: &[Vec<DraftParagraph>]) {
		let id = format!("{slide}-table");
		self.0.push(json!({ "createTable": {
			"objectId": id,
			"elementProperties": { "pageObjectId": slide },
			"rows": rows.len(),
			"columns": rows.first().map(Vec::len).unwrap_or_default(),
		}}));
		for (row, cells) in rows.iter().enumerate() {
			for (column, cell) in cells.iter().enumerate() {
				let place = TextPlace {
					object: &id,
					cell: Some((row, column)),
				};
				self.fill(&place, &[cell]);
			}
		}
	}

	/// Put `paragraphs` in a place that is empty.
	fn fill(&mut self, place: &TextPlace, paragraphs: &[&DraftParagraph]) {
		let placed = PlacedText::new(paragraphs, 0);
		if placed.text.is_empty() {
			return;
		}
		self.ask(
			place,
			"insertText",
			json!({
				"text": placed.text, "insertionIndex": 0,
			}),
		);
		// the newline a text ends in is not of it, so none is named
		let range = |range: Range<usize>| {
			json!({
				"type": "FIXED_RANGE",
				"startIndex": range.start,
				"endIndex": range.end.min(placed.end),
			})
		};
		for (paragraph, words) in paragraphs.iter().zip(&placed.places) {
			for (mark, words) in paragraph.marks(words) {
				if words.start >= words.end.min(placed.end) {
					continue;
				}
				let Some((style, fields)) = mark.as_style() else {
					continue;
				};
				self.ask(
					place,
					"updateTextStyle",
					json!({
						"textRange": range(words),
						"style": style,
						"fields": fields,
					}),
				);
			}
		}
		for PlacedList {
			range: items,
			is_ordered,
		} in placed.lists
		{
			// Docs calls the same `DECIMAL`
			let preset = match is_ordered {
				true => "NUMBERED_DIGIT_ALPHA_ROMAN",
				false => "BULLET_DISC_CIRCLE_SQUARE",
			};
			self.ask(
				place,
				"createParagraphBullets",
				json!({
					"textRange": range(items), "bulletPreset": preset,
				}),
			);
		}
	}

	fn ask(&mut self, place: &TextPlace, name: &str, mut asked: Json) {
		asked["objectId"] = place.object.into();
		if let Some((row, column)) = place.cell {
			asked["cellLocation"] =
				json!({ "rowIndex": row, "columnIndex": column });
		}
		self.0.push(json!({ name: asked }));
	}

	fn insert(&mut self, object: &str, text: &str) {
		self.ask(
			&TextPlace::shape(object),
			"insertText",
			json!({
				"text": text, "insertionIndex": 0,
			}),
		);
	}

	/// Have `text` alone be what a slide's speaker is told, none where empty.
	///
	/// # Errors
	/// Errors where Google names no shape for them.
	pub fn notes(&mut self, slide: &WirePage, text: &str) -> Result {
		let shape = slide
			.slide_properties
			.notes_page
			.as_ref()
			.map(|notes| &notes.notes_properties.speaker_notes_object_id)
			.filter(|id| !id.is_empty())
			.ok_or_else(|| {
				bevyhow!(
					"Google names no place for the notes of slide `{}`",
					slide.object_id
				)
			})?;
		// there being nothing to take out of an empty one
		if slide.notes().is_some_and(|notes| !notes.is_empty()) {
			self.ask(
				&TextPlace::shape(shape),
				"deleteText",
				json!({
					"textRange": { "type": "ALL" },
				}),
			);
		}
		if !text.is_empty() {
			self.insert(shape, text);
		}
		OK
	}

	/// Change the words of `replacement` wherever they are on `pages`, every
	/// layout and master being one too where none is named.
	pub fn replace(&mut self, pages: &[&str], replacement: &GoogleReplacement) {
		self.0.push(json!({ "replaceAllText": {
			"containsText": {
				"text": replacement.find,
				"matchCase": true,
				"searchByRegex": false,
			},
			"replaceText": replacement.text(),
			"pageObjectIds": pages,
		}}));
	}

	pub fn remove(&mut self, slide: &str) {
		self.0
			.push(json!({ "deleteObject": { "objectId": slide } }));
	}

	pub fn is_empty(&self) -> bool { self.0.is_empty() }

	pub fn into_requests(self) -> Vec<Json> { self.0 }
}

/// A shape, or a cell of a table.
struct TextPlace<'a> {
	object: &'a str,
	/// Its row and its column.
	cell: Option<(usize, usize)>,
}

impl<'a> TextPlace<'a> {
	fn shape(object: &'a str) -> Self { Self { object, cell: None } }
}
