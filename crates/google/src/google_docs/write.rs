//! [`DocsWriter`], what is asked of Google to write a [`EditorDraft`].
//!
//! Every index is worked out here, which the revision a batch requires keeps
//! right, and by the
//! [rules](https://developers.google.com/workspace/docs/api/concepts/rules-behavior)
//! each request moves those after it by.
use super::types::*;
use crate::editor::*;
use beet::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// The requests of one tab, a batch at a time.
pub(super) struct DocsWriter {
	tab: SmolStr,
	/// Where the newline that ends the body is, words going in before it.
	end: usize,
	/// Whether the paragraph that newline ends has nothing in it.
	is_blank: bool,
	/// The cells still to be filled of the table the last batch put in, and
	/// where that begins.
	unfilled: Option<(usize, Vec<Vec<DraftParagraph>>)>,
	/// What is asked so far, whole batches first.
	batches: Vec<Vec<Json>>,
}

impl DocsWriter {
	/// What a paragraph is put back to its named style in. Not `*`, some of
	/// what that names being only read, nor `direction`, a language's own.
	const CLEARED: &'static str = "namedStyleType,alignment,lineSpacing,\
		spacingMode,spaceAbove,spaceBelow,indentFirstLine,indentStart,indentEnd,\
		borderBetween,borderTop,borderBottom,borderLeft,borderRight,shading,\
		keepLinesTogether,keepWithNext,avoidWidowAndOrphan";
	/// How far a quote stands in, in points.
	const QUOTE_INDENT: f32 = 36.0;

	/// Everything asked to write `blocks` at the end of `tab`. A table and what
	/// is in it cannot be of one batch
	/// ([Tables](https://developers.google.com/workspace/docs/api/how-tos/tables)),
	/// so there is one more than there are tables.
	pub fn append(
		tab: &WireTab,
		blocks: &[DraftBlock],
	) -> Result<Vec<Vec<Json>>> {
		let last = tab
			.document_tab
			.body
			.content
			.last()
			.ok_or_else(|| bevyhow!("Google gives a tab of no content"))?;
		let mut this = Self {
			tab: tab.tab_properties.tab_id.clone(),
			end: last.end_index.saturating_sub(1),
			is_blank: last.paragraph.as_ref().is_some_and(|paragraph| {
				paragraph.elements.iter().all(|element| {
					element
						.text_run
						.as_ref()
						.is_some_and(|run| run.content == "\n")
				})
			}),
			unfilled: None,
			batches: vec![default()],
		};
		// paragraphs in a row are put in as one text
		for group in blocks.chunk_by(|block, next| {
			matches!(
				(block, next),
				(DraftBlock::Paragraph(_), DraftBlock::Paragraph(_))
			)
		}) {
			this.fill_table();
			match &group[0] {
				DraftBlock::Table(rows) => this.insert_table(rows),
				DraftBlock::Paragraph(_) => {
					let paragraphs = group
						.iter()
						.filter_map(|block| match block {
							DraftBlock::Paragraph(paragraph) => Some(paragraph),
							DraftBlock::Table(_) => None,
						})
						.collect::<Vec<_>>();
					this.insert_paragraphs(&paragraphs);
				}
			}
		}
		this.fill_table();
		// words put in later would take the place of a rule at the end
		if let Some(DraftBlock::Paragraph(last)) = blocks.last()
			&& last.kind == DraftKind::Rule
		{
			this.is_blank = false;
			this.insert_paragraphs(&[&default()]);
		}
		this.batches.retain(|batch| !batch.is_empty());
		this.batches.xok()
	}

	fn ask(&mut self, request: Json) {
		if let Some(batch) = self.batches.last_mut() {
			batch.push(request);
		}
	}

	fn location(&self, index: usize) -> Json {
		json!({ "index": index, "tabId": self.tab })
	}

	fn range(&self, range: core::ops::Range<usize>) -> Json {
		json!({
			"startIndex": range.start,
			"endIndex": range.end,
			"tabId": self.tab,
		})
	}

	/// Put `paragraphs` in at the end, each its own whatever it lands beside.
	fn insert_paragraphs(&mut self, paragraphs: &[&DraftParagraph]) {
		// 1. their words, a newline before them ending what is there
		let lead = if self.is_blank { "" } else { "\n" };
		let begins = self.end + lead.len();
		let placed = PlacedText::new(paragraphs, begins);
		let text = format!("{lead}{}", placed.text);
		if !text.is_empty() {
			self.ask(json!({ "insertText": {
				"text": text, "location": self.location(self.end),
			}}));
		}
		// 2. nothing of what they were put beside
		self.clear(begins..placed.end + 1, false);
		// 3. what each is
		for (paragraph, place) in paragraphs.iter().zip(&placed.places) {
			self.style_paragraph(paragraph.kind, place.whole());
			for (mark, range) in paragraph.marks(place) {
				self.style_text(&mark, range);
			}
		}
		// 4. the lists, the last first since making one takes its tabs out
		for PlacedList { range, is_ordered } in &placed.lists {
			let preset = match is_ordered {
				true => "NUMBERED_DECIMAL_ALPHA_ROMAN",
				false => "BULLET_DISC_CIRCLE_SQUARE",
			};
			let range = self.range(range.clone());
			self.ask(json!({ "createParagraphBullets": {
				"range": range, "bulletPreset": preset,
			}}));
		}
		let tabs = placed
			.places
			.iter()
			.map(|place| place.words - place.start)
			.sum::<usize>();
		self.end = placed.end - tabs;
		self.is_blank = paragraphs.last().is_some_and(|last| last.is_empty());
	}

