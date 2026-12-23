//! [`PostMarkup`]: what is marked in a text, between Markdown and a vendor's
//! own markup.
use beet::prelude::*;
use std::collections::VecDeque;
use std::ops::Range;

/// A post's text and what is marked in it, the one converter between Markdown
/// and a vendor's own markup.
///
/// A provider sending turns [`parse`](Self::parse)'s spans into the vendor's
/// markup, and one reading builds the spans and calls
/// [`to_markdown`](Self::to_markdown). A heading, a list and a table are words
/// here, kept as they are written.
#[derive(Debug, Default, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct PostMarkup {
	pub text: String,
	/// In the order they begin, an outer one before those inside it.
	pub spans: Vec<PostMarkupSpan>,
}

/// `range` is in bytes of the text.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct PostMarkupSpan {
	pub range: Range<usize>,
	pub mark: PostMark,
}

#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub enum PostMark {
	Bold,
	Italic,
	Strike,
	Code,
	CodeBlock {
		language: Option<SmolStr>,
	},
	Quote,
	Link(Url),
	/// Written `[@Ann](actor:slack:U123)`.
	Mention(ActorId),
}

impl PostMarkup {
	/// Text with nothing marked in it.
	pub fn plain(text: impl Into<String>) -> Self {
		Self {
			text: text.into(),
			spans: Vec::new(),
		}
	}

	pub fn parse(markdown: &str) -> Self {
		let mut markup = Self::default();
		markup.read_blocks(markdown);
		markup
	}

	/// Marks as Markdown, a character that only looks like one left alone.
	///
	/// A span that is not of the text is left out, and one ending inside
	/// another is written as two.
	pub fn to_markdown(&self) -> String {
		let spans = self
			.spans
			.iter()
			.filter(|span| {
				!span.range.is_empty()
					&& self.text.get(span.range.clone()).is_some()
			})
			.cloned()
			.collect();
		self.write(0..self.text.len(), spans)
	}

	/// The words alone, for a vendor that shows no markup: a link is followed
	/// by its url where its words are not that already.
	pub fn to_plain(&self) -> String {
		let mut links = self
			.spans
			.iter()
			.filter_map(|span| match &span.mark {
				PostMark::Link(url) => {
					Some((span.range.clone(), url.to_string()))
				}
				_ => None,
			})
			.filter(|(range, url)| {
				self.text
					.get(range.clone())
					.is_some_and(|words| words != url)
			})
			.collect::<Vec<_>>();
		links.sort_by_key(|(range, _)| range.end);
		let mut plain = String::new();
		let mut start = 0;
		for (range, url) in links {
			plain.push_str(&self.text[start..range.end]);
			plain.push_str(&format!(" ({url})"));
			start = range.end;
		}
		plain.push_str(&self.text[start..]);
		plain
	}

	/// The whole in a vendor's own marks, an inner span written before the one
	/// around it.
	///
	/// `words` writes what nothing marks, ie escaped. `mark` writes a span, from
	/// the words under it as they are and as they were written.
	pub fn write_as(
		&self,
		words: impl Fn(&str) -> String,
		mark: impl Fn(&PostMark, &str, String) -> String,
	) -> String {
		self.write_range_as(0..self.text.len(), &self.spans, &words, &mark)
	}

	/// The words of `range` with `spans`, which are within it.
	fn write_range_as(
		&self,
		range: Range<usize>,
		mut spans: &[PostMarkupSpan],
		words: &dyn Fn(&str) -> String,
		mark: &dyn Fn(&PostMark, &str, String) -> String,
	) -> String {
		let mut written = String::new();
		let mut offset = range.start;
		while let Some((span, rest)) = spans.split_first() {
			let inside = rest
				.iter()
				.take_while(|inner| inner.range.start < span.range.end)
				.count();
			let (inner, after) = rest.split_at(inside);
			written.push_str(&words(&self.text[offset..span.range.start]));
			let within =
				self.write_range_as(span.range.clone(), inner, words, mark);
			let marked = &self.text[span.range.clone()];
			written.push_str(&mark(&span.mark, marked, within));
			offset = span.range.end;
			spans = after;
		}
		written.push_str(&words(&self.text[offset..range.end]));
		written
	}

