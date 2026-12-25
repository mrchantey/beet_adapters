//! [`TabText`], a tab's words as Markdown.
use super::types::*;
use crate::editor::*;
use beet::prelude::*;

/// Reads a tab into the tree a page of it would be, which Beet's
/// [`MarkdownRenderer`] writes.
pub(super) struct TabText<'a> {
	tab: &'a WireDocumentTab,
	/// Each footnote met, its number and its id.
	footnotes: Vec<(SmolStr, SmolStr)>,
}

impl<'a> TabText<'a> {
	/// A tab's body and its footnotes as Markdown.
	pub fn to_markdown(
		tab: &'a WireDocumentTab,
		world: &mut World,
	) -> Result<String> {
		TextNode::to_markdown(Self::nodes(tab), world)
	}

	fn nodes(tab: &'a WireDocumentTab) -> Vec<TextNode> {
		let mut this = Self {
			tab,
			footnotes: default(),
		};
		let mut nodes = this.blocks(&tab.body.content);
		// one footnote may name another
		let mut index = 0;
		while let Some((number, id)) = this.footnotes.get(index).cloned() {
			index += 1;
			let mut children = tab
				.footnotes
				.get(&id)
				.map(|note| this.lines(note))
				.unwrap_or_default();
			// a person's note begins with a space
			if let Some(TextNode::Text(text)) = children.first_mut() {
				*text = text.trim_start().to_string();
			}
			let mark = TextNode::Text(format!("[^{number}]: "));
			children.insert(0, mark);
			nodes.push(TextNode::new("p", children));
		}
		nodes
	}

	fn blocks(&mut self, content: &'a [WireBlock]) -> Vec<TextNode> {
		let mut nodes = Vec::new();
		let mut index = 0;
		while let Some(block) = content.get(index) {
			index += 1;
			if let Some(table) = &block.table {
				nodes.push(self.table(table));
				continue;
			}
			let Some(paragraph) = &block.paragraph else {
				continue;
			};
			// 1. a list is each paragraph in a row that is of it
			if let Some(bullet) = &paragraph.bullet {
				let mut items = vec![self.item(paragraph, bullet)];
				while let Some(next) =
					content.get(index).and_then(|next| next.paragraph.as_ref())
					&& let Some(held) = next
						.bullet
						.as_ref()
						.filter(|held| held.list_id == bullet.list_id)
				{
					items.push(self.item(next, held));
					index += 1;
				}
				nodes.push(TextNode::list(&items, 0));
				continue;
			}
			// 2. as is code
			if Self::is_code(paragraph) {
				let more = content[index..]
					.iter()
					.map_while(|block| block.paragraph.as_ref())
					.take_while(|next| {
						next.bullet.is_none() && Self::is_code(next)
					})
					.collect::<Vec<_>>();
				index += more.len();
				let code = core::iter::once(paragraph)
					.chain(more)
					.map(Self::words)
					.collect::<Vec<_>>()
					.join("\n");
				nodes.push(TextNode::new("pre", vec![TextNode::new(
					"code",
					vec![TextNode::Text(code)],
				)]));
				continue;
			}
			// 3. any other stands alone, an empty one being only a space
			let children = self.inline(paragraph, true);
			let has_words = children.iter().any(|node| match node {
				TextNode::Text(text) => !text.trim().is_empty(),
				TextNode::Element { tag, .. } => *tag != "br",
			});
			if has_words {
				let tag = Self::tag(&paragraph.paragraph_style);
				nodes.push(TextNode::new(tag, children));
			}
			let has_rule = paragraph
				.elements
				.iter()
				.any(|element| element.horizontal_rule.is_some());
			if has_rule {
				nodes.push(TextNode::new("hr", default()));
			}
		}
		nodes
	}

