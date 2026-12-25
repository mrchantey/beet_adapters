//! [`PostHtml`], a vendor's HTML as a [`PostMarkup`] and back.
use super::markup::*;
use beet::prelude::*;
use std::ops::Range;

/// Reads the elements of a message's HTML as what they mark, by
/// [`PostMarkup::from_html`].
///
/// A list, a heading and a table are words of the text, written as Markdown
/// writes them, and an element that marks nothing is what it holds.
pub struct PostHtml<'a> {
	own: &'a OwnElement<'a>,
	markup: PostMarkup,
	/// Whether the last line holds anything, if only a space that shows.
	has_line: bool,
	/// Whether a block began or ended, so what comes next is on its own line.
	owes_break: bool,
	/// How many lists this is within.
	depth: usize,
}

/// Reads an element as the vendor means it, `false` where it means what HTML
/// does.
type OwnElement<'a> =
	dyn 'a + Fn(&BsxElement, &mut PostHtml<'a>) -> Result<bool>;

impl PostMarkup {
	/// What `nodes` say, as they come of [`PostHtml::parse`].
	///
	/// `own` reads the elements that are the vendor's own, ie whom it mentions,
	/// answering `false` for any other.
	pub fn from_html<'a>(
		nodes: &[BsxNode],
		own: &'a OwnElement<'a>,
	) -> Result<Self> {
		let mut reader = PostHtml {
			own,
			markup: default(),
			has_line: false,
			owes_break: false,
			depth: 0,
		};
		reader.read_all(nodes)?;
		reader.markup.xok()
	}

	/// The whole as HTML, whatever only looks like it escaped.
	///
	/// `own` writes a mark its vendor's way from the words under it, ie whom it
	/// mentions, `None` being as HTML does. A mention nobody writes is its
	/// words.
	pub fn to_html(
		&self,
		mut own: impl FnMut(&PostMark, &str) -> Option<String>,
	) -> String {
		self.write_html(0..self.text.len(), &self.spans, &mut own)
	}

	/// The words of `range` with `spans`, which are within it.
	fn write_html(
		&self,
		range: Range<usize>,
		mut spans: &[PostMarkupSpan],
		own: &mut dyn FnMut(&PostMark, &str) -> Option<String>,
	) -> String {
		let mut written = String::new();
		let mut offset = range.start;
		while let Some((span, rest)) = spans.split_first() {
			let inside = rest
				.iter()
				.take_while(|inner| inner.range.start < span.range.end)
				.count();
			let (inner, after) = rest.split_at(inside);
			// a block begins and ends its own lines
			let is_block = matches!(
				span.mark,
				PostMark::CodeBlock { .. } | PostMark::Quote
			);
			let before = &self.text[offset..span.range.start];
			let before = match is_block {
				true => before.strip_suffix('\n').unwrap_or(before),
				false => before,
			};
			written.push_str(&PostHtml::escape(before));
			let words = &self.text[span.range.clone()];
			let marked = own(&span.mark, words)
				.unwrap_or_else(|| self.write_html_span(span, inner, own));
			written.push_str(&marked);
			offset = span.range.end;
			if is_block && self.text[offset..range.end].starts_with('\n') {
				offset += 1;
			}
			spans = after;
		}
		written.push_str(&PostHtml::escape(&self.text[offset..range.end]));
		written
	}

	fn write_html_span(
		&self,
		span: &PostMarkupSpan,
		inner: &[PostMarkupSpan],
		own: &mut dyn FnMut(&PostMark, &str) -> Option<String>,
	) -> String {
		// what holds no mark of its own
		let words = &self.text[span.range.clone()];
		let mut within = |tag: &str| {
			let held = self.write_html(span.range.clone(), inner, own);
			format!("<{tag}>{held}</{tag}>")
		};
		match &span.mark {
			PostMark::Bold => within("strong"),
			PostMark::Italic => within("em"),
			PostMark::Strike => within("s"),
			PostMark::Quote => within("blockquote"),
			PostMark::Code => {
				format!("<code>{}</code>", html_ext::escape_xml_text(words))
			}
			PostMark::CodeBlock { language } => {
				let class = language
					.as_ref()
					.map(|language| {
						format!(
							" class=\"{}{}\"",
							PostHtml::LANGUAGE,
							html_ext::escape_xml_attribute(language)
						)
					})
					.unwrap_or_default();
				format!(
					"<pre><code{class}>{}</code></pre>",
					html_ext::escape_xml_text(words)
				)
			}
			PostMark::Link(url) => format!(
				"<a href=\"{}\">{}</a>",
				html_ext::escape_xml_attribute(&url.to_string()),
				PostHtml::escape(words)
			),
			PostMark::Mention(_) => PostHtml::escape(words),
		}
	}
}