	/// `markdown` with each mention that `is_held` refuses only words, and
	/// otherwise as it was written.
	pub fn keep_mentions(
		markdown: &str,
		is_held: impl Fn(&ActorId) -> bool,
	) -> String {
		let mut markup = Self::parse(markdown);
		let marked = markup.spans.len();
		markup.spans.retain(|span| match &span.mark {
			PostMark::Mention(actor) => is_held(actor),
			_ => true,
		});
		match markup.spans.len() == marked {
			true => markdown.to_string(),
			false => markup.to_markdown(),
		}
	}

	// ---- reading ----

	/// Quotes and code blocks by the line, and the paragraphs between them.
	fn read_blocks(&mut self, markdown: &str) {
		let lines = markdown.split('\n').collect::<Vec<_>>();
		let mut index = 0;
		while let Some(line) = lines.get(index) {
			if index > 0 {
				self.text.push('\n');
			}
			let rest = &lines[index..];
			let taken = if let Some((ticks, language)) = Self::fence(line) {
				self.read_code_block(rest, ticks, language)
			} else if line.starts_with('>') {
				self.read_quote(rest)
			} else {
				self.read_paragraph(rest)
			};
			index += taken;
		}
	}

	/// A code block, to its closing fence or the end, answering its lines.
	fn read_code_block(
		&mut self,
		lines: &[&str],
		ticks: usize,
		language: &str,
	) -> usize {
		let length = lines[1..].iter().position(|line| {
			Self::fence(line).is_some_and(|(closing, language)| {
				closing >= ticks && language.is_empty()
			})
		});
		let code = &lines[1..length.map_or(lines.len(), |length| length + 1)];
		let language = Some(language)
			.filter(|language| !language.is_empty())
			.map(SmolStr::from);
		self.read_span(PostMark::CodeBlock { language }, |markup| {
			markup.text.push_str(&code.join("\n"));
		});
		code.len() + 1 + usize::from(length.is_some())
	}

	/// Every line of a quote as one, answering how many.
	fn read_quote(&mut self, lines: &[&str]) -> usize {
		let quoted = lines
			.iter()
			.map_while(|line| line.strip_prefix('>'))
			.map(|line| line.strip_prefix(' ').unwrap_or(line))
			.collect::<Vec<_>>();
		self.read_span(PostMark::Quote, |markup| {
			markup.read_blocks(&quoted.join("\n"));
		});
		quoted.len()
	}

	/// Lines to the next blank one, quote or block, answering how many.
	fn read_paragraph(&mut self, lines: &[&str]) -> usize {
		let length = lines
			.iter()
			.position(|line| {
				line.trim().is_empty()
					|| line.starts_with('>')
					|| Self::fence(line).is_some()
			})
			// a blank line is a paragraph of its own
			.map_or(lines.len(), |length| length.max(1));
		self.read_inline(&lines[..length].join("\n"));
		length
	}

	/// The ticks opening or closing a code block, and the language after them.
	fn fence(line: &str) -> Option<(usize, &str)> {
		let line = line.trim();
		let ticks = Self::run(line, '`');
		let language = line[ticks..].trim();
		(ticks >= 3 && !language.contains('`')).then_some((ticks, language))
	}

	fn read_inline(&mut self, markdown: &str) {
		let mut rest = markdown;
		let mut previous = None;
		while let Some(next) = rest.chars().next() {
			let mut taken = next.len_utf8();
			let escaped = (next == '\\')
				.then(|| rest[taken..].chars().next())
				.flatten()
				.filter(char::is_ascii_punctuation);
			if let Some(escaped) = escaped {
				self.text.push(escaped);
				taken += escaped.len_utf8();
			} else if let Some(marked) = Marked::read(rest, previous) {
				taken = marked.length;
				let raw = matches!(marked.mark, PostMark::Code) || marked.raw;
				self.read_span(marked.mark, |markup| match raw {
					true => markup.text.push_str(marked.inner),
					false => markup.read_inline(marked.inner),
				});
			} else {
				self.text.push(next);
			}
			previous = rest[..taken].chars().last();
			rest = &rest[taken..];
		}
	}