	/// By
	/// [NamedStyleType](https://developers.google.com/workspace/docs/api/reference/rest/v1/documents#namedstyletype).
	fn tag(style: &WireParagraphStyle) -> &'static str {
		match style.named_style_type.as_str() {
			"TITLE" | "HEADING_1" => "h1",
			"HEADING_2" => "h2",
			"HEADING_3" => "h3",
			"HEADING_4" => "h4",
			"HEADING_5" => "h5",
			"HEADING_6" => "h6",
			_ => "p",
		}
	}

	fn item(
		&mut self,
		paragraph: &'a WireParagraph,
		bullet: &WireBullet,
	) -> ListItem {
		let glyph = self
			.tab
			.lists
			.get(&bullet.list_id)
			.and_then(|list| {
				list.list_properties
					.nesting_levels
					.get(bullet.nesting_level)
			})
			.map(|level| level.glyph_type.as_str())
			.unwrap_or_default();
		ListItem {
			level: bullet.nesting_level,
			// one that does not count has a symbol in place of a type
			is_ordered: !matches!(
				glyph,
				"" | "GLYPH_TYPE_UNSPECIFIED" | "NONE"
			),
			children: self.inline(paragraph, true),
		}
	}

	fn table(&mut self, table: &'a WireTable) -> TextNode {
		let rows = table
			.table_rows
			.iter()
			.enumerate()
			.map(|(index, row)| {
				let tag = if index == 0 { "th" } else { "td" };
				let cells = row
					.table_cells
					.iter()
					.map(|cell| TextNode::new(tag, self.lines(cell)))
					.collect();
				TextNode::new("tr", cells)
			})
			.collect();
		TextNode::new("table", rows)
	}

	/// A segment's paragraphs as the lines of one, a table within it whole.
	fn lines(&mut self, segment: &'a WireSegment) -> Vec<TextNode> {
		let mut nodes = Vec::new();
		for block in &segment.content {
			if let Some(table) = &block.table {
				nodes.push(self.table(table));
			}
			let Some(paragraph) = &block.paragraph else {
				continue;
			};
			let words = self.inline(paragraph, false);
			if words.is_empty() {
				continue;
			}
			if !nodes.is_empty() {
				nodes.push(TextNode::new("br", default()));
			}
			nodes.extend(words);
		}
		nodes
	}

	/// Whether every word of it is in a font code is written in.
	fn is_code(paragraph: &WireParagraph) -> bool {
		!paragraph.elements.is_empty()
			&& paragraph.elements.iter().all(|element| {
				element
					.text_run
					.as_ref()
					.is_some_and(|run| run.text_style.is_monospace())
			})
	}

	/// Its text alone, as it stands.
	fn words(paragraph: &WireParagraph) -> String {
		paragraph
			.elements
			.iter()
			.filter_map(|element| element.text_run.as_ref())
			.map(|run| run.content.replace(TextNode::BREAK, "\n"))
			.collect::<String>()
			.trim_end_matches('\n')
			.to_string()
	}

	/// What is in a paragraph, `opens` being whether it begins a line of
	/// Markdown, where a `#` would be a heading.
	fn inline(
		&mut self,
		paragraph: &'a WireParagraph,
		opens: bool,
	) -> Vec<TextNode> {
		let mut nodes = Vec::new();
		let text = |text: &str| TextNode::Text(TextNode::escape(text, false));
		// one placed on the page is before the words it is placed by
		for id in &paragraph.positioned_object_ids {
			let object = self
				.tab
				.positioned_objects
				.get(id)
				.map(|object| &object.positioned_object_properties);
			nodes.push(Self::picture(object));
			nodes.push(TextNode::Text(" ".into()));
		}
		for element in &paragraph.elements {
			if let Some(run) = &element.text_run {
				let opens = opens && nodes.is_empty();
				nodes.extend(TextNode::run(
					&run.content,
					&run.text_style,
					opens,
				));
			} else if let Some(note) = &element.footnote_reference {
				let number = note.footnote_number.clone();
				nodes.push(TextNode::Text(format!("[^{number}]")));
				let named = (number, note.footnote_id.clone());
				if !self.footnotes.contains(&named) {
					self.footnotes.push(named);
				}
			} else if let Some(person) = &element.person {
				let WirePersonProperties { name, email } =
					&person.person_properties;
				let shown = name.as_ref().unwrap_or(email);
				nodes.push(TextNode::link(
					format!("mailto:{email}").into(),
					vec![text(shown)],
				));
			} else if let Some(link) = &element.rich_link {
				let WireRichLinkProperties { title, uri } =
					&link.rich_link_properties;
				nodes.push(TextNode::link(uri.clone(), vec![text(title)]));
			} else if let Some(date) = &element.date_element {
				nodes.push(text(&date.date_element_properties.display_text));
			} else if let Some(dropdown) = &element.dropdown {
				nodes.push(text(&dropdown.dropdown_properties.display_value));
			} else if let Some(picture) = &element.inline_object_element {
				let object = self
					.tab
					.inline_objects
					.get(&picture.inline_object_id)
					.map(|object| &object.inline_object_properties);
				nodes.push(Self::picture(object));
			} else if element.equation.is_some() {
				nodes.push(text("[equation]"));
			}
		}
		nodes
	}

	/// What a picture is said to show.
	fn picture(object: Option<&WireInlineObjectProperties>) -> TextNode {
		match object {
			Some(object) => TextNode::picture(
				&object.embedded_object.title,
				&object.embedded_object.description,
			),
			None => TextNode::picture("", ""),
		}
	}
}
