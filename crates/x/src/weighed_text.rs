//! [`WeighedText`], how X counts the characters of a post.
use beet::prelude::*;
use icu_normalizer::ComposingNormalizerBorrowed;
use unicode_segmentation::UnicodeSegmentation;

/// The characters of a text by
/// [Counting characters](https://docs.x.com/fundamentals/counting-characters),
/// whose ranges and grammar of a link are those of X's own
/// [`twitter-text`](https://www.npmjs.com/package/twitter-text) 3.1.0.
///
/// X makes a link of a domain whose ending it knows, and this knows none. One
/// after a scheme is taken for a link, and one without, ie `example.com`, is
/// counted as the less of the two, so a text is not refused for a sentence that
/// lacks a space.
pub(crate) struct WeighedText;

/// A link at the start of a text.
struct FoundLink {
	bytes: usize,
	weight: usize,
}

impl WeighedText {
	/// What every link counts as.
	pub const LINK: usize = 23;

	/// How many characters X counts `text` as.
	pub fn weigh(text: &str) -> usize {
		let text = ComposingNormalizerBorrowed::new_nfc().normalize(text);
		let mut rest = text.as_ref();
		let mut last = None;
		let mut weight = 0;
		while let Some(grapheme) = rest.graphemes(true).next() {
			let (bytes, counted) = match FoundLink::read(last, rest) {
				Some(link) => (link.bytes, link.weight),
				None => (grapheme.len(), Self::grapheme(grapheme)),
			};
			weight += counted;
			last = rest[..bytes].chars().next_back();
			rest = &rest[bytes..];
		}
		weight
	}

	/// "All emoji count as 2 characters", however many code points one is.
	fn grapheme(grapheme: &str) -> usize {
		let is_emoji = grapheme.chars().any(|char| {
			matches!(char, '\u{1F000}'..='\u{1FAFF}' | '\u{FE0F}' | '\u{20E3}')
		});
		match is_emoji {
			true => 2,
			false => grapheme.chars().map(Self::char).sum(),
		}
	}

	fn char(char: char) -> usize {
		match char as u32 {
			0..=4351 | 8192..=8205 | 8208..=8223 | 8242..=8247 => 1,
			_ => 2,
		}
	}
}

impl FoundLink {
	/// The link `text` starts with, `last` being what is before it.
	fn read(last: Option<char>, text: &str) -> Option<Self> {
		if last.is_some_and(|last| {
			last.is_ascii_alphanumeric() || "@＠$#＃".contains(last)
		}) {
			return None;
		}
		// 1. what it starts with
		let scheme = ["https://", "http://"].into_iter().find_map(|scheme| {
			text.get(..scheme.len())
				.filter(|start| start.eq_ignore_ascii_case(scheme))
				.map(str::len)
		});
		if scheme.is_none() && last.is_some_and(|last| "-_./".contains(last)) {
			return None;
		}
		let mut bytes = scheme.unwrap_or_default();
		bytes += Self::domain(&text[bytes..], scheme.is_some())?;
		// 2. a port, a path and a query
		if let Some(port) = text[bytes..].strip_prefix(':') {
			let digits = port.len()
				- port
					.trim_start_matches(|char: char| char.is_ascii_digit())
					.len();
			if digits > 0 {
				bytes += 1 + digits;
			}
		}
		if text[bytes..].starts_with('/') {
			bytes += 1 + Self::path(&text[bytes + 1..]);
		}
		if let Some(query) = text[bytes..].strip_prefix('?') {
			match Self::query(query) {
				0 => {}
				query => bytes += 1 + query,
			}
		}
		Self {
			bytes,
			weight: match scheme {
				Some(_) => WeighedText::LINK,
				None => text[..bytes].chars().count().min(WeighedText::LINK),
			},
		}
		.xsome()
	}

	/// How long the domain is that `text` starts with, one after no scheme
	/// being of ASCII alone.
	fn domain(text: &str, has_scheme: bool) -> Option<usize> {
		let is_part = |char: char| {
			matches!(char, '-' | '_' | '.')
				|| match has_scheme {
					true => char.is_alphanumeric(),
					false => char.is_ascii_alphanumeric(),
				}
		};
		let length = text.len() - text.trim_start_matches(is_part).len();
		let domain = text[..length].trim_end_matches('.');
		let (names, ending) = domain.rsplit_once('.')?;
		// words of another script may follow an ending with no space, and are
		// all of some endings
		let ascii = ending
			.find(|char: char| !char.is_ascii() || char == '_')
			.filter(|ascii| *ascii > 0)
			.unwrap_or(ending.len());
		let ending = &ending[..ascii];
		let is_ending = ending.chars().count() >= 2
			&& (ending.starts_with("xn--")
				|| ending.chars().all(char::is_alphabetic));
		let has_names = names.split('.').all(|name| {
			!name.is_empty()
				&& !name.starts_with(['-', '_'])
				&& !name.ends_with(['-', '_'])
		}) && !names.rsplit('.').next()?.contains('_');
		let length = names.len() + 1 + ending.len();
		let is_whole = !text[length..].starts_with(['@', '+']);
		(is_ending && has_names && is_whole).then_some(length)
	}

