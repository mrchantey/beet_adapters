//! [`TabText`], a tab's words as Markdown.
use super::types::*;
use beet::prelude::*;

/// Reads a tab into the tree a page of it would be, which Beet's
/// [`MarkdownRenderer`] writes.
pub(super) struct TabText<'a> {
	tab: &'a WireDocumentTab,
	/// Each footnote met, its number and its id.
	footnotes: Vec<(SmolStr, SmolStr)>,
}

/// A node of that tree. Built and never parsed, so nothing a document says is
/// read as markup.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum TextNode {
	Element {
		tag: &'static str,
		/// The one attribute it has, ie a link's `href`.
		attribute: Option<(&'static str, SmolStr)>,
		children: Vec<TextNode>,
	},
	Text(String),
}

/// A paragraph of a list.
struct ListItem {
	level: usize,
	is_ordered: bool,
	children: Vec<TextNode>,
}

impl TextNode {
	fn new(tag: &'static str, children: Vec<TextNode>) -> Self {
		Self::Element {
			tag,
			attribute: None,
			children,
		}
	}

	fn link(url: SmolStr, children: Vec<TextNode>) -> Self {
		Self::Element {
			tag: "a",
			attribute: Some(("href", url)),
			children,
		}
	}

	fn spawn(self, world: &mut World, parent: Entity) {
		match self {
			Self::Text(text) => {
				world.spawn((ChildOf(parent), Value::Str(text.into())));
			}
			Self::Element {
				tag,
				attribute,
				children,
			} => {
				let entity =
					world.spawn((ChildOf(parent), Element::new(tag))).id();
				if let Some((name, value)) = attribute {
					world.spawn((
						AttributeOf::new(entity),
						Attribute::new(name),
						Value::Str(value),
					));
				}
				for child in children {
					child.spawn(world, entity);
				}
			}
		}
	}
}

impl<'a> TabText<'a> {
	/// The fonts words are taken for code by, there being no style for it.
	const MONOSPACE: [&'static str; 7] = [
		"Courier New",
		"Consolas",
		"Roboto Mono",
		"Source Code Pro",
		"Inconsolata",
		"JetBrains Mono",
		"Fira Code",
	];
	/// What stands in a run for anything but text
	/// ([TextRun](https://developers.google.com/workspace/docs/api/reference/rest/v1/documents#textrun)).
	const NO_TEXT: char = '\u{e907}';
	/// A line broken within its paragraph.
	pub const BREAK: char = '\u{b}';

