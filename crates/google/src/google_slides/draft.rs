//! [`SlideDraft`], a slide read into what can be written.
use crate::editor::*;
use beet::prelude::*;

/// A slide to make.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub(super) struct SlideDraft {
	/// Empty for none.
	pub title: String,
	pub body: SlideBody,
	/// Plain text, empty for none.
	pub notes: String,
	/// The name of the layout it is made of, found by what is on the slide
	/// where left out.
	pub layout: Option<SmolStr>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub(super) enum SlideBody {
	#[default]
	Empty,
	Words(Vec<DraftParagraph>),
	/// Its cells by row, each row as long as the longest.
	Table(Vec<Vec<DraftParagraph>>),
}

impl SlideDraft {
	/// `text` as plain text can be put in, without what Google would take out
	/// itself.
	pub fn plain(text: &str) -> String {
		text.replace("\r\n", "\n")
			.chars()
			.filter(|letter| !DraftParagraph::is_taken_out(*letter))
			.collect::<String>()
			.trim()
			.to_string()
	}

	/// A title, on one line.
	pub fn heading(text: &str) -> String {
		Self::plain(text)
			.split_whitespace()
			.collect::<Vec<_>>()
			.join(" ")
	}

	/// What is on it, for whoever consents to it.
	pub fn summary(&self) -> String {
		let title = match self.title.as_str() {
			"" => "no title".to_string(),
			title => format!("`{title}`"),
		};
		let body = match &self.body {
			SlideBody::Empty => String::new(),
			SlideBody::Words(paragraphs) => {
				format!(", {}", DraftParagraph::summary(paragraphs))
			}
			SlideBody::Table(rows) => format!(
				", a table of {}",
				DraftParagraph::summary(rows.iter().flatten())
			),
		};
		let notes = match self.notes.as_str() {
			"" => String::new(),
			notes => format!(", noting `{notes}`"),
		};
		format!("{title}{body}{notes}")
	}
}

impl SlideBody {
	/// What of `draft` a slide can hold.
	///
	/// # Errors
	/// Errors for a table beside anything else, there being one place for
	/// either, and for a line across the page.
	pub fn new(draft: EditorDraft) -> Result<Self> {
		let mut blocks = draft.blocks;
		if let [DraftBlock::Table(rows)] = blocks.as_mut_slice() {
			return Self::Table(core::mem::take(rows)).xok();
		}
		let paragraphs = blocks
			.into_iter()
			.map(|block| match block {
				DraftBlock::Table(_) => bevybail!(
					"a slide holds words or one table, and not both: give the \
					 table a slide of its own"
				),
				DraftBlock::Paragraph(paragraph) => Self::paragraph(paragraph),
			})
			.collect::<Result<Vec<_>>>()?;
		match paragraphs.is_empty() {
			true => Self::Empty,
			false => Self::Words(paragraphs),
		}
		.xok()
	}

	/// `paragraph` as text of a slide can be, which has a style and no kind.
	fn paragraph(mut paragraph: DraftParagraph) -> Result<DraftParagraph> {
		let mark: fn(&mut DraftMark) = match paragraph.kind {
			DraftKind::Heading(_) => |mark| mark.is_bold = true,
			DraftKind::Quote => |mark| mark.is_italic = true,
			DraftKind::Rule => bevybail!(
				"a slide has no line across it: give what follows the line a \
				 slide of its own"
			),
			DraftKind::Normal | DraftKind::Code | DraftKind::Item { .. } => {
				return paragraph.xok();
			}
		};
		paragraph.kind = DraftKind::Normal;
		for run in &mut paragraph.runs {
			mark(&mut run.mark);
		}
		paragraph.xok()
	}
}