	/// Mark everything `read` adds to the text.
	fn read_span(&mut self, mark: PostMark, read: impl FnOnce(&mut Self)) {
		let start = self.text.len();
		let index = self.spans.len();
		read(self);
		let range = start..self.text.len();
		self.spans.insert(index, PostMarkupSpan { range, mark });
	}

	/// How many of `char` begin `text`.
	fn run(text: &str, char: char) -> usize {
		text.chars().take_while(|next| *next == char).count()
	}

	// ---- writing ----

	/// The text of `range` with `spans`, which are within it, as Markdown.
	fn write(&self, range: Range<usize>, spans: Vec<PostMarkupSpan>) -> String {
		let mut spans = Self::sorted(spans);
		let mut markdown = String::new();
		let mut at = range.start;
		while let Some(PostMarkupSpan {
			range: marked,
			mark,
		}) = spans.pop_front()
		{
			markdown.push_str(&self.text[at..marked.start]);
			// those inside, the tail of one reaching past the end kept for after
			let mut inside = Vec::new();
			let mut after = Vec::new();
			for mut span in spans.drain(..) {
				if span.range.start >= marked.end {
					after.push(span);
					continue;
				}
				if span.range.end > marked.end {
					let mut tail = span.clone();
					tail.range.start = marked.end;
					after.push(tail);
					span.range.end = marked.end;
				}
				inside.push(span);
			}
			spans = Self::sorted(after);
			let inner = match mark {
				PostMark::Code | PostMark::CodeBlock { .. } => {
					self.text[marked.clone()].to_string()
				}
				_ => self.write(marked.clone(), inside),
			};
			let block =
				matches!(mark, PostMark::CodeBlock { .. } | PostMark::Quote);
			if block && !markdown.is_empty() && !markdown.ends_with('\n') {
				markdown.push('\n');
			}
			markdown.push_str(&mark.write(&inner));
			at = marked.end;
			let more = &self.text[at..range.end];
			if block && !more.is_empty() && !more.starts_with('\n') {
				markdown.push('\n');
			}
		}
		markdown.push_str(&self.text[at..range.end]);
		markdown
	}

	fn sorted(mut spans: Vec<PostMarkupSpan>) -> VecDeque<PostMarkupSpan> {
		spans.sort_by_key(|span| {
			(span.range.start, core::cmp::Reverse(span.range.end))
		});
		spans.into()
	}
}

impl PostMark {
	/// What a mention's link names in place of a url.
	const ACTOR: &'static str = "actor:";

	/// `inner`, which is Markdown already, with this mark.
	fn write(&self, inner: &str) -> String {
		match self {
			Self::Bold => Self::around(inner, "**"),
			// never `*`, which beside a bold's would read as one of three
			Self::Italic => Self::around(inner, "_"),
			Self::Strike => Self::around(inner, "~~"),
			Self::Code => {
				let ticks = Self::ticks(inner, 1);
				let pad = match inner.starts_with('`') || inner.ends_with('`') {
					true => " ",
					false => "",
				};
				format!("{ticks}{pad}{inner}{pad}{ticks}")
			}
			Self::CodeBlock { language } => {
				let ticks = Self::ticks(inner, 3);
				let language = language.as_deref().unwrap_or_default();
				let code = inner.strip_suffix('\n').unwrap_or(inner);
				format!("{ticks}{language}\n{code}\n{ticks}")
			}
			Self::Quote => inner
				.split('\n')
				.map(|line| format!("> {line}"))
				.collect::<Vec<_>>()
				.join("\n"),
			Self::Link(url) if inner == url.to_string() => inner.to_string(),
			Self::Link(url) => format!("[{inner}]({url})"),
			Self::Mention(actor) => {
				format!("[{inner}]({}{actor})", Self::ACTOR)
			}
		}
	}

