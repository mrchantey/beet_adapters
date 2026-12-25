//! [`SlideText`], a slide's words as Markdown.
use super::types::*;
use crate::editor::*;
use beet::prelude::*;

/// What a slide says.
pub(super) struct SlideText {
	/// The words of the first place for a title that has any.
	pub title: Option<String>,
	nodes: Vec<TextNode>,
}

impl SlideText {
	pub fn new(slide: &WirePage) -> Self {
		let mut title = None;
		let mut nodes = Vec::new();
		for element in slide.elements() {
			if title.is_none() && element.is_title() {
				title = element
					.shape
					.as_ref()
					.map(|shape| shape.text.plain().replace('\n', " "))
					.filter(|title| !title.is_empty());
				continue;
			}
			nodes.extend(Self::element(element));
		}
		Self { title, nodes }
	}

	/// Everything but the title.
	pub fn to_markdown(self, world: &mut World) -> Result<String> {
		TextNode::to_markdown(self.nodes, world)
	}

	fn element(element: &WirePageElement) -> Vec<TextNode> {
		let WirePageElement {
			title, description, ..
		} = element;
		let described = |kind: &str| {
			let words = TextNode::described(kind, title, description);
			vec![TextNode::new("p", vec![words])]
		};
		if let Some(shape) = &element.shape {
			return match element.place() {
				// says only which slide it is
				"SLIDE_NUMBER" => Vec::new(),
				_ => Self::blocks(&shape.text),
			};
		}
		if let Some(table) = &element.table {
			return vec![Self::table(table)];
		}
		if let Some(art) = &element.word_art {
			let words = TextNode::escape(&art.rendered_text, true);
			return vec![TextNode::new("p", vec![TextNode::Text(words)])];
		}
		if element.image.is_some() {
			return described("picture");
		}
		if element.video.is_some() {
			return described("video");
		}
		if element.sheets_chart.is_some() {
			return described("chart");
		}
		Vec::new()
	}

	fn blocks(text: &WireText) -> Vec<TextNode> {
		let mut blocks = Vec::new();
		for (marker, elements) in text.paragraphs() {
			let is_code = Self::is_code(&elements);
			if is_code && marker.bullet.is_none() {
				let line = elements
					.iter()
					.filter_map(|element| element.text_run.as_ref())
					.map(|run| run.content.replace(TextNode::BREAK, "\n"))
					.collect::<String>();
				blocks.push(TextBlock::Code(
					line.trim_end_matches('\n').to_string(),
				));
				continue;
			}
			let children = Self::inline(&elements, true);
			if let Some(bullet) = &marker.bullet {
				blocks.push(TextBlock::Item(
					bullet.list_id.clone(),
					ListItem {
						level: bullet.nesting_level,
						is_ordered: bullet.is_ordered(),
						children,
					},
				));
				continue;
			}
			blocks.push(TextBlock::Node(TextNode::new("p", children)));
		}
		TextNode::group(blocks)
	}

	/// Whether every word of a paragraph is in a font of code, the newline that
	/// ends it being judged only where it has none.
	fn is_code(elements: &[&WireTextElement]) -> bool {
		let is_blank = |element: &&&WireTextElement| {
			element
				.text_run
				.as_ref()
				.is_some_and(|run| run.content.trim().is_empty())
		};
		let is_mono = |element: &&WireTextElement| {
			element
				.text_run
				.as_ref()
				.is_some_and(|run| run.style.is_monospace())
		};
		let has_words = !elements.iter().all(|element| is_blank(&element));
		!elements.is_empty()
			&& elements
				.iter()
				.filter(|element| !has_words || !is_blank(element))
				.all(is_mono)
	}

	fn table(table: &WireTable) -> TextNode {
		let rows = table
			.table_rows
			.iter()
			.enumerate()
			.map(|(index, row)| {
				let tag = if index == 0 { "th" } else { "td" };
				// one that another spans is there, and empty
				let mut cells =
					vec![TextNode::new(tag, default()); table.columns];
				for cell in &row.table_cells {
					if let Some(held) =
						cells.get_mut(cell.location.column_index)
					{
						*held = TextNode::new(tag, Self::lines(&cell.text));
					}
				}
				TextNode::new("tr", cells)
			})
			.collect();
		TextNode::new("table", rows)
	}

	/// A cell's paragraphs as the lines of one.
	fn lines(text: &WireText) -> Vec<TextNode> {
		let mut nodes = Vec::new();
		for (marker, elements) in text.paragraphs() {
			let words = Self::inline(&elements, false);
			if !nodes.is_empty() {
				nodes.push(TextNode::new("br", default()));
			}
			// no list fits in a cell of Markdown
			if let Some(bullet) = &marker.bullet {
				let glyph = TextNode::escape(&bullet.glyph, false);
				nodes.push(TextNode::Text(format!("{glyph} ")));
			}
			nodes.extend(words);
		}
		nodes
	}

	fn inline(elements: &[&WireTextElement], in_block: bool) -> Vec<TextNode> {
		let mut nodes = Vec::new();
		for run in elements.iter().filter_map(|element| {
			element.text_run.as_ref().or(element.auto_text.as_ref())
		}) {
			TextNode::run(&mut nodes, &run.content, &run.style, in_block);
		}
		nodes
	}
}
