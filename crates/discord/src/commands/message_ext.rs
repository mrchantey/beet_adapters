//! Discord's message limits.

/// The most characters one Discord message holds.
pub const MAX_LEN: usize = 2000;

/// `text` split into messages Discord accepts, at line ends where it can and
/// mid line where a line alone is too long. Empty text is one empty-free
/// placeholder, since Discord refuses an empty message.
pub fn chunks(text: &str) -> Vec<String> {
	let text = text.trim_end();
	if text.is_empty() {
		return vec!["(no answer)".to_string()];
	}
	let mut chunks = Vec::new();
	let mut current = String::new();
	for line in text.lines() {
		// a line longer than a message splits at char boundaries
		let mut line = line;
		while line.chars().count() > MAX_LEN {
			let split = line
				.char_indices()
				.nth(MAX_LEN)
				.map(|(idx, _)| idx)
				.unwrap_or(line.len());
			if !current.is_empty() {
				chunks.push(core::mem::take(&mut current));
			}
			chunks.push(line[..split].to_string());
			line = &line[split..];
		}
		if !current.is_empty()
			&& current.chars().count() + line.chars().count() + 1 > MAX_LEN
		{
			chunks.push(core::mem::take(&mut current));
		}
		if !current.is_empty() {
			current.push('\n');
		}
		current.push_str(line);
	}
	if !current.is_empty() {
		chunks.push(current);
	}
	chunks
}

#[cfg(test)]
mod tests {
	use super::*;
	use beet::prelude::*;

	#[beet::test]
	fn short_text_is_one_message() {
		chunks("hi\nthere").xpect_eq(vec!["hi\nthere".to_string()]);
	}

	#[beet::test]
	fn empty_text_is_a_placeholder() { chunks("  ").len().xpect_eq(1); }

	/// Discord refuses an empty message.
	#[beet::test]
	fn a_full_message_leaves_none_empty() {
		for length in [2_000, 4_000] {
			chunks(&"c".repeat(length))
				.iter()
				.map(String::len)
				.collect::<Vec<_>>()
				.xpect_eq(vec![2_000; length / 2_000]);
		}
	}

	#[beet::test]
	fn long_text_splits_within_the_limit() {
		let text = format!("{}\n{}", "a".repeat(1500), "b".repeat(1500));
		let split = chunks(&text);
		split.len().xpect_eq(2);
		chunks(&"c".repeat(4500))
			.iter()
			.all(|chunk| chunk.chars().count() <= MAX_LEN)
			.xpect_true();
	}
}