	/// `delimiter` around the words of each paragraph, the space at their ends
	/// left outside, where Markdown would not read it.
	fn around(inner: &str, delimiter: &str) -> String {
		inner
			.split("\n\n")
			.map(|paragraph| {
				let words = paragraph.trim();
				if words.is_empty() || words.contains("```") {
					return paragraph.to_string();
				}
				let start = paragraph.len() - paragraph.trim_start().len();
				let end = start + words.len();
				format!(
					"{}{delimiter}{words}{delimiter}{}",
					&paragraph[..start],
					&paragraph[end..]
				)
			})
			.collect::<Vec<_>>()
			.join("\n\n")
	}

	/// At least `least` ticks, and more than any run of them in `code`.
	fn ticks(code: &str, least: usize) -> String {
		let longest = code
			.split(|char: char| char != '`')
			.map(str::len)
			.max()
			.unwrap_or_default();
		"`".repeat(least.max(longest + 1))
	}
}

/// One mark at the start of some Markdown.
struct Marked<'a> {
	mark: PostMark,
	/// What is marked.
	inner: &'a str,
	/// Whether `inner` is text and not Markdown.
	raw: bool,
	/// Its whole length, delimiters and all.
	length: usize,
}

impl<'a> Marked<'a> {
	/// The mark beginning `text`, `previous` being the character before it.
	fn read(text: &'a str, previous: Option<char>) -> Option<Self> {
		match text.chars().next()? {
			'`' => Self::code(text),
			'[' => Self::link(text),
			'<' => Self::bare_link(text),
			'*' => Self::delimited(text, "**", PostMark::Bold, previous)
				.or_else(|| {
					Self::delimited(text, "*", PostMark::Italic, previous)
				}),
			'_' => Self::delimited(text, "__", PostMark::Bold, previous)
				.or_else(|| {
					Self::delimited(text, "_", PostMark::Italic, previous)
				}),
			'~' => Self::delimited(text, "~~", PostMark::Strike, previous),
			_ => None,
		}
	}

	fn new(mark: PostMark, inner: &'a str, length: usize) -> Self {
		Self {
			mark,
			inner,
			raw: false,
			length,
		}
	}

	/// Between two runs of as many ticks.
	fn code(text: &'a str) -> Option<Self> {
		let ticks = PostMarkup::run(text, '`');
		let mut at = ticks;
		while let Some(found) = text[at..].find('`') {
			at += found;
			let closing = PostMarkup::run(&text[at..], '`');
			if closing == ticks {
				let inner = &text[ticks..at];
				// the one space that keeps a tick apart from the delimiters
				let inner = inner
					.strip_prefix(' ')
					.and_then(|inner| inner.strip_suffix(' '))
					.filter(|inner| !inner.trim().is_empty())
					.unwrap_or(inner);
				return Self::new(PostMark::Code, inner, at + closing).xsome();
			}
			at += closing;
		}
		None
	}

	/// `[words](url)`, or a mention where the url is an actor.
	fn link(text: &'a str) -> Option<Self> {
		let inner = Self::bracketed(text, '[', ']')?;
		let after = inner.len() + 2;
		let target = Self::bracketed(&text[after..], '(', ')')?;
		let mark = match target.strip_prefix(PostMark::ACTOR) {
			Some(actor) => PostMark::Mention(ActorId::parse(actor).ok()?),
			None => PostMark::Link(Self::url(target)?),
		};
		(!inner.is_empty())
			.then(|| Self::new(mark, inner, after + target.len() + 2))
	}

	/// `<https://example.com>`
	fn bare_link(text: &'a str) -> Option<Self> {
		let inner = Self::bracketed(text, '<', '>')?;
		Self {
			raw: true,
			..Self::new(
				PostMark::Link(Self::url(inner)?),
				inner,
				inner.len() + 2,
			)
		}
		.xsome()
	}

