//! [`Passages`], the words of a document by where they are.
use super::types::*;
use beet::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// Every paragraph of a document read with its suggestions inline, as only
/// then are its indexes those a write goes by.
pub(super) struct Passages(Vec<PassageParagraph>);

struct PassageParagraph {
	tab: SmolStr,
	/// Empty for the body.
	segment: SmolStr,
	/// What is suggested to go or to come among it.
	text: String,
	/// The same without what is suggested to come, as a reader has it.
	read: String,
	/// Where in `text` a suggestion is.
	suggested: Vec<core::ops::Range<usize>>,
	/// Where in `text` each run begins, and its index.
	runs: Vec<(usize, usize)>,
}

impl Passages {
	/// The words of `tab` alone, else of every tab.
	///
	/// # Errors
	/// Errors where the document has no such tab.
	pub fn new(document: &WireDocument, tab: Option<&str>) -> Result<Self> {
		let tabs = match tab {
			Some(_) => vec![document.tab(tab)?],
			None => document.all_tabs(),
		};
		let mut found = Vec::new();
		for tab in tabs {
			for (segment, held) in tab.document_tab.segments() {
				Self::walk(
					&tab.tab_properties.tab_id,
					segment,
					held,
					&mut found,
				);
			}
		}
		Self(found).xok()
	}

	fn walk(
		tab: &SmolStr,
		segment: &str,
		held: &WireSegment,
		found: &mut Vec<PassageParagraph>,
	) {
		for block in &held.content {
			if let Some(table) = &block.table {
				for cell in
					table.table_rows.iter().flat_map(|row| &row.table_cells)
				{
					Self::walk(tab, segment, cell, found);
				}
			}
			let Some(paragraph) = &block.paragraph else {
				continue;
			};
			let mut text = String::new();
			let mut read = String::new();
			let mut suggested = Vec::new();
			let mut runs = Vec::new();
			for element in &paragraph.elements {
				let begins = text.len();
				runs.push((begins, element.start_index));
				let Some(run) = &element.text_run else {
					// a passage does not run across what is no text
					text.push('\0');
					read.push('\0');
					continue;
				};
				let words = run.content.trim_end_matches('\n');
				text.push_str(words);
				if run.suggested_insertion_ids.is_empty() {
					read.push_str(words);
				}
				if !run.suggested_insertion_ids.is_empty()
					|| !run.suggested_deletion_ids.is_empty()
				{
					suggested.push(begins..text.len());
				}
			}
			found.push(PassageParagraph {
				tab: tab.clone(),
				segment: segment.into(),
				text,
				read,
				suggested,
				runs,
			});
		}
	}

	/// The range of each place `words` are, as Google takes one.
	///
	/// # Errors
	/// Errors where they are nowhere, in several places unless `may_repeat`,
	/// and where any of them is part of a change somebody suggested. What
	/// Google would then replace it does not say.
	pub fn find(&self, words: &str, may_repeat: bool) -> Result<Vec<Json>> {
		Self::require(words)?;
		let places = self
			.0
			.iter()
			.flat_map(|paragraph| {
				paragraph
					.text
					.match_indices(words)
					.map(move |(offset, _)| (paragraph, offset))
			})
			.collect::<Vec<_>>();
		let read = self
			.0
			.iter()
			.map(|paragraph| paragraph.read.matches(words).count())
			.sum::<usize>();
		let is_suggested = read != places.len()
			|| places.iter().any(|(paragraph, offset)| {
				paragraph.suggested.iter().any(|suggested| {
					suggested.start < offset + words.len()
						&& *offset < suggested.end
				})
			});
		if is_suggested {
			bevybail!(
				"`{words}` is part of a change somebody suggested, which is \
				 to be accepted or rejected first"
			);
		}
		match places.len() {
			0 => bevybail!(
				"`{words}` is nowhere in the document: give the words as they \
				 stand, within one paragraph and without Markdown's marks"
			),
			count if count > 1 && !may_repeat => bevybail!(
				"`{words}` is in {count} places: give more of the words around \
				 the one meant"
			),
			_ => places
				.into_iter()
				.map(|(paragraph, offset)| paragraph.range(offset, words.len()))
				.collect::<Vec<_>>()
				.xok(),
		}
	}

	/// The range of the one place `words` are.
	///
	/// # Errors
	/// Errors as [`find`](Self::find) does.
	pub fn only(&self, words: &str) -> Result<Json> {
		self.find(words, false)?.remove(0).xok()
	}

	/// Refuse what is no passage, ie words of two paragraphs.
	///
	/// # Errors
	/// Errors where it is.
	pub fn require(words: &str) -> Result {
		if words.trim().is_empty() || words.contains('\n') {
			bevybail!(
				"`{words}` is no passage: give some words of one paragraph"
			);
		}
		OK
	}
}

impl PassageParagraph {
	fn range(&self, offset: usize, len: usize) -> Json {
		let mut range = json!({
			"startIndex": self.index(offset),
			"endIndex": self.index(offset + len),
			"tabId": self.tab,
		});
		if !self.segment.is_empty() {
			range["segmentId"] = self.segment.as_str().into();
		}
		range
	}

	/// Google's index of the text at `offset`.
	fn index(&self, offset: usize) -> usize {
		let (begins, index) = self
			.runs
			.iter()
			.rev()
			.find(|(begins, _)| *begins <= offset)
			.copied()
			.unwrap_or_default();
		index + self.text[begins..offset].encode_utf16().count()
	}
}
