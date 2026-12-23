//! [`SlackMarkup`], Slack's `mrkdwn` as Markdown and back.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Slack's own marks,
/// <https://docs.slack.dev/messaging/formatting-message-text>: `*bold*`,
/// `<https://example.com|a link>` and `<@U123ABC456>`, with `&`, `<` and `>`
/// escaped wherever they are only words.
pub(crate) struct SlackMarkup;

/// How the things a message names read.
pub(crate) struct SlackNames<'a> {
	/// The account itself, whose mention is left out of what is said to it.
	pub me: &'a str,
	/// A person's name, by id.
	pub user: &'a dyn Fn(&str) -> Option<SmolStr>,
	/// A channel's name, by id.
	pub channel: &'a dyn Fn(&str) -> Option<SmolStr>,
}

impl SlackMarkup {
	const FENCE: &'static str = "```";
	/// A `>` begins a quote, escaped or not.
	const QUOTES: [&'static str; 2] = ["&gt;", ">"];

	/// `text` as Markdown.
	pub fn read(text: &str, names: &SlackNames) -> Result<String> {
		let mut reader = MarkupReader {
			names,
			markup: default(),
		};
		reader.read_blocks(text)?;
		reader.markup.to_markdown().trim().to_string().xok()
	}

	/// The people `text` mentions, once each.
	pub fn users(text: &str) -> Vec<SmolStr> {
		let mut users = Vec::new();
		for mark in text.split("<@").skip(1) {
			let id = mark.split(['>', '|']).next().unwrap_or_default();
			let id = SmolStr::from(id);
			if !id.is_empty() && !users.contains(&id) {
				users.push(id);
			}
		}
		users
	}

	/// Markdown as Slack takes it. Whatever only looks like a mark of Slack's
	/// is escaped, so `<!channel>` typed by hand rings nobody.
	pub fn write(markdown: &str) -> String {
		let markup = PostMarkup::parse(markdown);
		Self::write_range(&markup.text, 0..markup.text.len(), &markup.spans)
	}

	/// The words of `range` with `spans`, which are within it.
	fn write_range(
		text: &str,
		range: core::ops::Range<usize>,
		mut spans: &[PostMarkupSpan],
	) -> String {
		let mut written = String::new();
		let mut offset = range.start;
		while let Some((span, rest)) = spans.split_first() {
			let inside = rest
				.iter()
				.take_while(|inner| inner.range.start < span.range.end)
				.count();
			let (inner, after) = rest.split_at(inside);
			written.push_str(&Self::escape(&text[offset..span.range.start]));
			written.push_str(&Self::write_span(text, span, inner));
			offset = span.range.end;
			spans = after;
		}
		written.push_str(&Self::escape(&text[offset..range.end]));
		written
	}

	fn write_span(
		text: &str,
		span: &PostMarkupSpan,
		inner: &[PostMarkupSpan],
	) -> String {
		// what holds no mark of its own
		let words = || Self::escape(&text[span.range.clone()]);
		let marked = || Self::write_range(text, span.range.clone(), inner);
		match &span.mark {
			PostMark::Bold => Self::around(&marked(), '*'),
			PostMark::Italic => Self::around(&marked(), '_'),
			PostMark::Strike => Self::around(&marked(), '~'),
			PostMark::Code => format!("`{}`", words()),
			// no language is documented
			PostMark::CodeBlock { .. } => {
				format!("{0}\n{1}\n{0}", Self::FENCE, words())
			}
			PostMark::Quote => marked()
				.split('\n')
				.map(|line| format!("> {line}"))
				.collect::<Vec<_>>()
				.join("\n"),
			PostMark::Link(url) => {
				let url = Self::escape(&url.to_string()).replace('|', "%7C");
				match words() {
					words if words == url || words.is_empty() => {
						format!("<{url}>")
					}
					words => format!("<{url}|{words}>"),
				}
			}
			PostMark::Mention(actor) => match SlackIds::user(actor) {
				Ok(user) => format!("<@{user}>"),
				// one of another product stays its name
				Err(_) => words(),
			},
		}
	}

	/// `mark` around the words of each line, past which Slack reads none.
	fn around(text: &str, mark: char) -> String {
		text.split('\n')
			.map(|line| {
				let words = line.trim();
				if words.is_empty() {
					return line.to_string();
				}
				let start = line.len() - line.trim_start().len();
				let end = start + words.len();
				format!("{}{mark}{words}{mark}{}", &line[..start], &line[end..])
			})
			.collect::<Vec<_>>()
			.join("\n")
	}

	/// The three characters
	/// <https://docs.slack.dev/messaging/formatting-message-text#escaping>
	/// wants escaped, and no other.
	fn escape(text: &str) -> String {
		text.replace('&', "&amp;")
			.replace('<', "&lt;")
			.replace('>', "&gt;")
	}

	fn unescape(text: &str) -> String {
		text.replace("&lt;", "<")
			.replace("&gt;", ">")
			.replace("&amp;", "&")
	}
}

struct MarkupReader<'a> {
	names: &'a SlackNames<'a>,
	markup: PostMarkup,
}

