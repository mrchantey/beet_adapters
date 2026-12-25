//! What the Slides api gives, as its
//! [reference](https://developers.google.com/workspace/slides/api/reference/rest/v1/presentations)
//! has it, only what is read here.
use crate::editor::*;
use beet::prelude::*;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WirePresentation {
	pub presentation_id: SmolStr,
	pub title: String,
	/// Given to somebody who may edit it alone.
	pub revision_id: Option<SmolStr>,
	pub slides: Vec<WirePage>,
	pub layouts: Vec<WirePage>,
	pub masters: Vec<WirePage>,
}

/// A slide, a layout, a master or a slide's notes.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WirePage {
	pub object_id: SmolStr,
	pub page_elements: Vec<WirePageElement>,
	pub slide_properties: WireSlideProperties,
	pub layout_properties: WireLayoutProperties,
	pub notes_properties: WireNotesProperties,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireSlideProperties {
	pub layout_object_id: SmolStr,
	pub master_object_id: SmolStr,
	pub notes_page: Option<Box<WirePage>>,
	/// Passed over as it is presented.
	pub is_skipped: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireLayoutProperties {
	pub master_object_id: SmolStr,
	pub name: SmolStr,
	pub display_name: SmolStr,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireNotesProperties {
	/// The shape the notes are in, which writing to it makes where there is
	/// none.
	pub speaker_notes_object_id: SmolStr,
}

/// One of what it may hold, or of a kind that says nothing, ie a line.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WirePageElement {
	pub object_id: SmolStr,
	/// With `description`, its alt text.
	pub title: String,
	pub description: String,
	pub element_group: Option<WireGroup>,
	pub shape: Option<WireShape>,
	pub table: Option<WireTable>,
	pub word_art: Option<WireWordArt>,
	pub image: Option<WireMedia>,
	pub video: Option<WireMedia>,
	pub sheets_chart: Option<WireMedia>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(super) struct WireGroup {
	pub children: Vec<WirePageElement>,
}

/// Nothing of it is read but that it is there.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(super) struct WireMedia {}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireWordArt {
	pub rendered_text: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(super) struct WireShape {
	pub text: WireText,
	pub placeholder: Option<WirePlaceholder>,
}

/// The place of its layout a shape was made for.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(super) struct WirePlaceholder {
	/// A
	/// [Type](https://developers.google.com/workspace/slides/api/reference/rest/v1/presentations.pages/other#type_3)
	#[serde(rename = "type")]
	pub kind: SmolStr,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireTable {
	pub columns: usize,
	pub table_rows: Vec<WireRow>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireRow {
	pub table_cells: Vec<WireCell>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(super) struct WireCell {
	/// Where it is, since one that another spans is left out.
	pub location: WireCellLocation,
	pub text: WireText,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireCellLocation {
	pub column_index: usize,
}

/// The text of a shape or of a cell, each paragraph's marker before its runs.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireText {
	pub text_elements: Vec<WireTextElement>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireTextElement {
	pub paragraph_marker: Option<WireMarker>,
	pub text_run: Option<WireRun>,
	/// What stands for something else, ie the slide's number.
	pub auto_text: Option<WireRun>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(super) struct WireMarker {
	pub bullet: Option<WireBullet>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireBullet {
	pub list_id: SmolStr,
	pub nesting_level: usize,
	/// As it is shown.
	pub glyph: SmolStr,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(super) struct WireRun {
	pub content: String,
	pub style: WireTextStyle,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireThumbnail {
	pub content_url: SmolStr,
}

/// What a batch came to.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireWritten {
	/// One for each request, in their order.
	pub replies: Vec<WireReply>,
	pub write_control: WireWriteControl,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireWriteControl {
	/// The revision the presentation has since.
	pub required_revision_id: Option<SmolStr>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireReply {
	pub replace_all_text: WireReplaced,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireReplaced {
	/// Left out for none.
	pub occurrences_changed: usize,
}

impl WirePresentation {
	/// The slide of this id, and how many are before it.
	///
	/// # Errors
	/// Errors where there is none.
	pub fn slide(&self, id: &str) -> Result<(usize, &WirePage)> {
		self.slides
			.iter()
			.enumerate()
			.find(|(_, slide)| slide.object_id == id)
			.ok_or_else(|| {
				bevyhow!(
					"`{}` has no slide `{id}`: `google_slides/read` gives the \
					 id of each",
					self.title
				)
			})
	}
}

impl WirePage {
	/// Every element on it, one in a group too, in the order Google gives them.
	pub fn elements(&self) -> Vec<&WirePageElement> {
		fn walk<'a>(
			elements: &'a [WirePageElement],
			found: &mut Vec<&'a WirePageElement>,
		) {
			for element in elements {
				match &element.element_group {
					Some(group) => walk(&group.children, found),
					None => found.push(element),
				}
			}
		}
		let mut found = Vec::new();
		walk(&self.page_elements, &mut found);
		found
	}

	/// The text of each shape and cell on it.
	pub fn texts(&self) -> Vec<&WireText> {
		self.elements()
			.into_iter()
			.flat_map(|element| {
				let cells = element
					.table
					.iter()
					.flat_map(|table| &table.table_rows)
					.flat_map(|row| &row.table_cells)
					.map(|cell| &cell.text);
				element.shape.iter().map(|shape| &shape.text).chain(cells)
			})
			.collect()
	}

	/// The notes to its speaker, none where there is no shape for them yet.
	pub fn notes(&self) -> Option<&WireText> {
		let notes = self.slide_properties.notes_page.as_ref()?;
		let id = &notes.notes_properties.speaker_notes_object_id;
		notes
			.elements()
			.into_iter()
			.find(|element| element.object_id == *id)
			.and_then(|element| element.shape.as_ref())
			.map(|shape| &shape.text)
	}

	/// Whether `text` is all its speaker is told.
	pub fn has_notes(&self, text: &str) -> bool {
		self.notes().map(WireText::plain).unwrap_or_default() == text
	}
}

impl WirePageElement {
	/// What it is a place for, empty where it is none.
	pub fn place(&self) -> &str {
		self.shape
			.as_ref()
			.and_then(|shape| shape.placeholder.as_ref())
			.map(|place| place.kind.as_str())
			.unwrap_or_default()
	}

	pub fn is_title(&self) -> bool {
		matches!(self.place(), "TITLE" | "CENTERED_TITLE")
	}
}

impl WireText {
	/// Its text alone, as it stands.
	pub fn plain(&self) -> String {
		self.text_elements
			.iter()
			.filter_map(|element| {
				element.text_run.as_ref().or(element.auto_text.as_ref())
			})
			.map(|run| run.content.replace(TextNode::BREAK, "\n"))
			.collect::<String>()
			.trim_end_matches('\n')
			.to_string()
	}

	/// Whether it has nothing but the newline each text ends in.
	pub fn is_empty(&self) -> bool {
		self.text_elements
			.iter()
			.filter_map(|element| element.text_run.as_ref())
			.all(|run| matches!(run.content.as_str(), "" | "\n"))
	}

	/// The marker of each paragraph and what is in it.
	pub fn paragraphs(&self) -> Vec<(&WireMarker, Vec<&WireTextElement>)> {
		let mut paragraphs = Vec::<(&WireMarker, Vec<&WireTextElement>)>::new();
		for element in &self.text_elements {
			if let Some(marker) = &element.paragraph_marker {
				paragraphs.push((marker, default()));
			} else if let Some((_, held)) = paragraphs.last_mut() {
				held.push(element);
			}
		}
		paragraphs
	}

	/// What words may be looked for in: each paragraph, what stands for
	/// something else being no word.
	pub fn passages(&self) -> Vec<String> {
		self.paragraphs()
			.into_iter()
			.map(|(_, elements)| {
				elements
					.iter()
					.map(|element| match &element.text_run {
						Some(run) => run.content.as_str(),
						None => "\0",
					})
					.collect::<String>()
			})
			.collect()
	}
}

impl WireBullet {
	/// Whether it counts, told by what is shown: `1.`, `b)` or `iv.` and never
	/// a symbol, which may be a letter alone.
	pub fn is_ordered(&self) -> bool {
		self.glyph.chars().count() > 1
			&& self.glyph.chars().any(char::is_alphanumeric)
	}
}
