//! [`LittleText`], the text of a post as LinkedIn writes it.
use beet::prelude::*;

/// LinkedIn's
/// [`little` format](https://learn.microsoft.com/en-us/linkedin/marketing/community-management/shares/little-text-format),
/// in which a mention and a hashtag are written with characters that are
/// escaped anywhere else.
pub(crate) struct LittleText;

impl LittleText {
	const RESERVED: &'static str = r"|{}@[]()<>#\*_~";
	const HASHTAG: &'static str = "{hashtag|";

	/// Plain `text` as LinkedIn takes it, a hashtag in it being one there too
	/// and every other character showing as it is.
	pub fn write(text: &str) -> String {
		let mut little = String::with_capacity(text.len());
		let mut rest = text;
		let mut previous = None;
		while let Some(char) = rest.chars().next() {
			rest = match Self::hashtag(previous, rest) {
				Some((tag, after)) => {
					little.push_str(Self::HASHTAG);
					little.push_str(r"\#|");
					Self::escape(tag, &mut little);
					little.push('}');
					after
				}
				None => {
					let (first, after) = rest.split_at(char.len_utf8());
					Self::escape(first, &mut little);
					after
				}
			};
			previous = text[..text.len() - rest.len()].chars().next_back();
		}
		little
	}

	/// The word of the hashtag `rest` begins with, and what comes after it. One
	/// stands apart from what is before it, so the `#` of an address is none,
	/// and is no number, ie `#3`.
	fn hashtag(previous: Option<char>, rest: &str) -> Option<(&str, &str)> {
		let is_apart = previous.is_none_or(|previous| {
			previous.is_whitespace() || "([{\"'".contains(previous)
		});
		let word = rest.strip_prefix('#').filter(|_| is_apart)?;
		let end = word
			.find(|char: char| !char.is_alphanumeric() && char != '_')
			.unwrap_or(word.len());
		let (word, after) = word.split_at(end);
		word.chars()
			.any(char::is_alphabetic)
			.then_some((word, after))
	}

	fn escape(text: &str, little: &mut String) {
		for char in text.chars() {
			if Self::RESERVED.contains(char) {
				little.push('\\');
			}
			little.push(char);
		}
	}

	/// What `little` shows a reader: a mention as the name in it, and a hashtag
	/// as its word behind a `#`. Anything that is no whole element is left as
	/// it is.
	pub fn read(little: &str) -> String {
		let mut text = String::with_capacity(little.len());
		let mut rest = little;
		while let Some(char) = rest.chars().next() {
			let element = match char {
				'{' => Self::read_hashtag(rest),
				'@' => Self::read_mention(rest),
				_ => None,
			};
			rest = match element {
				Some((shown, after)) => {
					text.push_str(&shown);
					after
				}
				None => {
					let after = &rest[char.len_utf8()..];
					match after.chars().next().filter(|_| char == '\\') {
						Some(escaped) => {
							text.push(escaped);
							&after[escaped.len_utf8()..]
						}
						None => {
							text.push(char);
							after
						}
					}
				}
			};
		}
		text
	}

	/// `{hashtag|\#|word}`.
	fn read_hashtag(rest: &str) -> Option<(String, &str)> {
		let (sign, rest) = Self::until(rest.strip_prefix(Self::HASHTAG)?, '|')?;
		let (word, after) = Self::until(rest, '}')?;
		(Self::read(&format!("{sign}{word}")), after).xsome()
	}

	/// `@[Name](urn)`, the name being left out where LinkedIn has none.
	fn read_mention(rest: &str) -> Option<(String, &str)> {
		let rest = rest.strip_prefix('@')?;
		let (name, rest) = match rest.strip_prefix('[') {
			Some(rest) => {
				let (name, rest) = Self::until(rest, ']')?;
				(Some(name), rest)
			}
			None => (None, rest),
		};
		let (urn, after) = Self::until(rest.strip_prefix('(')?, ')')?;
		(Self::read(name.unwrap_or(urn)), after).xsome()
	}

	/// What is before the first `end` that is not escaped, and after it.
	fn until(text: &str, end: char) -> Option<(&str, &str)> {
		let mut is_escaped = false;
		for (index, char) in text.char_indices() {
			match char {
				_ if is_escaped => is_escaped = false,
				'\\' => is_escaped = true,
				char if char == end => {
					let after = &text[index + char.len_utf8()..];
					return Some((&text[..index], after));
				}
				_ => {}
			}
		}
		None
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Whatever is written reads the same, and nothing in it is taken for an
	/// element.
	#[beet::test]
	fn text_survives() {
		for text in [
			"",
			"Come along!\n\n* Bring boots (old ones)\n* and_a_hat",
			r"50% off <today> [really] {yes} ~ a\b | c",
			"ask @ann or mail ann@example.com",
			"plot #3, #sowing and #grow_local, C# and https://example.com/a#b",
			"#Frühling 🌻",
		] {
			LittleText::read(&LittleText::write(text)).xpect_eq(text);
		}
	}

	/// By the page's own examples.
	#[beet::test]
	fn writes_what_linkedin_takes() {
		LittleText::write("Points:\n\n* Point 1\n* Point 2")
			.xpect_eq("Points:\n\n\\* Point 1\n\\* Point 2");
		LittleText::write("mentions a #MyTestTag")
			.xpect_eq(r"mentions a {hashtag|\#|MyTestTag}");
		LittleText::write("(#grow_local) #3 a#b")
			.xpect_eq(r"\({hashtag|\#|grow\_local}\) \#3 a\#b");
	}

	#[beet::test]
	fn reads_what_linkedin_writes() {
		LittleText::read(
			r"Hello @[Devtestco](urn:li:organization:2414183), {hashtag|\#|coding}",
		)
		.xpect_eq("Hello Devtestco, #coding");
		LittleText::read("{hashtag|＃|coding} #coding (so) @ noon")
			.xpect_eq("＃coding #coding (so) @ noon");
		// no whole element, and an escape of nothing
		LittleText::read(r"{hashtag|\#|cod @[a](b \")
			.xpect_eq(r"{hashtag|#|cod @[a](b \");
	}
}