impl<'a> PostHtml<'a> {
	/// What the class of a code block's language begins with.
	const LANGUAGE: &'static str = "language-";
	/// Written in an empty paragraph, which shows as an empty line.
	const NO_BREAK: char = '\u{a0}';
	/// How many elements within one another are followed.
	const DEEPEST: usize = 100;

	/// What `html` holds, which anybody may have written.
	///
	/// # Errors
	/// Errors where it does not read, and where its elements are within one
	/// another too deep to be followed, one never closed holding all after it.
	pub fn parse(html: &str) -> Result<Vec<BsxNode>> {
		if Self::is_deep(html) {
			bevybail!("its elements are over {} deep", Self::DEEPEST);
		}
		BsxNode::parse_document(html, &BsxParseConfig::html())?.xok()
	}

	fn is_deep(html: &str) -> bool {
		let mut depth = 0_usize;
		html.split('<').skip(1).any(|tag| {
			let is_void = ["br", "hr", "img"]
				.iter()
				.any(|void| tag.starts_with(void))
				|| tag.split('>').next().is_some_and(|tag| tag.ends_with('/'));
			match tag.starts_with('/') {
				true => depth = depth.saturating_sub(1),
				false if is_void => {}
				false => depth += 1,
			}
			depth > Self::DEEPEST
		})
	}

