//! [`TextNode`], what an editor holds as Markdown.
use super::text_style::*;
use beet::prelude::*;

/// A node of the tree a page of it would be, which Beet's [`MarkdownRenderer`]
/// writes. Built and never parsed, so nothing it says is read as markup.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TextNode {
	Element {
		tag: &'static str,
		/// The one attribute it has, ie a link's `href`.
		attribute: Option<(&'static str, SmolStr)>,
		children: Vec<TextNode>,
	},
	Text(String),
}

/// A block of what an editor holds, before those of one list, or of one piece
/// of code, are brought together.
pub(crate) enum TextBlock {
	Node(TextNode),
	/// An item of the list of this id.
	Item(SmolStr, ListItem),
	/// A line of code.
	Code(String),
}

/// A paragraph of a list.
pub(crate) struct ListItem {
	pub level: usize,
	pub is_ordered: bool,
	pub children: Vec<TextNode>,
}

impl TextNode {
	/// What stands in a run of Docs for anything but text
	/// ([TextRun](https://developers.google.com/workspace/docs/api/reference/rest/v1/documents#textrun)).
	const NO_TEXT: char = '\u{e907}';
	/// A line broken within its paragraph.
	pub const BREAK: char = '\u{b}';

	/// `nodes` as Markdown.
	pub fn to_markdown(nodes: Vec<Self>, world: &mut World) -> Result<String> {
		let root = world.spawn_empty().id();
		for node in nodes {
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

	/// `blocks` in order, a list being each item in a row that is of it, and
	/// code each line in a row.
	pub fn group(blocks: Vec<TextBlock>) -> Vec<Self> {
		let mut nodes = Vec::new();
		let mut blocks = blocks.into_iter().peekable();
		while let Some(block) = blocks.next() {
			match block {
				TextBlock::Node(node) => nodes.push(node),
				TextBlock::Item(list, item) => {
					let mut items = vec![item];
					while let Some(TextBlock::Item(_, item)) = blocks.next_if(
						|next| matches!(next, TextBlock::Item(other, _) if *other == list),
					) {
						items.push(item);
					}
					nodes.push(Self::list(&items, 0));
				}
				TextBlock::Code(line) => {
					let mut lines = vec![line];
					while let Some(TextBlock::Code(line)) = blocks
						.next_if(|next| matches!(next, TextBlock::Code(_)))
					{
						lines.push(line);
					}
					let code = Self::Text(lines.join("\n"));
					let code = Self::new("code", vec![code]);
					nodes.push(Self::new("pre", vec![code]));
				}
			}
		}
		nodes
	}

	/// The list of `items` at `level`, a deeper one within the item before it.
	fn list(items: &[ListItem], level: usize) -> Self {
		let mut children = Vec::<Self>::new();
		let mut index = 0;
		while let Some(item) = items.get(index) {
			if item.level <= level {
				children.push(Self::new("li", item.children.clone()));
				index += 1;
				continue;
			}
			let count = items[index..]
				.iter()
				.take_while(|item| item.level > level)
				.count();
			let nested = Self::list(&items[index..index + count], level + 1);
			match children.last_mut() {
				Some(Self::Element { children, .. }) => children.push(nested),
				_ => children.push(Self::new("li", vec![nested])),
			}
			index += count;
		}
		// one that begins deeper is as its first item of this level is
		let is_ordered = items
			.iter()
			.find(|item| item.level <= level)
			.is_some_and(|item| item.is_ordered);
		Self::new(if is_ordered { "ol" } else { "ul" }, children)
	}

	/// What is no text, ie a `picture`, by the words that describe it.
	pub fn described(kind: &str, title: &str, description: &str) -> Self {
		let words = format!("{title} {description}");
		let words = match words.trim() {
			"" => format!("[{kind}]"),
			words => format!("[{kind}: {words}]"),
		};
		Self::Text(Self::escape(&words, false))
	}

	/// Put a run of one style after `nodes`, each line of it an element within
	/// those its style makes. `in_block` is whether a line of its own is one of
	/// Markdown too, as it is not in a table.
	pub fn run(
		nodes: &mut Vec<Self>,
		content: &str,
		style: &WireTextStyle,
		in_block: bool,
	) {
		let is_code = style.is_monospace();
		for (index, line) in content
			.trim_end_matches('\n')
			.split(Self::BREAK)
			.enumerate()
		{
			if index > 0 {
				nodes.push(Self::new("br", default()));
			}
			let line = line.replace(Self::NO_TEXT, "");
			if line.is_empty() {
				continue;
			}
			let opens = in_block
				&& nodes.last().is_none_or(|last| {
					matches!(last, Self::Element { tag: "br", .. })
				});
			let mut node = match is_code {
				true => Self::new("code", vec![Self::Text(line)]),
				false => Self::Text(Self::escape(&line, opens)),
			};
			for (is_so, tag) in [
				(style.baseline_offset == "SUPERSCRIPT", "sup"),
				(style.baseline_offset == "SUBSCRIPT", "sub"),
				(style.strikethrough, "del"),
				(style.italic, "em"),
				(style.bold, "strong"),
			] {
				if is_so {
					node = Self::new(tag, vec![node]);
				}
			}
			if let Some(url) =
				style.link.as_ref().and_then(|link| link.url.as_ref())
			{
				node = Self::link(url.clone(), vec![node]);
			}
			nodes.push(node);
		}
	}

	/// `text` with a backslash before each mark Markdown would take for its
	/// own, and none where it would not, since a passage to replace is named
	/// by the words read here.
	pub fn escape(text: &str, opens: bool) -> String {
		let mut written = String::with_capacity(text.len());
		// what makes a line a heading, a quote, an item of a list or a rule
		if opens {
			let start = text.trim_start();
			let line = start.trim_end();
			let is_rule = line.len() > 1
				&& ['-', '=']
					.iter()
					.any(|mark| line.chars().all(|letter| letter == *mark));
			let word = start.split(' ').next().unwrap_or_default();
			let digits = word.trim_end_matches(['.', ')']);
			let is_number = digits.len() + 1 == word.len()
				&& !digits.is_empty()
				&& digits.chars().all(|digit| digit.is_ascii_digit());
			let is_mark = matches!(word, "-" | "+")
				|| is_rule || word.starts_with('>')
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

	pub fn new(tag: &'static str, children: Vec<TextNode>) -> Self {
		Self::Element {
			tag,
			attribute: None,
			children,
		}
	}

	pub fn link(url: SmolStr, children: Vec<TextNode>) -> Self {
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
			("---", true, r"\---"),
			("==", true, r"\=="),
			("--all", true, "--all"),
			("2026 was", true, "2026 was"),
			("a < b, <b>", true, r"a < b, \<b>"),
		] {
			TextNode::escape(text, opens).as_str().xpect_eq(escaped);
		}
	}

	/// Each line of a paragraph begins one of Markdown, whichever run it is
	/// of, and none does in a table.
	#[beet::test]
	fn escapes_where_a_line_begins() {
		let style = WireTextStyle::default();
		for (in_block, words) in [
			(true, ["one", "br", r"\- two", "- three", "br", r"\--"]),
			(false, ["one", "br", "- two", "- three", "br", "--"]),
		] {
			let mut nodes = Vec::new();
			for content in ["one\u{b}", "- two", "- three\u{b}--\n"] {
				TextNode::run(&mut nodes, content, &style, in_block);
			}
			nodes
				.iter()
				.map(|node| match node {
					TextNode::Text(text) => text.as_str(),
					TextNode::Element { tag, .. } => *tag,
				})
				.collect::<Vec<_>>()
				.xpect_eq(words.to_vec());
		}
	}
}