	/// Take from a range every style and bullet it came by from its neighbors.
	fn clear(&mut self, range: core::ops::Range<usize>, is_in_table: bool) {
		let range = self.range(range);
		// a table refuses the last
		let fields = match is_in_table {
			true => Self::CLEARED.to_string(),
			false => format!("{},pageBreakBefore", Self::CLEARED),
		};
		self.ask(json!({ "deleteParagraphBullets": { "range": range } }));
		self.ask(json!({ "updateParagraphStyle": {
			"range": range,
			"paragraphStyle": { "namedStyleType": "NORMAL_TEXT" },
			"fields": fields,
		}}));
		// a link that goes leaves the style of the text before it, so it goes
		// first
		for fields in ["link", "*"] {
			self.ask(json!({ "updateTextStyle": {
				"range": range, "textStyle": {}, "fields": fields,
			}}));
		}
	}

	fn style_paragraph(
		&mut self,
		kind: DraftKind,
		range: core::ops::Range<usize>,
	) {
		let points =
			|magnitude: f32| json!({ "magnitude": magnitude, "unit": "PT" });
		let (style, fields) = match kind {
			DraftKind::Heading(level) => (
				json!({ "namedStyleType": format!("HEADING_{level}") }),
				"namedStyleType",
			),
			DraftKind::Quote => {
				let indent = points(Self::QUOTE_INDENT);
				(
					json!({ "indentStart": indent, "indentFirstLine": indent }),
					"indentStart,indentFirstLine",
				)
			}
			// there is no request that puts a rule in, and a border is a line
			// across the page too
			DraftKind::Rule => (
				json!({ "borderBottom": {
					"color": { "color": { "rgbColor": {
						"red": 0.5, "green": 0.5, "blue": 0.5,
					}}},
					"width": points(1.0),
					"padding": points(1.0),
					"dashStyle": "SOLID",
				}}),
				"borderBottom",
			),
			DraftKind::Normal | DraftKind::Code | DraftKind::Item { .. } => {
				return;
			}
		};
		let range = self.range(range);
		self.ask(json!({ "updateParagraphStyle": {
			"range": range, "paragraphStyle": style, "fields": fields,
		}}));
	}

	fn style_text(&mut self, mark: &DraftMark, range: core::ops::Range<usize>) {
		if range.is_empty() {
			return;
		}
		let Some((style, fields)) = mark.as_style() else {
			return;
		};
		let range = self.range(range);
		self.ask(json!({ "updateTextStyle": {
			"range": range, "textStyle": style, "fields": fields,
		}}));
	}

	/// Put an empty table in at the end, which ends the batch.
	fn insert_table(&mut self, rows: &[Vec<DraftParagraph>]) {
		let columns = rows.first().map(Vec::len).unwrap_or_default();
		let location = self.location(self.end);
		self.ask(json!({ "insertTable": {
			"rows": rows.len(), "columns": columns, "location": location,
		}}));
		// a newline goes in before it
		let start = self.end + 1;
		self.unfilled = Some((start, rows.to_vec()));
		self.end = start + 2 + rows.len() * (1 + 2 * columns);
		self.is_blank = true;
		self.batches.push(default());
	}

	/// Fill the table the batch before put in, its last cell first.
	fn fill_table(&mut self) {
		let Some((start, rows)) = self.unfilled.take() else {
			return;
		};
		// the paragraph after it is what that before it was
		self.clear(self.end..self.end + 1, false);
		for (row, cells) in rows.iter().enumerate().rev() {
			for (column, cell) in cells.iter().enumerate().rev() {
				let index =
					start + 3 + row * (1 + 2 * cells.len()) + 2 * column;
				let text = cell
					.runs
					.iter()
					.map(|run| run.text.as_str())
					.collect::<String>();
				let len = DraftParagraph::len(&text);
				let location = self.location(index);
				if !text.is_empty() {
					self.ask(json!({ "insertText": {
						"text": text, "location": location,
					}}));
				}
				self.clear(index..index + len + 1, true);
				for (mark, range) in PlacedText::new(&[cell], index)
					.places
					.iter()
					.flat_map(|place| cell.marks(place))
				{
					self.style_text(&mark, range);
				}
				self.end += len;
			}
		}
	}
}

impl EditorDraft {
	/// How long it is and how it begins, for whoever consents to it.
	pub fn summary(&self) -> String {
		DraftParagraph::summary(self.blocks.iter().flat_map(
			|block| match block {
				DraftBlock::Paragraph(paragraph) => {
					core::slice::from_ref(paragraph).iter().collect::<Vec<_>>()
				}
				DraftBlock::Table(rows) => rows.iter().flatten().collect(),
			},
		))
	}

	/// Whether it holds nothing to write.
	pub fn is_empty(&self) -> bool { self.blocks.is_empty() }
}
