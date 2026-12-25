//! [`DocsDraft`], a document read into what can be written to Google Docs.
use super::text::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// A document's words by paragraph and table, in order.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub(super) struct DocsDraft {
	/// What its frontmatter names it.
	pub title: Option<SmolStr>,
	pub blocks: Vec<DraftBlock>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub(super) enum DraftBlock {
	Paragraph(DraftParagraph),
	/// Its cells by row, each row as long as the longest.
	Table(Vec<Vec<DraftParagraph>>),
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub(super) struct DraftParagraph {
	pub kind: DraftKind,
	pub runs: Vec<DraftRun>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub(super) enum DraftKind {
	#[default]
	Normal,
	/// From 1 to 6.
	Heading(u8),
	Quote,
	/// A line of a block of code.
	Code,
	Item {
		/// Which list of the document, one within another being the same.
		list: usize,
		level: usize,
		/// Whether the outermost list counts.
		is_ordered: bool,
	},
	/// A line across the page.
	Rule,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub(super) struct DraftRun {
	pub text: String,
	pub mark: DraftMark,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub(super) struct DraftMark {
	pub is_bold: bool,
	pub is_italic: bool,
	pub is_struck: bool,
	pub is_code: bool,
	pub is_raised: bool,
	pub is_lowered: bool,
	pub link: Option<SmolStr>,
}

impl DraftParagraph {
	pub fn is_empty(&self) -> bool {
		self.runs.iter().all(|run| run.text.is_empty())
	}

	/// Add `text`, whose whitespace is one space wherever `is_flowing`.
	fn push(&mut self, text: &str, mark: &DraftMark, is_flowing: bool) {
		// a line begins with no space, and has one between its words
		let ends = self
			.runs
			.last()
			.and_then(|run| run.text.chars().last())
			.unwrap_or(TabText::BREAK);
		let mut is_spaced = matches!(ends, ' ' | TabText::BREAK);
		let text = text
			.chars()
			.filter(|letter| !Self::is_taken_out(*letter))
			.filter_map(|letter| match is_flowing && letter.is_whitespace() {
				true if letter == TabText::BREAK => {
					is_spaced = true;
					letter.xsome()
				}
				// one no line is broken at stays
				true if letter == '\u{a0}' => letter.xsome(),
				true if is_spaced => None,
				true => {
					is_spaced = true;
					' '.xsome()
				}
				false => {
					is_spaced = false;
					letter.xsome()
				}
			})
			.collect::<String>();
		if text.is_empty() {
			return;
		}
		match self.runs.last_mut() {
			Some(run) if run.mark == *mark => run.text.push_str(&text),
			_ => self.runs.push(DraftRun {
				text,
				mark: mark.clone(),
			}),
		}
	}

	/// What Google takes out of text put in without a word, which would leave
	/// every index after it wrong
	/// ([InsertTextRequest](https://developers.google.com/workspace/docs/api/reference/rest/v1/documents/request#inserttextrequest)).
	pub fn is_taken_out(letter: char) -> bool {
		matches!(
			letter,
			'\0'..='\u{8}' | '\u{c}'..='\u{1f}' | '\u{e000}'..='\u{f8ff}'
		)
	}

	/// With no space at the end of its line.
	fn trimmed(mut self) -> Self {
		while let Some(run) = self.runs.last_mut() {
			let kept = run.text.trim_end().len();
			run.text.truncate(kept);
			if kept > 0 {
				break;
			}
			self.runs.pop();
		}
		self
	}
}

impl DocsDraft {
	/// Read by whichever parser of `world` reads its media type.
	///
	/// # Errors
	/// Errors where [`MarkupDocument::parse`] does, and where it holds a
	/// picture.
	pub fn parse(world: &mut World, document: &MediaBytes) -> Result<Self> {
		let document = MarkupDocument::parse(world, document)?;
		if !document.attributes("src").is_empty() {
			bevybail!(
				"the document shows a picture, or other media, which is not \
				 written to Google Docs here: leave it out, or give its \
				 address as a link"
			);
		}
		let title = document
			.meta
			.title
			.as_deref()
			.map(str::trim)
			.filter(|title| !title.is_empty())
			.map(SmolStr::new);
		let blocks = document.with_tree(world, |world, root| {
			let mut reader = DraftReader::default();
			world.with_state::<NodeWalker, _>(|walker| {
				walker.walk(&mut reader, root)
			});
			reader.finish().xok()
		})?;
		Self { title, blocks }.xok()
	}

	/// [`parse`](Self::parse) in the world of `caller`, Markdown where no type
	/// is given.
	pub async fn of(
		caller: &AsyncEntity,
		document: &str,
		media_type: Option<MediaType>,
	) -> Result<Self> {
		let document = MediaBytes::new_string(
			media_type.unwrap_or(MediaType::Markdown),
			document.to_string(),
		);
		caller
			.world()
			.with(move |world: &mut World| Self::parse(world, &document))
			.await
	}

	/// How long it is and how it begins, for whoever consents to it.
	pub fn summary(&self) -> String {
		let words = self
			.blocks
			.iter()
			.flat_map(|block| match block {
				DraftBlock::Paragraph(paragraph) => {
					core::slice::from_ref(paragraph).iter().collect::<Vec<_>>()
				}
				DraftBlock::Table(rows) => rows.iter().flatten().collect(),
			})
			.map(|paragraph| {
				paragraph
					.runs
					.iter()
					.map(|run| run.text.as_str())
					.collect::<String>()
			})
			.collect::<Vec<_>>()
			.join(" ");
		let words = words.split_whitespace().collect::<Vec<_>>();
		match words.len() {
			0 => "empty".into(),
			count if count <= Self::SHOWN => {
				format!("{count} words: `{}`", words.join(" "))
			}
			count => format!(
				"{count} words beginning `{}`",
				words[..Self::SHOWN].join(" ")
			),
		}
	}

	/// The most words of it shown.
	const SHOWN: usize = 30;

	/// Whether it holds nothing to write.
	pub fn is_empty(&self) -> bool { self.blocks.is_empty() }
}

/// Reads a tree of elements into blocks.
#[derive(Default)]
struct DraftReader {
	blocks: Vec<DraftBlock>,
	/// The paragraph being read.
	line: Option<DraftParagraph>,
	/// The style of each inline element open, innermost last.
	marks: Vec<DraftMark>,
	/// What a block open makes of its words, innermost last.
	kinds: Vec<DraftKind>,
	/// Whether each list open counts, innermost last.
	lists: Vec<bool>,
	/// How many outermost lists have begun.
	list_count: usize,
	/// The rows of the table open, and how many are, one within another being
	/// read into the cell it is in.
	table: Vec<Vec<DraftParagraph>>,
	table_depth: usize,
}

impl DraftReader {
	fn finish(mut self) -> Vec<DraftBlock> {
		self.end_line();
		self.blocks
	}

	fn is_in_table(&self) -> bool { self.table_depth > 0 }

	fn kind(&self) -> DraftKind {
		match (self.kinds.last(), self.lists.first()) {
			(Some(kind), _) => *kind,
			(None, Some(is_ordered)) => DraftKind::Item {
				list: self.list_count,
				level: self.lists.len() - 1,
				is_ordered: *is_ordered,
			},
			(None, None) => DraftKind::Normal,
		}
	}

	fn end_line(&mut self) {
		let Some(line) = self.line.take() else {
			return;
		};
		// a cell ends its own
		if self.is_in_table() {
			self.line = Some(line);
			return;
		}
		let line = line.trimmed();
		if !line.is_empty() {
			self.blocks.push(DraftBlock::Paragraph(line));
		}
	}

	/// Begin a block of `kind`: a line of its own, or another line of the cell
	/// or of the item it is in.
	fn begin_block(&mut self, kind: Option<DraftKind>) {
		let is_item =
			kind.is_none() && !self.lists.is_empty() && self.kinds.is_empty();
		match &mut self.line {
			Some(line) if self.table_depth > 0 || is_item => {
				let has_words = !line.is_empty();
				let is_broken = line
					.runs
					.last()
					.is_some_and(|run| run.text.ends_with(TabText::BREAK));
				if has_words && !is_broken {
					*line = core::mem::take(line).trimmed();
					line.push(&TabText::BREAK.to_string(), &default(), false);
				}
			}
			_ => self.end_line(),
		}
		self.kinds.extend(kind);
	}

	fn push(&mut self, text: &str) {
		let kind = self.kind();
		let mark = self.marks.last().cloned().unwrap_or_default();
		// each line of code is a paragraph
		if kind == DraftKind::Code && !self.is_in_table() {
			for (index, line) in text.split('\n').enumerate() {
				if index > 0 {
					let line = self
						.line
						.take()
						.unwrap_or(DraftParagraph { kind, ..default() });
					self.blocks.push(DraftBlock::Paragraph(line));
				}
				self.line
					.get_or_insert_with(|| DraftParagraph { kind, ..default() })
					.push(line, &mark, false);
			}
			return;
		}
		// the space between two blocks is none of either
		if self.line.is_none() && text.trim().is_empty() {
			return;
		}
		self.line
			.get_or_insert_with(|| DraftParagraph { kind, ..default() })
			.push(text, &mark, true);
	}

	/// What an inline element makes of the words in it.
	fn mark(&self, view: &ElementView) -> Option<DraftMark> {
		let mut mark = self.marks.last().cloned().unwrap_or_default();
		match view.tag() {
			"strong" | "b" => mark.is_bold = true,
			"em" | "i" | "cite" | "var" | "dfn" => mark.is_italic = true,
			"del" | "s" => mark.is_struck = true,
			"code" | "kbd" | "samp" => mark.is_code = true,
			"sup" => (mark.is_raised, mark.is_lowered) = (true, false),
			"sub" => (mark.is_raised, mark.is_lowered) = (false, true),
			// one to a place in the page itself leads nowhere from there
			"a" => {
				let href = view.attribute_string("href");
				mark.link = (*Url::coerce(&href).scheme() != Scheme::None)
					.then(|| href.into());
			}
			_ => return None,
		}
		Some(mark)
	}

	fn is_mark(tag: &str) -> bool {
		matches!(
			tag,
			"strong"
				| "b" | "em" | "i"
				| "cite" | "var"
				| "dfn" | "del"
				| "s" | "code"
				| "kbd" | "samp"
				| "sup" | "sub"
				| "a"
		)
	}

	/// What the words of a block are, where it says.
	fn block_kind(tag: &str) -> Option<DraftKind> {
		match tag {
			"h1" => DraftKind::Heading(1),
			"h2" => DraftKind::Heading(2),
			"h3" => DraftKind::Heading(3),
			"h4" => DraftKind::Heading(4),
			"h5" => DraftKind::Heading(5),
			"h6" => DraftKind::Heading(6),
			"blockquote" => DraftKind::Quote,
			"pre" => DraftKind::Code,
			_ => return None,
		}
		.xsome()
	}

	fn is_inline(tag: &str) -> bool {
		Element::INLINE_ELEMENTS.contains(&tag)
			|| matches!(tag, "br" | "input" | "button" | "label")
	}
}

impl NodeVisitor for DraftReader {
	fn skips_hidden(&self) -> bool { true }

	fn visit_value(&mut self, _cx: &VisitContext, value: &Value) {
		self.push(&value.to_string());
	}

	fn visit_element(&mut self, _cx: &VisitContext, view: ElementView) {
		if let Some(mark) = self.mark(&view) {
			self.marks.push(mark);
			return;
		}
		let tag = view.tag();
		match tag {
			"br" => self.push(&TabText::BREAK.to_string()),
			"input" if view.is_checkbox() => {
				let is_checked = view.attribute("checked").is_some();
				self.push(if is_checked { "☑ " } else { "☐ " });
			}
			"hr" if !self.is_in_table() => {
				self.end_line();
				self.blocks.push(DraftBlock::Paragraph(DraftParagraph {
					kind: DraftKind::Rule,
					..default()
				}));
			}
			"table" => {
				if !self.is_in_table() {
					self.end_line();
				}
				self.table_depth += 1;
			}
			"tr" if self.table_depth == 1 => self.table.push(default()),
			"td" | "th" if self.table_depth == 1 => {
				self.line = Some(default());
				self.marks.push(DraftMark {
					is_bold: tag == "th",
					..default()
				});
			}
			"ul" | "ol" => {
				if !self.is_in_table() {
					self.end_line();
				}
				if self.lists.is_empty() {
					self.list_count += 1;
				}
				self.lists.push(tag == "ol");
			}
			"li" if !self.is_in_table() => self.end_line(),
			_ if Self::is_inline(tag) => {}
			_ => self.begin_block(Self::block_kind(tag)),
		}
	}

	fn leave_element(&mut self, _cx: &VisitContext, element: &Element) {
		let tag = element.tag();
		if Self::is_mark(tag) {
			self.marks.pop();
			return;
		}
		match tag {
			"table" => {
				self.table_depth -= 1;
				if self.is_in_table() {
					return;
				}
				self.line = None;
				let mut rows = core::mem::take(&mut self.table);
				rows.retain(|row| !row.is_empty());
				let width = rows.iter().map(Vec::len).max().unwrap_or(0);
				for row in &mut rows {
					row.resize(width, default());
				}
				if width > 0 {
					self.blocks.push(DraftBlock::Table(rows));
				}
			}
			"td" | "th" if self.table_depth == 1 => {
				self.marks.pop();
				let cell = self.line.take().unwrap_or_default().trimmed();
				if let Some(row) = self.table.last_mut() {
					row.push(DraftParagraph {
						kind: DraftKind::Normal,
						..cell
					});
				}
			}
			"ul" | "ol" => {
				self.lists.pop();
				if !self.is_in_table() {
					self.end_line();
				}
			}
			"li" => self.end_line(),
			_ if Self::is_inline(tag) => {}
			_ => {
				let is_own = Self::block_kind(tag).is_some();
				if is_own {
					self.kinds.pop();
				}
				// what follows it in an item is of the same item
				let is_item = !self.lists.is_empty() && self.kinds.is_empty();
				if is_own || !is_item {
					self.end_line();
				}
			}
		}
	}
}
