//! [`FeedText`] as plain text.
use crate::prelude::*;
use beet::prelude::*;

impl FeedText {
	/// Its words on one line, no markup among them.
	pub fn plain(&self) -> String {
		match self {
			Self::Plain(text) => Self::one_line(text),
			Self::Html(html) => Self::words_of(html),
		}
	}

	/// Its first `length` characters as [`plain`](Self::plain) text, cut at a
	/// word and marked where there is more.
	pub fn excerpt(&self, length: usize) -> String {
		let text = self.plain();
		let Some((end, _)) = text.char_indices().nth(length) else {
			return text;
		};
		let cut = &text[..end];
		let words = cut.rsplit_once(' ').map_or(cut, |(words, _)| words);
		format!("{words}…")
	}

	/// `None` where nothing is written.
	pub(crate) fn written(self) -> Option<Self> {
		let (Self::Plain(text) | Self::Html(text)) = &self;
		(!text.trim().is_empty()).then_some(self)
	}

	/// `text` with every run of space made one.
	pub(crate) fn one_line(text: &str) -> String {
		text.split_whitespace().collect::<Vec<_>>().join(" ")
	}

	/// The words of `html`, which a publisher may have written anyhow, so
	/// nothing in it is an error.
	fn words_of(html: &str) -> String {
		let mut out = String::with_capacity(html.len());
		let mut rest = html;
		while let Some(start) = rest.find('<') {
			out.push_str(&Self::decoded(&rest[..start]));
			rest = &rest[start..];
			// 1. a comment, whatever is within it
			if let Some(comment) = rest.strip_prefix("<!--") {
				rest = Self::after(comment, "-->");
				continue;
			}
			// 2. a `<` that opens nothing
			let opens = rest[1..].starts_with(|ch: char| {
				ch.is_ascii_alphabetic() || matches!(ch, '/' | '!' | '?')
			});
			if !opens {
				out.push('<');
				rest = &rest[1..];
				continue;
			}
			// 3. a tag, a block's parting the words on either side
			let end = Self::tag_end(rest);
			let tag = &rest[1..end];
			rest = rest[end..].strip_prefix('>').unwrap_or_default();
			let name = tag
				.trim_start_matches('/')
				.split(|ch: char| !ch.is_ascii_alphanumeric())
				.next()
				.unwrap_or_default()
				.to_ascii_lowercase();
			if html_ext::is_block_element(&name)
				|| matches!(name.as_str(), "br" | "td" | "th" | "img")
			{
				out.push(' ');
			}
			// 4. what is written in no language of a reader's
			if html_ext::RAW_TEXT_ELEMENTS.contains(&name.as_str())
				&& !tag.starts_with('/')
			{
				rest = Self::after_closing(rest, &name);
			}
		}
		out.push_str(&Self::decoded(rest));
		Self::one_line(&out)
	}

	/// Where the tag `text` begins with ends, a `>` in a quoted value ending
	/// none.
	fn tag_end(text: &str) -> usize {
		let mut quote = None;
		let mut before = ' ';
		for (index, ch) in text.char_indices() {
			match quote {
				Some(open) if open == ch => quote = None,
				Some(_) => {}
				None if ch == '>' => return index,
				// one that opens a value, not an apostrophe among stray text
				None if matches!(ch, '"' | '\'') && before == '=' => {
					quote = Some(ch)
				}
				None => {}
			}
			if !ch.is_whitespace() {
				before = ch;
			}
		}
		text.len()
	}

	/// `text` after the first `end`, nothing where there is none.
	fn after<'a>(text: &'a str, end: &str) -> &'a str {
		text.split_once(end).map_or("", |(_, after)| after)
	}

	/// `text` from the tag closing `name`.
	fn after_closing<'a>(text: &'a str, name: &str) -> &'a str {
		text.match_indices("</")
			.find(|(index, _)| {
				text[index + 2..]
					.get(..name.len())
					.is_some_and(|found| found.eq_ignore_ascii_case(name))
			})
			.map_or("", |(index, _)| &text[index..])
	}

	/// `text` with each character reference as its character, one not known
	/// left as written.
	fn decoded(text: &str) -> String {
		let mut out = String::with_capacity(text.len());
		let mut rest = text;
		while let Some(start) = rest.find('&') {
			out.push_str(&rest[..start]);
			rest = &rest[start..];
			// once only, `&amp;lt;` being the text `&lt;`
			// looked for no further than the next `&`, so each byte is
			// searched once
			let reference = rest[1..]
				.find(['&', ';'])
				.map(|end| &rest[..end + 2])
				.filter(|reference| reference.ends_with(';'))
				.unwrap_or("&");
			let decoded = html_ext::decode_references(reference);
			match decoded == reference {
				true => out.push_str(&html_ext::unescape_text(reference)),
				false => out.push_str(&decoded),
			}
			rest = &rest[reference.len()..];
		}
		out.push_str(rest);
		out
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn plain(html: &str) -> String { FeedText::Html(html.into()).plain() }

	#[beet::test]
	fn reads_the_words_of_html() {
		plain("<p>One &amp; <b>t</b>wo</p><p>three<br/>four</p>")
			.xpect_eq("One & two three four");
		plain("&#8216;quoted&rsquo; &mdash; caf&#xe9;&nbsp;au lait")
			.xpect_eq("‘quoted’ — café au lait");
		plain("<img alt=\"a > b\" src='x'>after").xpect_eq("after");
		plain("a<script>if (1 < 2) { '</p>' }</SCRIPT>b<!-- <p>no</p> -->c")
			.xpect_eq("abc");
	}

	/// What a publisher got wrong is never an error, nor read twice.
	#[beet::test]
	fn reads_html_written_anyhow() {
		plain("1 < 2 && it's <em>fine").xpect_eq("1 < 2 && it's fine");
		plain("&amp;lt;b&amp;gt; &unknown; & co; <")
			.xpect_eq("&lt;b&gt; &unknown; & co; <");
		plain("cut <a href=\"https://www.exam").xpect_eq("cut");
		plain("<p it's>whole</p>").xpect_eq("whole");
	}

	/// Read in one pass, however many references are never closed.
	#[beet::test]
	fn reads_stray_ampersands_at_once() {
		let stray = "&".repeat(1_000_000);
		let started = Instant::now();
		plain(&stray).len().xpect_eq(stray.len());
		// searching to the end from each takes tens of seconds
		(started.elapsed() < core::time::Duration::from_secs(5)).xpect_true();
	}

	#[beet::test]
	fn cuts_an_excerpt_at_a_word() {
		let text = FeedText::Plain("one two\n three".into());
		text.excerpt(100).xpect_eq("one two three");
		text.excerpt(9).xpect_eq("one two…");
		FeedText::Plain("ééééé".into()).excerpt(3).xpect_eq("ééé…");
	}
}