	/// A whole url, any other text in brackets being only words.
	fn url(text: &str) -> Option<Url> {
		(text.contains("://") || text.starts_with("mailto:"))
			.then(|| Url::parse(text).ok())
			.flatten()
			.filter(|_| !text.contains(char::is_whitespace))
	}

	/// What is between `open`, which begins `text`, and its own `close`.
	fn bracketed(text: &str, open: char, close: char) -> Option<&str> {
		let mut depth = 0;
		for (at, char) in text.char_indices() {
			if char == open {
				depth += 1;
			} else if depth == 0 {
				return None;
			} else if char == close {
				depth -= 1;
				if depth == 0 {
					return Some(&text[open.len_utf8()..at]);
				}
			}
		}
		None
	}

	/// Between two of `delimiter`, neither having space on its inner side. One
	/// character between two letters, ie `2*3*4` and `snake_case_name`, is
	/// only a character.
	fn delimited(
		text: &'a str,
		delimiter: &str,
		mark: PostMark,
		previous: Option<char>,
	) -> Option<Self> {
		let inner = text.strip_prefix(delimiter)?;
		let whole_words = delimiter != "**" && delimiter != "~~";
		if inner.chars().next()?.is_whitespace()
			|| (whole_words && previous.is_some_and(char::is_alphanumeric))
		{
			return None;
		}
		let char = delimiter.chars().next()?;
		let mut at = 0;
		while let Some(next) = inner[at..].chars().next() {
			let rest = &inner[at..];
			// what is escaped, code or another mark's closes nothing
			if next == '\\' {
				let escaped = rest[1..].chars().next();
				at += 1 + escaped.map_or(0, char::len_utf8);
				continue;
			}
			if next == '`'
				&& let Some(code) = Self::code(rest)
			{
				at += code.length;
				continue;
			}
			let run = PostMarkup::run(rest, char);
			if run == 0 {
				at += next.len_utf8();
				continue;
			}
			// a run of three closes an inner mark first, then this one
			let end = at + run;
			let closes = run >= delimiter.len()
				&& !(delimiter.len() == 1 && run == 2)
				&& at > 0 && !inner[..at]
				.ends_with(char::is_whitespace)
				&& !(whole_words
					&& inner[end..]
						.chars()
						.next()
						.is_some_and(char::is_alphanumeric));
			if closes {
				let inner = &inner[..end - delimiter.len()];
				return Self::new(mark, inner, end + delimiter.len()).xsome();
			}
			at = end;
		}
		None
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Each span's words and mark.
	fn spans(markdown: &str) -> (String, Vec<(String, PostMark)>) {
		let markup = PostMarkup::parse(markdown);
		let spans = markup
			.spans
			.iter()
			.map(|span| {
				(markup.text[span.range.clone()].into(), span.mark.clone())
			})
			.collect();
		(markup.text, spans)
	}

	#[beet::test]
	fn plain_text_keeps_where_a_link_goes() {
		PostMarkup::parse(
			"**Open** [late](https://example.com/hours), see \
			 [https://example.com/](https://example.com/) `now`",
		)
		.to_plain()
		.xpect_eq(
			"Open late (https://example.com/hours), see \
			 https://example.com/ now",
		);
		PostMarkup::plain("a * b").to_plain().xpect_eq("a * b");
	}

	/// Words are written once each, an inner mark within the one around it.
	#[beet::test]
	fn writes_another_vendors_marks() {
		PostMarkup::parse("a & **b _c&_** `d&`")
			.write_as(
				|words| words.replace('&', "&amp;"),
				|mark, words, written| match mark {
					PostMark::Code => format!("<{words}>"),
					_ => format!("({written})"),
				},
			)
			.xpect_eq("a &amp; (b (c&amp;)) <d&>");
	}

	#[beet::test]
	fn reads_marks() {
		spans("a **bold _word_** and ~~gone~~ `x*y*z`").xpect_eq((
			"a bold word and gone x*y*z".into(),
			vec![
				("bold word".into(), PostMark::Bold),
				("word".into(), PostMark::Italic),
				("gone".into(), PostMark::Strike),
				("x*y*z".into(), PostMark::Code),
			],
		));
		spans("***both***").xpect_eq(("both".into(), vec![
			("both".into(), PostMark::Bold),
			("both".into(), PostMark::Italic),
		]));
	}

	#[beet::test]
	fn reads_links_and_mentions() {
		spans(
			"ask [@Ann](actor:slack:U1) at [the site](https://example.com/a_(b))",
		)
		.xpect_eq(("ask @Ann at the site".into(), vec![
			(
				"@Ann".into(),
				PostMark::Mention(ActorId::parse("slack:U1").unwrap()),
			),
			(
				"the site".into(),
				PostMark::Link(
					Url::parse("https://example.com/a_(b)").unwrap(),
				),
			),
		]));
	}

	#[beet::test]
	fn reads_blocks() {
		spans("look:\n```rust\nlet a = *b;\n```\n> said **so**\n> twice\ndone")
			.xpect_eq((
				"look:\nlet a = *b;\nsaid so\ntwice\ndone".into(),
				vec![
					("let a = *b;".into(), PostMark::CodeBlock {
						language: Some("rust".into()),
					}),
					("said so\ntwice".into(), PostMark::Quote),
					("so".into(), PostMark::Bold),
				],
			));
	}

	/// What only looks like a mark is words, going in and coming out.
	#[beet::test]
	fn leaves_lookalikes_alone() {
		for text in [
			"2 * 3 * 4",
			"2*3*4",
			"snake_case_name",
			"a [note] (aside)",
			"**open",
			"# a heading\n\n* one\n* two",
			"x < y > z",
		] {
			PostMarkup::parse(text).xpect_eq(PostMarkup::plain(text));
			PostMarkup::plain(text).to_markdown().xpect_eq(text);
		}
		PostMarkup::parse(r"\*not\*").text.xpect_eq("*not*");
	}

	#[beet::test]
	fn markdown_round_trips() {
		for markdown in [
			"a **bold _word_** and ~~gone~~ `x`",
			"_**both** and_ more",
			"[@Ann](actor:slack:U1) see [this](https://example.com/a)",
			"look:\n```rust\nlet a = 1;\n```\n> quoted\n> twice\n\ndone",
			"``a`b``",
		] {
			PostMarkup::parse(markdown).to_markdown().xpect_eq(markdown);
		}
	}

	/// A vendor's own ranges, which hold spaces, overlap and may be wrong.
	#[beet::test]
	fn writes_a_vendors_ranges() {
		let span = |range: Range<usize>, mark| PostMarkupSpan { range, mark };
		PostMarkup {
			text: "one two three é".into(),
			spans: vec![
				span(0..4, PostMark::Bold),
				span(8..13, PostMark::Italic),
				// the middle of a character, and past the end
				span(8..15, PostMark::Strike),
				span(9..99, PostMark::Code),
			],
		}
		.to_markdown()
		.xpect_eq("**one** two _three_ é");
		PostMarkup {
			text: "abcdef".into(),
			spans: vec![
				span(0..4, PostMark::Bold),
				span(2..6, PostMark::Strike),
			],
		}
		.to_markdown()
		.xpect_eq("**ab~~cd~~**~~ef~~");
	}

	#[beet::test]
	fn mentions_only_who_is_held() {
		let text = "* ask [@Ann](actor:slack:U1) or [@Bo](actor:slack:U2)";
		PostMarkup::keep_mentions(text, |_| true).xpect_eq(text);
		PostMarkup::keep_mentions(text, |actor| actor.as_str() == "slack:U1")
			.xpect_contains("[@Ann](actor:slack:U1) or ")
			.xnot()
			.xpect_contains("slack:U2");
	}
}
