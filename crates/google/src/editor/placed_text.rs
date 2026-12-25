//! [`PlacedText`], where each paragraph of a draft comes to be.
use super::draft::*;
use super::text_style::*;
use beet::prelude::*;
use core::ops::Range;

/// Paragraphs as the one text put in, and where each is once it is. Every index
/// counts UTF-16, as Google does, and the tabs each item of a list begins with
/// are of it until the list is made.
pub(crate) struct PlacedText {
	pub text: String,
	pub places: Vec<PlacedParagraph>,
	/// The lists to make, last first, since making one takes the tabs its items
	/// begin with out and so moves all after it.
	pub lists: Vec<PlacedList>,
	/// Where the newline after the last is.
	pub end: usize,
}

pub(crate) struct PlacedParagraph {
	/// Where it begins, its tabs before its words.
	pub start: usize,
	pub words: usize,
	/// Where the newline that ends it is.
	pub end: usize,
}

pub(crate) struct PlacedList {
	pub range: Range<usize>,
	pub is_ordered: bool,
}

impl PlacedText {
	/// `paragraphs`, a newline between two, the first at `begins`.
	pub fn new(paragraphs: &[&DraftParagraph], begins: usize) -> Self {
		let mut text = String::new();
		let mut index = begins;
		let mut places = Vec::<PlacedParagraph>::new();
		// 1. a level is as many tabs
		for paragraph in paragraphs {
			if !places.is_empty() {
				text.push('\n');
				index += 1;
			}
			let start = index;
			let level = match paragraph.kind {
				DraftKind::Item { level, .. } => level,
				_ => 0,
			};
			text.push_str(&"\t".repeat(level));
			index += level;
			let words = index;
			for run in &paragraph.runs {
				text.push_str(&run.text);
				index += DraftParagraph::len(&run.text);
			}
			places.push(PlacedParagraph {
				start,
				words,
				end: index,
			});
		}
		// 2. a list is every item in a row that is of it
		let mut lists = Vec::new();
		let mut upper = paragraphs.len();
		while upper > 0 {
			let Some((list, is_ordered)) = paragraphs[upper - 1].list() else {
				upper -= 1;
				continue;
			};
			let count = paragraphs[..upper]
				.iter()
				.rev()
				.take_while(|paragraph| {
					paragraph.list().is_some_and(|(other, _)| other == list)
				})
				.count();
			let lower = upper - count;
			lists.push(PlacedList {
				range: places[lower].start..places[upper - 1].end + 1,
				is_ordered,
			});
			upper = lower;
		}
		Self {
			text,
			places,
			lists,
			end: index,
		}
	}
}

impl PlacedParagraph {
	/// All of it, the newline that ends it too.
	pub fn whole(&self) -> Range<usize> { self.start..self.end + 1 }
}

impl DraftParagraph {
	/// How Google counts text.
	pub fn len(text: &str) -> usize { text.encode_utf16().count() }

	/// The list it is of, and whether that counts.
	fn list(&self) -> Option<(usize, bool)> {
		match self.kind {
			DraftKind::Item {
				list, is_ordered, ..
			} => Some((list, is_ordered)),
			_ => None,
		}
	}

	/// The style of each run of it, and where that is.
	pub fn marks(
		&self,
		place: &PlacedParagraph,
	) -> Vec<(DraftMark, Range<usize>)> {
		// its newline too, or an empty line of code would be none
		if self.kind == DraftKind::Code {
			let mark = DraftMark {
				is_code: true,
				..default()
			};
			return vec![(mark, place.whole())];
		}
		let mut start = place.words;
		self.runs
			.iter()
			.map(|run| {
				let range = start..start + Self::len(&run.text);
				start = range.end;
				(run.mark.clone(), range)
			})
			.collect()
	}
}