	/// How much of `text` is the path before it, brackets being part of one in
	/// pairs.
	fn path(text: &str) -> usize {
		let is_word = |char: char| {
			matches!(
				char,
				'a'..='z' | 'A'..='Z' | '0'..='9'
					| '\u{C0}'..='\u{D6}' | '\u{D8}'..='\u{F6}'
					| '\u{F8}'..='\u{24F}' | '\u{300}'..='\u{36F}'
					| '\u{400}'..='\u{4FF}' | '\u{1E00}'..='\u{1EFF}'
			)
		};
		let mut depth = 0_usize;
		let mut end = 0;
		for (start, char) in text.char_indices() {
			let is_end = match char {
				'(' => {
					depth += 1;
					false
				}
				')' if depth > 0 => {
					depth -= 1;
					true
				}
				'+' | '-' | '=' | '_' | '#' | '/' => true,
				char if is_word(char) => true,
				char if "!*';:,.$%[]–~@|&".contains(char) => false,
				_ => break,
			};
			if is_end && depth == 0 {
				end = start + char.len_utf8();
			}
		}
		end
	}

	/// How much of `text` is the query before it.
	fn query(text: &str) -> usize {
		let length = text.len()
			- text
				.trim_start_matches(|char: char| {
					char.is_ascii_alphanumeric()
						|| "!?*'@();:&=+$/%#[]-_.,~|".contains(char)
				})
				.len();
		text[..length]
			.trim_end_matches(|char: char| {
				!(char.is_ascii_alphanumeric() || "-_&=#/".contains(char))
			})
			.len()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// What `twitter-text` 3.1.0 answers of each.
	#[beet::test]
	fn weighs_as_x_does() {
		for (text, expected) in [
			("Peas and beans", 14),
			("a\r\nb", 4),
			("“quoted” – it…", 15),
			// links
			("https://a.co", 23),
			("HTTPS://A.COM/x", 23),
			("See https://garden.com/open-day/2027?a=b#c.\nCome", 33),
			("(https://a.com)", 25),
			("(https://a.com/b_(c))", 25),
			("https://a.com/b).", 25),
			("https://a.com/.", 24),
			("https://a.com/a,b,", 24),
			("https://a.com/x–y", 23),
			("https://a.com/あ", 25),
			("https://a.com?x=1!", 24),
			("https://a.com?a=(b)", 24),
			("https://a.com:8080/x", 23),
			("https://a.comです", 27),
			("https://é.com/", 23),
			("https://例え.jp/x", 23),
			("https://a_b.example.com/", 23),
			("https://例え.みんな/x", 23),
			("https://a.com_x", 25),
			("https://a.com/(b", 25),
			("https://a.com/((b))", 23),
			("https://a.com?", 24),
			("https://a.com:x", 25),
			("https://a.com👍", 25),
			("long-garden-name-here-and-more.com", 23),
			// none
			("xhttps://a.com", 14),
			("@https://a.com", 14),
			("https://localhost/a", 19),
			("https://ann@a.com", 17),
			("https://a.com@b", 15),
			("https://a..com", 14),
			("https://-a.com", 14),
			("https://sub_.a.com", 18),
			("https://1.2.3.4/x", 17),
			("$https://a.com", 14),
			("ann@example.com", 15),
			("1.5 and e.g. this", 17),
			("-a.com/xxxxxxxxxxxxxxxxxxxxxxxxxxxxx", 36),
			// other scripts
			("種", 2),
			("𠮷", 2),
			("e\u{301}", 1),
			("한", 2),
			("\u{1112}\u{1161}\u{11ab}", 2),
			("नमस्ते", 6),
			("क्\u{200d}ष", 4),
			// emoji
			("©", 1),
			("©\u{fe0f}", 2),
			("❤", 2),
			("❤\u{fe0f}", 2),
			("👍", 2),
			("👍🏽", 2),
			("👨\u{200d}👩\u{200d}👧", 2),
			("🇦🇺", 2),
			("1\u{fe0f}\u{20e3}", 2),
		] {
			(text, WeighedText::weigh(text)).xpect_eq((text, expected));
		}
	}

	/// A domain that may be no link is as long as it is, up to a link's.
	#[beet::test]
	fn doubts_a_domain_without_a_scheme() {
		// 23, as X knows `com`
		WeighedText::weigh("a.com").xpect_eq(5);
		// 14, as X knows no `Peas`
		WeighedText::weigh("Beans.And peas").xpect_eq(14);
	}
}