impl MarkupReader<'_> {
	/// Code blocks, which may begin in the middle of a line, and the lines
	/// between them.
	fn read_blocks(&mut self, text: &str) -> Result {
		let mut rest = text;
		while let Some((before, after)) = rest.split_once(SlackMarkup::FENCE)
			&& let Some((code, after)) = after.split_once(SlackMarkup::FENCE)
		{
			self.read_lines(before)?;
			let code = Self::words(code);
			self.span(PostMark::CodeBlock { language: None }, |reader| {
				let code = code.strip_prefix('\n').unwrap_or(&code);
				let code = code.strip_suffix('\n').unwrap_or(code);
				reader.markup.text.push_str(code);
				OK
			})?;
			rest = after;
		}
		self.read_lines(rest)
	}

	/// Lines, those of a quote as one.
	fn read_lines(&mut self, text: &str) -> Result {
		let lines = text.split('\n').collect::<Vec<_>>();
		let mut index = 0;
		while index < lines.len() {
			if index > 0 {
				self.markup.text.push('\n');
			}
			let quoted = lines[index..]
				.iter()
				.map_while(|line| Self::quoted(line))
				.collect::<Vec<_>>();
			if quoted.is_empty() {
				self.read_inline(lines[index])?;
				index += 1;
				continue;
			}
			index += quoted.len();
			self.span(PostMark::Quote, |reader| {
				for (index, line) in quoted.iter().enumerate() {
					if index > 0 {
						reader.markup.text.push('\n');
					}
					reader.read_inline(line)?;
				}
				OK
			})?;
		}
		OK
	}

	/// What `line` quotes, `None` where it is no quote.
	fn quoted(line: &str) -> Option<&str> {
		let mut rest = line;
		while let Some(quoted) = SlackMarkup::QUOTES
			.iter()
			.find_map(|quote| rest.strip_prefix(quote))
		{
			rest = quoted;
		}
		(rest.len() < line.len())
			.then(|| rest.strip_prefix(' ').unwrap_or(rest))
	}

	/// Marks within a line.
	fn read_inline(&mut self, text: &str) -> Result {
		let mut rest = text;
		let mut previous = None::<char>;
		while let Some(next) = rest.chars().next() {
			let mut taken = next.len_utf8();
			let inner = |length: usize| &rest[1..1 + length];
			match next {
				'<' if let Some(length) = rest[1..].find('>') => {
					self.read_mark(inner(length))?;
					taken = length + 2;
				}
				'`' if let Some(length) =
					rest[1..].find('`').filter(|length| *length > 0) =>
				{
					let code = Self::words(inner(length));
					self.span(PostMark::Code, |reader| {
						reader.markup.text.push_str(&code);
						OK
					})?;
					taken = length + 2;
				}
				'*' | '_' | '~'
					if let Some(length) =
						Self::closing(rest, next, previous) =>
				{
					let mark = match next {
						'*' => PostMark::Bold,
						'_' => PostMark::Italic,
						_ => PostMark::Strike,
					};
					self.span(mark, |reader| {
						reader.read_inline(inner(length))
					})?;
					taken = length + 2;
				}
				'&' => {
					let end = rest.find(';').map_or(taken, |end| end + 1);
					let read = SlackMarkup::unescape(&rest[..end]);
					// one character where it was an escape
					match read.chars().count() == 1 {
						true => {
							self.markup.text.push_str(&read);
							taken = end;
						}
						false => self.markup.text.push(next),
					}
				}
				_ => self.markup.text.push(next),
			}
			previous = rest[..taken].chars().last();
			rest = &rest[taken..];
		}
		OK
	}

	/// The length of what the `mark` opening `text` marks, `None` where it is
	/// only a character: it opens after no letter and before no space, and
	/// closes the other way round.
	fn closing(
		text: &str,
		mark: char,
		previous: Option<char>,
	) -> Option<usize> {
		if previous.is_some_and(char::is_alphanumeric) {
			return None;
		}
		let inner = &text[1..];
		let mut last = None::<char>;
		let mut chars = inner.char_indices().peekable();
		// in code, or in a link's address
		let mut within = None::<char>;
		while let Some((index, char)) = chars.next() {
			match within {
				Some(end) if char == end => within = None,
				Some(_) => {}
				None if char == mark => {
					let is_closed = last
						.is_some_and(|last| !last.is_whitespace())
						&& !chars
							.peek()
							.is_some_and(|(_, next)| next.is_alphanumeric());
					if is_closed {
						return Some(index);
					}
				}
				None if last.is_none() && char.is_whitespace() => return None,
				None if char == '`' => within = Some('`'),
				None if char == '<' => within = Some('>'),
				None => {}
			}
			last = Some(char);
		}
		None
	}

	/// What `<mark>` reads as: a person, a channel, a word of Slack's own or a
	/// link.
	fn read_mark(&mut self, mark: &str) -> Result {
		let (mark, label) = match mark.split_once('|') {
			Some((mark, label)) => (mark, Some(label)),
			None => (mark, None),
		};
		let label = label
			.map(SlackMarkup::unescape)
			.filter(|label| !label.is_empty());
		if let Some(user) = mark.strip_prefix('@') {
			if user == self.names.me {
				return OK;
			}
			let name = (self.names.user)(user)
				.or_else(|| label.map(SmolStr::from))
				.unwrap_or_else(|| user.into());
			return self.span(
				PostMark::Mention(SlackIds::actor(user)?),
				|reader| {
					reader.markup.text.push_str(&format!("@{name}"));
					OK
				},
			);
		}
		if let Some(channel) = mark.strip_prefix('#') {
			let name = label
				.map(SmolStr::from)
				.or_else(|| (self.names.channel)(channel))
				.unwrap_or_else(|| "channel".into());
			self.markup.text.push_str(&format!("#{name}"));
			return OK;
		}
		if let Some(word) = mark.strip_prefix('!') {
			let word = match (word.split('^').next(), label) {
				// `<!subteam^ID|@handle>` and `<!date^ts^format|fallback>`
				(Some("subteam" | "date"), Some(label)) => label,
				(Some("subteam"), None) => "@group".to_string(),
				(Some(word), _) => format!("@{word}"),
				(None, _) => return OK,
			};
			self.markup.text.push_str(&word);
			return OK;
		}
		let address = SlackMarkup::unescape(mark);
		match (label, Url::parse(&address)) {
			(Some(label), Ok(url)) if label != address => {
				self.span(PostMark::Link(url), |reader| {
					reader.markup.text.push_str(&label);
					OK
				})
			}
			_ => {
				self.markup.text.push_str(&address);
				OK
			}
		}
	}

	/// Code as it was typed, an address in it being marked as any other is.
	fn words(code: &str) -> String {
		let mut words = String::with_capacity(code.len());
		let mut rest = code;
		while let Some((before, after)) = rest.split_once('<')
			&& let Some((mark, after)) = after.split_once('>')
		{
			words.push_str(before);
			words.push_str(
				mark.split_once('|').map_or(mark, |(_, label)| label),
			);
			rest = after;
		}
		words.push_str(rest);
		SlackMarkup::unescape(&words)
	}

	/// Mark everything `read` adds to the text.
	fn span(
		&mut self,
		mark: PostMark,
		read: impl FnOnce(&mut Self) -> Result,
	) -> Result {
		let start = self.markup.text.len();
		let index = self.markup.spans.len();
		read(self)?;
		let range = start..self.markup.text.len();
		self.markup
			.spans
			.insert(index, PostMarkupSpan { range, mark });
		OK
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(text: &str) -> String {
		SlackMarkup::read(text, &SlackNames {
			me: "UBOT",
			user: &|id| (id == "U7").then(|| "Ann".into()),
			channel: &|id| (id == "C9").then(|| "general".into()),
		})
		.unwrap()
	}

	#[beet::test]
	fn strips_its_own_mention() { read("<@UBOT> hi <@UBOT>").xpect_eq("hi"); }

	/// The marks of
	/// <https://docs.slack.dev/messaging/formatting-message-text>.
	#[beet::test]
	fn reads_every_mark() {
		for (mrkdwn, markdown) in [
			(
				"*bold* and _italic_ and ~gone~",
				"**bold** and _italic_ and ~~gone~~",
			),
			("*a _b_ c*", "**a _b_ c**"),
			("run `a &lt; b`", "run `a < b`"),
			("```\nlet a = &amp;b;\n```", "```\nlet a = &b;\n```"),
			("&gt; one\n&gt; two\nthree", "> one\n> two\nthree"),
			(
				"see <https://example.com/a_b?c=1&amp;d=2|the *page*>",
				"see [the *page*](https://example.com/a_b?c=1&d=2)",
			),
			("<https://example.com/>", "https://example.com/"),
			(
				"<@U7> see <#C9> <#C8|random>",
				"[@Ann](actor:slack:U7) see #general #random",
			),
			("<@U8|bo>", "[@bo](actor:slack:U8)"),
			(
				"<!here> <!subteam^S1|@crew> <!date^1392734382^{date}|Feb 18>",
				"@here @crew Feb 18",
			),
			("AT&amp;T &lt;3", "AT&T <3"),
			("`<https://example.com/>`", "`https://example.com/`"),
		] {
			read(mrkdwn).xpect_eq(markdown);
		}
	}

	#[beet::test]
	fn leaves_the_rest_alone() {
		for text in [
			"2 * 3 * 4",
			"snake_case_name",
			"an open ` and *",
			"ends in &",
			"ends in <",
			"a & b; c",
			"```never closed",
			":tada: ~",
		] {
			read(text).xpect_eq(text);
		}
	}

	#[beet::test]
	fn writes_every_mark() {
		for (markdown, mrkdwn) in [
			(
				"**bold** and *italic* and ~~gone~~",
				"*bold* and _italic_ and ~gone~",
			),
			("**a _b_ c**", "*a _b_ c*"),
			("run `a < b`", "run `a &lt; b`"),
			("```rust\nlet a = &b;\n```", "```\nlet a = &amp;b;\n```"),
			("> one\n> two\n\nthree", "> one\n> two\n\nthree"),
			(
				"[the page](https://example.com/?c=1&d=2)",
				"<https://example.com/?c=1&amp;d=2|the page>",
			),
			("hi [@Ann](actor:slack:U7)", "hi <@U7>"),
			("hi [@Ann](actor:discord:7)", "hi @Ann"),
		] {
			SlackMarkup::write(markdown).xpect_eq(mrkdwn);
		}
	}

	/// Words that look like a mention ring nobody.
	#[beet::test]
	fn pings_nobody_unasked() {
		SlackMarkup::write("<!channel> <@U7> @here")
			.xpect_eq("&lt;!channel&gt; &lt;@U7&gt; @here");
	}

	#[beet::test]
	fn finds_who_is_mentioned() {
		SlackMarkup::users("<@U1> and <@U2|bo>, <@U1>")
			.xpect_eq(vec![SmolStr::from("U1"), "U2".into()]);
	}
}
