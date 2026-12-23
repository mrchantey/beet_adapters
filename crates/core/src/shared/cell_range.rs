//! [`CellRange`], a block of a spreadsheet's cells.
use beet::prelude::*;
use core::ops::Range;

/// A block of cells in A1 notation, ie `B2:D9`, its rows and columns counted
/// from zero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellRange {
	pub start_row: usize,
	/// Past the last, `None` for each there is.
	pub end_row: Option<usize>,
	pub columns: Range<usize>,
}

impl CellRange {
	pub fn new(rows: Range<usize>, columns: Range<usize>) -> Self {
		Self {
			start_row: rows.start,
			end_row: Some(rows.end),
			columns,
		}
	}

	/// Reads one cell, ie `B2`, or a block of them, `$` before a part being
	/// passed over.
	///
	/// ## Errors
	/// Errors where `text` names no block, or one without its columns.
	pub fn parse(text: &str) -> Result<Self> {
		let refuse = || bevyhow!("`{text}` is no range of cells, ie `B2:D9`");
		let (first, last) = text.split_once(':').unwrap_or((text, text));
		let (start, Some(start_row)) =
			Self::corner(first).ok_or_else(refuse)?
		else {
			return Err(refuse());
		};
		let (end, end_row) = Self::corner(last).ok_or_else(refuse)?;
		if end < start || end_row.is_some_and(|end| end < start_row) {
			return Err(refuse());
		}
		Self {
			start_row,
			end_row: end_row.map(|end| end + 1),
			columns: start..end + 1,
		}
		.xok()
	}

	/// The column and the row of one cell, `None` for a row left out.
	fn corner(text: &str) -> Option<(usize, Option<usize>)> {
		let text = text.replace('$', "");
		let split = text
			.find(|letter: char| !letter.is_ascii_alphabetic())
			.unwrap_or(text.len());
		let (letters, row) = text.split_at(split);
		let column = letters.bytes().fold(0, |column: usize, letter| {
			column * 26 + usize::from(letter.to_ascii_uppercase() - b'A') + 1
		});
		let row = match row.is_empty() {
			true => None,
			false => Some(row.parse::<usize>().ok()?.checked_sub(1)?),
		};
		(column.checked_sub(1)?, row).xsome()
	}

	/// The name of a column from zero, ie `AA` for the 26th.
	fn letters(mut column: usize) -> String {
		let mut letters = Vec::new();
		loop {
			letters.push(char::from(b'A' + (column % 26) as u8));
			match column / 26 {
				0 => break,
				more => column = more - 1,
			}
		}
		letters.into_iter().rev().collect()
	}
}

impl core::fmt::Display for CellRange {
	fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		write!(
			out,
			"{}{}:{}",
			Self::letters(self.columns.start),
			self.start_row + 1,
			Self::letters(self.columns.end.max(1) - 1),
		)?;
		match self.end_row {
			Some(end) => write!(out, "{end}"),
			None => Ok(()),
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn letters_count_as_a_sheet_does() {
		for (column, letters) in [
			(0, "A"),
			(25, "Z"),
			(26, "AA"),
			(51, "AZ"),
			(52, "BA"),
			(701, "ZZ"),
			(702, "AAA"),
		] {
			CellRange::letters(column).xpect_eq(letters);
			CellRange::parse(&format!("{letters}1"))
				.unwrap()
				.columns
				.xpect_eq(column..column + 1);
		}
	}

	#[beet::test]
	fn reads_what_it_writes() {
		for range in [
			CellRange::new(1..9, 1..4),
			CellRange::new(0..1, 0..1),
			CellRange {
				start_row: 4,
				end_row: None,
				columns: 0..30,
			},
		] {
			CellRange::parse(&range.to_string())
				.unwrap()
				.xpect_eq(range);
		}
		CellRange::parse("$B$2:$D$9")
			.unwrap()
			.xpect_eq(CellRange::new(1..9, 1..4));
		for text in ["", "B", "2", "B0", "D9:B2", "B2:", "Sheet1!B2"] {
			CellRange::parse(text).unwrap_err();
		}
	}
}