	/// A tab's body and its footnotes as Markdown.
	pub fn to_markdown(
		tab: &'a WireDocumentTab,
		world: &mut World,
	) -> Result<String> {
		let root = world.spawn_empty().id();
		for node in Self::nodes(tab) {
			node.spawn(world, root);
		}
		let markdown = MarkdownRenderer::new()
			.render(&mut RenderContext::new(
				world,
				root,
				&RequestParts::default(),
			))
			.map_err(BevyError::from)
			.and_then(|text| text.as_utf8()?.trim().to_string().xok());
		world.entity_mut(root).despawn();
		markdown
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
				nodes.push(Self::list(&items, 0));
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

	/// The list of `items` at `level`, a deeper one within the item before it.
	fn list(items: &[ListItem], level: usize) -> TextNode {
		let mut children = Vec::<TextNode>::new();
		let mut index = 0;
		while let Some(item) = items.get(index) {
			if item.level <= level {
				children.push(TextNode::new("li", item.children.clone()));
				index += 1;
				continue;
			}
			let count = items[index..]
				.iter()
				.take_while(|item| item.level > level)
				.count();
			let nested = Self::list(&items[index..index + count], level + 1);
			match children.last_mut() {
				Some(TextNode::Element { children, .. }) => {
					children.push(nested)
				}
				_ => children.push(TextNode::new("li", vec![nested])),
			}
			index += count;
		}
		// one that begins deeper is as its first item of this level is
		let is_ordered = items
			.iter()
			.find(|item| item.level <= level)
			.is_some_and(|item| item.is_ordered);
		TextNode::new(if is_ordered { "ol" } else { "ul" }, children)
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
					.is_some_and(|run| Self::is_monospace(&run.text_style))
			})
	}

	fn is_monospace(style: &WireTextStyle) -> bool {
		Self::MONOSPACE
			.contains(&style.weighted_font_family.font_family.as_str())
	}

	/// Its text alone, as it stands.
	fn words(paragraph: &WireParagraph) -> String {
		paragraph
			.elements
			.iter()
			.filter_map(|element| element.text_run.as_ref())
			.map(|run| run.content.replace(Self::BREAK, "\n"))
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
		let text = |text: &str| TextNode::Text(Self::escape(text, false));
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
				nodes.extend(Self::run(run, opens));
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
		let described = object
			.map(|object| {
				let WireEmbeddedObject { title, description } =
					&object.embedded_object;
				format!("{title} {description}")
			})
			.unwrap_or_default();
		let words = match described.trim() {
			"" => "[picture]".to_string(),
			described => format!("[picture: {described}]"),
		};
		TextNode::Text(Self::escape(&words, false))
	}

	/// A run of one style, each line of it an element within those its style
	/// makes.
	fn run(run: &WireTextRun, opens: bool) -> Vec<TextNode> {
		let style = &run.text_style;
		let is_code = Self::is_monospace(style);
		let mut nodes = Vec::new();
		for (index, line) in run
			.content
			.trim_end_matches('\n')
			.split(Self::BREAK)
			.enumerate()
		{
			if index > 0 {
				nodes.push(TextNode::new("br", default()));
			}
			let line = line.replace(Self::NO_TEXT, "");
			if line.is_empty() {
				continue;
			}
			let mut node = match is_code {
				true => TextNode::new("code", vec![TextNode::Text(line)]),
				false => TextNode::Text(Self::escape(&line, opens)),
			};
			for (is_so, tag) in [
				(style.baseline_offset == "SUPERSCRIPT", "sup"),
				(style.baseline_offset == "SUBSCRIPT", "sub"),
				(style.strikethrough, "del"),
				(style.italic, "em"),
				(style.bold, "strong"),
			] {
				if is_so {
					node = TextNode::new(tag, vec![node]);
				}
			}
			if let Some(url) =
				style.link.as_ref().and_then(|link| link.url.as_ref())
			{
				node = TextNode::link(url.clone(), vec![node]);
			}
			nodes.push(node);
		}
		nodes
	}

	/// `text` with a backslash before each mark Markdown would take for its
	/// own, and none where it would not, since a passage to replace is named
	/// by the words read here.
	fn escape(text: &str, opens: bool) -> String {
		let mut written = String::with_capacity(text.len());
		// what makes a line a heading, a quote or an item of a list
		if opens {
			let start = text.trim_start();
			let word = start.split(' ').next().unwrap_or_default();
			let digits = word.trim_end_matches(['.', ')']);
			let is_number = digits.len() + 1 == word.len()
				&& !digits.is_empty()
				&& digits.chars().all(|digit| digit.is_ascii_digit());
			let is_mark = matches!(word, "-" | "+")
				|| word.starts_with('>')
				|| (!word.is_empty() && word.chars().all(|mark| mark == '#'));
			if is_mark {
				written.push('\\');
			}
			if is_number {
				written.push_str(digits);
				written.push('\\');
				return written + &Self::escape(&start[digits.len()..], false);
			}
		}
		let mut before = ' ';
		let mut rest = text.chars().peekable();
		while let Some(letter) = rest.next() {
			let next = rest.peek().copied().unwrap_or(' ');
			let is_marked = match letter {
				'\\' | '`' => true,
				'*' => !(before.is_whitespace() && next.is_whitespace()),
				// within a word it is a letter like any other
				'_' => !(before.is_alphanumeric() && next.is_alphanumeric()),
				'~' => before == '~' || next == '~',
				'<' => next.is_alphabetic() || "/!?".contains(next),
				// a link needs both, and one alone is only a bracket
				']' => "([:".contains(next),
				_ => false,
			};
			if is_marked {
				written.push('\\');
			}
			written.push(letter);
			before = letter;
		}
		written
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// What is written with no mark is read with none, and what would be one
	/// is told apart.
	#[beet::test]
	fn escapes_only_what_is_a_mark() {
		for (text, opens, escaped) in [
			("snake_case and 3 * 4", true, "snake_case and 3 * 4"),
			("2*3*4", true, r"2\*3\*4"),
			("_not so_", true, r"\_not so\_"),
			("{{name}} [draft]", true, "{{name}} [draft]"),
			("[a](b)", true, r"[a\](b)"),
			("# of cups", true, r"\# of cups"),
			("#1 of them", true, "#1 of them"),
			("- one", true, r"\- one"),
			("- one", false, "- one"),
			("1. one", true, r"1\. one"),
			("2026 was", true, "2026 was"),
			("a < b, <b>", true, r"a < b, \<b>"),
		] {
			TabText::escape(text, opens).as_str().xpect_eq(escaped);
		}
	}
}
