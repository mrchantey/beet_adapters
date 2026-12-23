//! [`WhatsAppMarkup`], WhatsApp's own marks as Markdown and back.
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// `*bold*`, `_italic_`, `~struck~` and three backticks around a monospace,
/// by [How to format your messages](https://whatsapp.com/faq/en/general/26000002).
///
/// There is no link but a bare address, and nothing escapes a mark.
pub(super) struct WhatsAppMarkup;

impl WhatsAppMarkup {
	const FENCE: &'static str = "```";

	/// Markdown as WhatsApp takes it, a link's address following its words.
	pub fn write(markdown: &str) -> String {
		PostMarkup::parse(markdown).write_as(
			str::to_string,
			|mark, words, written| match mark {
				PostMark::Bold => Self::around(&written, "*"),
				PostMark::Italic => Self::around(&written, "_"),
				PostMark::Strike => Self::around(&written, "~"),
				PostMark::Code => format!("{0}{words}{0}", Self::FENCE),
				PostMark::CodeBlock { .. } => {
					format!("{0}\n{words}\n{0}", Self::FENCE)
				}
				PostMark::Quote => written
					.split('\n')
					.map(|line| format!("> {line}"))
					.collect::<Vec<_>>()
					.join("\n"),
				PostMark::Link(url) if words == url.to_string() => written,
				PostMark::Link(url) => format!("{written} ({url})"),
				// it documents no mention
				PostMark::Mention(_) => written,
			},
		)
	}

	/// `mark` around the words of each line, none reaching past one.
	fn around(text: &str, mark: &str) -> String {
		text.split('\n')
			.map(|line| {
				let words = line.trim();
				match words.is_empty() {
					true => line.to_string(),
					false => {
						line.replacen(words, &format!("{mark}{words}{mark}"), 1)
					}
				}
			})
			.collect::<Vec<_>>()
			.join("\n")
	}

	/// `text` as Markdown.
	pub fn read(text: &str) -> String {
		let mut markup = PostMarkup::default();
		let mut rest = text;
		while let Some((before, after)) = rest.split_once(Self::FENCE)
			&& let Some((code, after)) = after.split_once(Self::FENCE)
		{
			Self::read_marks(&mut markup, before);
			let mark = match code.contains('\n') {
				true => PostMark::CodeBlock { language: None },
				false => PostMark::Code,
			};
			Self::span(&mut markup, mark, |markup| {
				markup.text.push_str(code.trim_matches('\n'))
			});
			rest = after;
		}
		Self::read_marks(&mut markup, rest);
		markup.to_markdown()
	}

	fn read_marks(markup: &mut PostMarkup, text: &str) {
		let mut rest = text;
		let mut previous = None::<char>;
		while let Some(next) = rest.chars().next() {
			let mut taken = next.len_utf8();
			let mark = match next {
				'*' => Some(PostMark::Bold),
				'_' => Some(PostMark::Italic),
				'~' => Some(PostMark::Strike),
				_ => None,
			};
			let opens = !previous.is_some_and(char::is_alphanumeric);
			match mark
				.filter(|_| opens)
				.and_then(|mark| Some((mark, Self::marked(rest, next)?)))
			{
				Some((mark, inner)) => {
					Self::span(markup, mark, |markup| {
						Self::read_marks(markup, inner)
					});
					taken = inner.len() + 2;
				}
				None => markup.text.push(next),
			}
			previous = rest[..taken].chars().last();
			rest = &rest[taken..];
		}
	}

	/// What the `mark` opening `text` marks, `None` where it is only a
	/// character: words with no space at either end, on one line, with no
	/// letter after.
	fn marked(text: &str, mark: char) -> Option<&str> {
		let line = text[1..].split('\n').next()?;
		line.match_indices(mark)
			.map(|(end, _)| (&line[..end], &line[end + 1..]))
			.find(|(inner, after)| {
				!inner.is_empty()
					&& inner.trim() == *inner
					&& !after.starts_with(char::is_alphanumeric)
			})
			.map(|(inner, _)| inner)
	}

	/// Mark everything `read` adds to the text.
	fn span(
		markup: &mut PostMarkup,
		mark: PostMark,
		read: impl FnOnce(&mut PostMarkup),
	) {
		let (start, index) = (markup.text.len(), markup.spans.len());
		read(markup);
		let range = start..markup.text.len();
		markup.spans.insert(index, PostMarkupSpan { range, mark });
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn writes_marks() {
		for (markdown, written) in [
			("**Open _late_** and ~~shut~~", "*Open _late_* and ~shut~"),
			("**one\ntwo**", "*one*\n*two*"),
			("run `now`", "run ```now```"),
			("```rust\nlet a = 1;\n```", "```\nlet a = 1;\n```"),
			("> said\n> so", "> said\n> so"),
			(
				"[the site](https://example.com/), https://example.com/",
				"the site (https://example.com/), https://example.com/",
			),
			("ask [@Ann](actor:slack:U1)", "ask @Ann"),
			("* one\n* two", "* one\n* two"),
		] {
			WhatsAppMarkup::write(markdown).as_str().xpect_eq(written);
		}
	}

	#[beet::test]
	fn reads_marks() {
		for (text, markdown) in [
			("*Open _late_* and ~shut~", "**Open _late_** and ~~shut~~"),
			("run ```now``` *please*", "run `now` **please**"),
			("```\na\nb\n```", "```\na\nb\n```"),
			("> said so", "> said so"),
			// only characters
			("2*3*4 and snake_case_name", "2*3*4 and snake_case_name"),
			("a * b * c", "a * b * c"),
			("*open\nshut*", "*open\nshut*"),
		] {
			WhatsAppMarkup::read(text).as_str().xpect_eq(markdown);
		}
	}
}