	/// The text of an attribute, `None` where it has none.
	pub fn attribute<'e>(
		element: &'e BsxElement,
		key: &str,
	) -> Option<&'e str> {
		element
			.attributes
			.iter()
			.find(|attribute| attribute.key == key)
			.and_then(|attribute| match &attribute.value {
				AttrValue::Str(value) => Some(value.as_str()),
				_ => None,
			})
	}

	/// Text as HTML shows it, line by line.
	pub fn escape(text: &str) -> String {
		html_ext::escape_xml_text(text).replace('\n', "<br>")
	}

	/// Read `nodes` where the reader stands.
	pub fn read_all(&mut self, nodes: &[BsxNode]) -> Result {
		for node in nodes {
			match node {
				BsxNode::Text(text) => self.words(text),
				BsxNode::Element(element) => self.read_element(element)?,
				_ => {}
			}
		}
		OK
	}

	fn read_element(&mut self, element: &BsxElement) -> Result {
		if (self.own)(element, self)? {
			return OK;
		}
		let children = element.children.as_slice();
		match element.tag.as_str() {
			"br" => {
				self.begin();
				self.markup.text.push('\n');
				self.has_line = false;
			}
			"strong" | "b" => self.marked(PostMark::Bold, children)?,
			"em" | "i" => self.marked(PostMark::Italic, children)?,
			"s" | "strike" | "del" => {
				self.marked(PostMark::Strike, children)?;
			}
			"code" => {
				let code = Self::raw(children);
				self.span(PostMark::Code, |reader| {
					reader.markup.text.push_str(&code);
					OK
				})?;
				self.has_line |= !code.is_empty();
			}
			"pre" => {
				let language = children.iter().find_map(|node| match node {
					BsxNode::Element(code) => Self::attribute(code, "class")?
						.split_ascii_whitespace()
						.find_map(|class| class.strip_prefix(Self::LANGUAGE)),
					_ => None,
				});
				self.code_block(language, children)?;
			}
			"blockquote" => {
				self.block(|reader| reader.marked(PostMark::Quote, children))?
			}
			"a" => self.read_link(element)?,
			"ul" | "ol" => self.read_list(element)?,
			"h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
				let level = element.tag[1..].parse::<usize>()?;
				self.block(|reader| {
					reader.lead(&format!("{} ", "#".repeat(level)));
					reader.read_all(children)
				})?;
			}
			"tr" => self.block(|reader| {
				let mut cells = 0;
				for node in children {
					if let BsxNode::Element(cell) = node {
						if cells > 0 {
							reader.lead(" | ");
						}
						cells += 1;
						reader.read_all(&cell.children)?;
					}
				}
				OK
			})?,
			// written `<p>&nbsp;</p>`, whose space the parser takes for one
			// between tags
			"p" if children.is_empty() => {
				self.block(|reader| {
					reader.lead("");
					OK
				})?;
			}
			"hr" => self.block(|reader| {
				// a blank line above, else Markdown reads a heading
				let gap = match reader.markup.text.is_empty() {
					true => "",
					false => "\n",
				};
				reader.lead(&format!("{gap}---"));
				OK
			})?,
			"p" | "div" | "table" | "caption" | "details" | "summary" => {
				self.block(|reader| reader.read_all(children))?;
			}
			_ => self.read_all(children)?,
		}
		OK
	}

	/// Each item on a line of its own, those of a list within one further in.
	fn read_list(&mut self, element: &BsxElement) -> Result {
		self.depth += 1;
		// the number before the first, which an ordered list may say
		let mut number = Self::attribute(element, "start")
			.and_then(|start| start.parse::<i64>().ok())
			.unwrap_or(1)
			.saturating_sub(1);
		for node in &element.children {
			let BsxNode::Element(item) = node else {
				continue;
			};
			number = number.saturating_add(1);
			let mark = match element.tag.as_str() {
				"ol" => format!("{number}. "),
				_ => "- ".to_string(),
			};
			let indent = "  ".repeat(self.depth - 1);
			self.block(|reader| {
				reader.lead(&format!("{indent}{mark}"));
				// its own first paragraph is on the same line
				match item.children.as_slice() {
					[BsxNode::Element(first), rest @ ..]
						if matches!(first.tag.as_str(), "p" | "div") =>
					{
						reader.read_all(&first.children)?;
						reader.owes_break = !rest.is_empty();
						reader.read_all(rest)
					}
					children => reader.read_all(children),
				}
			})?;
		}
		self.depth -= 1;
		OK
	}

	/// A link, its address alone where that is what it says.
	fn read_link(&mut self, element: &BsxElement) -> Result {
		let url = Self::attribute(element, "href").and_then(|url| {
			// an email address has no host to be absolute by
			match url.starts_with("mailto:") {
				true => Url::parse(url).ok(),
				false => Url::parse_absolute(url).ok(),
			}
		});
		let words = Self::raw(&element.children);
		match url {
			Some(url) if words.trim().is_empty() => {
				self.words(&url.to_string());
				OK
			}
			Some(url)
				if words.trim() != url.to_string()
					&& Self::attribute(element, "href")
						!= Some(words.trim()) =>
			{
				self.marked(PostMark::Link(url), &element.children)
			}
			_ => self.read_all(&element.children),
		}
	}

	// ---- what is written of it ----

	/// Put whatever comes next on its own line, where a block came before.
	fn begin(&mut self) {
		if core::mem::take(&mut self.owes_break) {
			self.markup.text.push('\n');
			self.has_line = false;
		}
	}

	/// `text` as HTML shows it, any run of spaces being one.
	pub fn words(&mut self, text: &str) {
		for char in text.chars() {
			let is_space = char.is_ascii_whitespace();
			let is_first = !self.has_line || self.owes_break;
			if is_space && (is_first || self.markup.text.ends_with([' ', '\n']))
			{
				continue;
			}
			self.begin();
			self.has_line = true;
			self.markup.text.push(match char {
				Self::NO_BREAK => ' ',
				_ if is_space => ' ',
				char => char,
			});
		}
	}

	/// What a line opens with, as it is.
	fn lead(&mut self, text: &str) {
		self.begin();
		self.markup.text.push_str(text);
		self.has_line = true;
	}

	/// Whatever `read` adds, on lines of its own.
	fn block(&mut self, read: impl FnOnce(&mut Self) -> Result) -> Result {
		self.owes_break |= self.has_line;
		read(self)?;
		self.owes_break |= self.has_line;
		OK
	}

	/// `nodes` as code on lines of its own.
	pub fn code_block(
		&mut self,
		language: Option<&str>,
		nodes: &[BsxNode],
	) -> Result {
		let language = language.map(SmolStr::new);
		let code = Self::raw(nodes);
		self.block(|reader| {
			reader.span(PostMark::CodeBlock { language }, |reader| {
				reader.markup.text.push_str(code.trim_matches('\n'));
				reader.has_line = true;
				OK
			})
		})
	}

	fn marked(&mut self, mark: PostMark, children: &[BsxNode]) -> Result {
		self.span(mark, |reader| reader.read_all(children))
	}

	/// Mark everything `read` adds to the text but the spaces around it.
	pub fn span(
		&mut self,
		mark: PostMark,
		read: impl FnOnce(&mut Self) -> Result,
	) -> Result {
		self.begin();
		let start = self.markup.text.len();
		let index = self.markup.spans.len();
		read(self)?;
		let held = &self.markup.text[start..];
		let end = start + held.trim_end().len();
		let start = start + held.len() - held.trim_start().len();
		if start < end {
			self.markup.spans.insert(index, PostMarkupSpan {
				range: start..end,
				mark,
			});
		}
		OK
	}

	/// The words of `nodes` as they were typed.
	pub fn raw(nodes: &[BsxNode]) -> String {
		nodes
			.iter()
			.map(|node| match node {
				BsxNode::Text(text) => {
					text.replace(Self::NO_BREAK, " ").replace('\r', "")
				}
				BsxNode::Element(element) if element.tag == "br" => "\n".into(),
				BsxNode::Element(element) => Self::raw(&element.children),
				_ => String::new(),
			})
			.collect()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// What nobody closes is refused, before anything follows it down.
	#[beet::test]
	fn refuses_what_is_deep() {
		let nested = |depth: usize| {
			format!("{}x{}", "<b>".repeat(depth), "</b>".repeat(depth))
		};
		PostHtml::parse(&nested(100)).xpect_ok();
		PostHtml::parse(&nested(101)).xpect_err();
		PostHtml::parse(&"<div>".repeat(100_000)).xpect_err();
		// what holds nothing is no deeper for it
		PostHtml::parse(&"<br><img src='a'><hr/><p>x</p>".repeat(500))
			.xpect_ok();
	}

	fn read(html: &str) -> String {
		let nodes = PostHtml::parse(html).unwrap();
		PostMarkup::from_html(&nodes, &|element, reader| {
			let is_own = element.tag == "who";
			if is_own {
				reader.words("@somebody");
			}
			is_own.xok()
		})
		.unwrap()
		.to_markdown()
	}

	/// What one vendor's own tests do not reach: the language where HTML has
	/// it, and an element nobody else knows.
	#[beet::test]
	fn reads_what_html_means() {
		read("<p>see</p><pre><code class=\"x language-rust\">let a = &amp;b;\n</code></pre>")
			.as_str()
			.xpect_eq("see\n```rust\nlet a = &b;\n```");
		read("<pre><code>a\n  b</code></pre>")
			.as_str()
			.xpect_eq("```\na\n  b\n```");
		read("ask <who/>, <span>now</span>")
			.as_str()
			.xpect_eq("ask @somebody, now");
		read("<ol start=\"3\"><li>sow</li><li>water</li></ol>")
			.as_str()
			.xpect_eq("3. sow\n4. water");
		read("above<hr>below")
			.as_str()
			.xpect_eq("above\n\n---\nbelow");
		read("<details><summary>more</summary>seeds</details>")
			.as_str()
			.xpect_eq("more\nseeds");
		read("<a href=\"mailto:ann@example.org\">write</a>")
			.as_str()
			.xpect_eq("[write](mailto:ann@example.org)");
	}

	#[beet::test]
	fn writes_as_html_does() {
		let write = |markdown: &str| {
			PostMarkup::parse(markdown).to_html(|mark, words| {
				matches!(mark, PostMark::Mention(_))
					.then(|| format!("<who>{words}</who>"))
			})
		};
		for (markdown, html) in [
			(
				"see\n```rust\nlet a = &b;\na\n```\ndone",
				"see<pre><code class=\"language-rust\">let a = &amp;b;\na\
				 </code></pre>done",
			),
			("```\na\n```", "<pre><code>a</code></pre>"),
			("**[@Ann](actor:a:1)**", "<strong><who>@Ann</who></strong>"),
			("<who>", "&lt;who&gt;"),
		] {
			write(markdown).as_str().xpect_eq(html);
			if !markdown.contains("Ann") {
				read(html).as_str().xpect_eq(markdown);
			}
		}
	}
}
