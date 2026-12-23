//! [`TeamsMarkup`], the HTML of a Teams message as Markdown and back.
use super::ids::*;
use super::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The elements Teams shows, by
/// [Send chatMessage](https://learn.microsoft.com/en-us/graph/api/chatmessage-post)
/// and
/// [Format text in cards](https://learn.microsoft.com/en-us/microsoftteams/platform/task-modules-and-cards/cards/cards-format).
pub(super) struct TeamsMarkup;

/// A body as it is read.
#[derive(Debug, Default, PartialEq)]
pub(super) struct TeamsRead {
	pub markdown: String,
	/// The ids of the pictures standing in it, in order.
	pub pictures: Vec<SmolStr>,
}

/// A body as it is sent.
#[derive(Debug, Default, PartialEq)]
pub(super) struct TeamsWritten {
	pub html: String,
	/// Whom each `<at>` of it names.
	pub mentions: Vec<serde_json::Value>,
}

impl TeamsMarkup {
	/// The languages a code block may be of, by
	/// [Send chatMessage](https://learn.microsoft.com/en-us/graph/api/chatmessage-post).
	const LANGUAGES: &'static [&'static str] = &[
		"bash",
		"c",
		"cpp",
		"csharp",
		"css",
		"dart",
		"dockerfile",
		"dos",
		"go",
		"graphql",
		"html",
		"http",
		"java",
		"javascript",
		"json",
		"jsp",
		"jsx",
		"kotlin",
		"markdown",
		"objectivec",
		"octave",
		"perl",
		"php",
		"powershell",
		"python",
		"r",
		"ruby",
		"rust",
		"scala",
		"scss",
		"shell",
		"sql",
		"swift",
		"typescript",
		"vbnet",
		"vbscript",
		"verilog",
		"vhdl",
		"xml",
		"yaml",
	];
	const NO_LANGUAGE: &'static str = "plaintext";

	/// `body` as Markdown, whoever `me` is being left out of those it
	/// mentions.
	pub fn read(
		body: &TeamsBody,
		mentions: &[TeamsMention],
		me: &str,
	) -> Result<TeamsRead> {
		if !body.is_html() {
			return TeamsRead {
				markdown: PostMarkup::plain(body.content().trim())
					.to_markdown(),
				pictures: Vec::new(),
			}
			.xok();
		}
		let nodes = Self::nodes(body.content());
		let mut reader = MarkupReader {
			mentions,
			me,
			markup: default(),
			has_line: false,
			owes_break: false,
			depth: 0,
			pictures: Vec::new(),
		};
		reader.read_all(&nodes)?;
		TeamsRead {
			markdown: reader.markup.to_markdown().trim().to_string(),
			pictures: reader.pictures,
		}
		.xok()
	}

	/// What `html` holds, all of it one text where it does not read.
	fn nodes(html: &str) -> Vec<BsxNode> {
		BsxNode::parse_document(html, &BsxParseConfig::html())
			.unwrap_or_else(|_| vec![BsxNode::Text(html.into())])
	}

	/// The tags of `html` that hold what a new text must not lose: a message
	/// answered, before it, then each picture and file.
	pub fn kept(body: &TeamsBody, quoted: Option<&str>) -> (String, String) {
		let mut before = String::new();
		let mut after = String::new();
		if body.is_html() {
			Self::keep(
				&Self::nodes(body.content()),
				quoted,
				&mut before,
				&mut after,
			);
		}
		(before, after)
	}

	fn keep(
		nodes: &[BsxNode],
		quoted: Option<&str>,
		before: &mut String,
		after: &mut String,
	) {
		for node in nodes {
			let BsxNode::Element(element) = node else {
				continue;
			};
			match (element.tag.as_str(), Self::attribute(element, "id")) {
				("attachment", Some(id)) if Some(id) == quoted => {
					before.push_str(&Self::attachment(id));
				}
				("attachment", Some(id)) => {
					after.push_str(&Self::attachment(id));
				}
				("img", _)
					if let Some(source) = Self::attribute(element, "src") =>
				{
					after.push_str(&Self::picture(source));
				}
				_ => Self::keep(&element.children, quoted, before, after),
			}
		}
	}

	/// Where the attachment `id` stands in a body.
	pub fn attachment(id: &str) -> String {
		format!(
			"<attachment id=\"{}\"></attachment>",
			html_ext::escape_xml_attribute(id)
		)
	}

	pub fn picture(source: &str) -> String {
		format!("<img src=\"{}\">", html_ext::escape_xml_attribute(source))
	}

	fn attribute<'a>(element: &'a BsxElement, key: &str) -> Option<&'a str> {
		element
			.attributes
			.iter()
			.find(|attribute| attribute.key == key)
			.and_then(|attribute| match &attribute.value {
				AttrValue::Str(value) => Some(value.as_str()),
				_ => None,
			})
	}

	/// Markdown as Teams takes it. Whatever only looks like a mark of its is
	/// escaped, so `<at>` typed by hand rings nobody.
	pub fn write(markdown: &str) -> TeamsWritten {
		let markup = PostMarkup::parse(markdown);
		let mut mentions = Vec::new();
		let html = Self::write_range(
			&markup.text,
			0..markup.text.len(),
			&markup.spans,
			&mut mentions,
		);
		TeamsWritten { html, mentions }
	}

	/// The words of `range` with `spans`, which are within it.
	fn write_range(
		text: &str,
		range: core::ops::Range<usize>,
		mut spans: &[PostMarkupSpan],
		mentions: &mut Vec<serde_json::Value>,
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
			let before = &text[offset..span.range.start];
			let before = match is_block {
				true => before.strip_suffix('\n').unwrap_or(before),
				false => before,
			};
			written.push_str(&Self::escape(before));
			written.push_str(&Self::write_span(text, span, inner, mentions));
			offset = span.range.end;
			if is_block && text[offset..range.end].starts_with('\n') {
				offset += 1;
			}
			spans = after;
		}
		written.push_str(&Self::escape(&text[offset..range.end]));
		written
	}

	fn write_span(
		text: &str,
		span: &PostMarkupSpan,
		inner: &[PostMarkupSpan],
		mentions: &mut Vec<serde_json::Value>,
	) -> String {
		// what holds no mark of its own
		let words = &text[span.range.clone()];
		let mut within = |tag: &str| {
			let held =
				Self::write_range(text, span.range.clone(), inner, mentions);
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
				let language = language
					.as_deref()
					.filter(|language| Self::LANGUAGES.contains(language))
					.unwrap_or(Self::NO_LANGUAGE);
				format!(
					"<codeblock class=\"{language}\"><code>{}</code></codeblock>",
					Self::escape(words)
				)
			}
			PostMark::Link(url) => format!(
				"<a href=\"{}\">{}</a>",
				html_ext::escape_xml_attribute(&url.to_string()),
				Self::escape(words)
			),
			PostMark::Mention(actor) => match TeamsIds::user(actor) {
				Ok(user) => {
					let name = words.strip_prefix('@').unwrap_or(words);
					let id = mentions.len();
					mentions.push(serde_json::json!({
						"id": id,
						"mentionText": name,
						"mentioned": { "user": {
							"id": user,
							"displayName": name,
							"userIdentityType": "aadUser",
						}},
					}));
					format!("<at id=\"{id}\">{}</at>", Self::escape(name))
				}
				// one of another product stays its name
				Err(_) => Self::escape(words),
			},
		}
	}

	fn escape(text: &str) -> String {
		html_ext::escape_xml_text(text).replace('\n', "<br>")
	}
}

struct MarkupReader<'a> {
	mentions: &'a [TeamsMention],
	me: &'a str,
	markup: PostMarkup,
	/// Whether the last line holds anything, if only a space that shows.
	has_line: bool,
	/// Whether a block began or ended, so what comes next is on its own line.
	owes_break: bool,
	/// How many lists this is within.
	depth: usize,
	pictures: Vec<SmolStr>,
}

impl MarkupReader<'_> {
	/// Written by Teams in an empty paragraph, which shows as an empty line.
	const NO_BREAK: char = '\u{a0}';

	fn read_all(&mut self, nodes: &[BsxNode]) -> Result {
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
			"pre" | "codeblock" => {
				let language = TeamsMarkup::attribute(element, "class")
					.filter(|class| {
						!class.is_empty() && *class != TeamsMarkup::NO_LANGUAGE
					})
					.map(SmolStr::new);
				let code = Self::raw(children);
				self.block(|reader| {
					reader.span(PostMark::CodeBlock { language }, |reader| {
						reader.markup.text.push_str(code.trim_matches('\n'));
						reader.has_line = true;
						OK
					})
				})?;
			}
			"blockquote" => {
				self.block(|reader| reader.marked(PostMark::Quote, children))?
			}
			"a" => self.read_link(element)?,
			"at" => self.read_mention(element)?,
			"emoji" => {
				if let Some(emoji) = TeamsMarkup::attribute(element, "alt") {
					self.words(emoji);
				}
			}
			"img" => self.read_picture(element),
			// each stands for something of the message's own
			"attachment" | "systemEventMessage" => {}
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
			"p" | "div" | "table" => {
				self.block(|reader| reader.read_all(children))?;
			}
			_ => self.read_all(children)?,
		}
		OK
	}

	/// Each item on a line of its own, those of a list within one further in.
	fn read_list(&mut self, element: &BsxElement) -> Result {
		self.depth += 1;
		let mut number = 0;
		for node in &element.children {
			let BsxNode::Element(item) = node else {
				continue;
			};
			number += 1;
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
		let url = TeamsMarkup::attribute(element, "href")
			.and_then(|url| Url::parse_absolute(url).ok());
		let words = Self::raw(&element.children);
		match url {
			Some(url) if words.trim().is_empty() => {
				self.words(&url.to_string());
				OK
			}
			Some(url)
				if words.trim() != url.to_string()
					&& TeamsMarkup::attribute(element, "href")
						!= Some(words.trim()) =>
			{
				self.marked(PostMark::Link(url), &element.children)
			}
			_ => self.read_all(&element.children),
		}
	}

	/// Whoever `<at id="0">` names, by the message's own list of them.
	fn read_mention(&mut self, element: &BsxElement) -> Result {
		let user = TeamsMarkup::attribute(element, "id")
			.and_then(|id| id.parse::<i64>().ok())
			.and_then(|id| {
				self.mentions.iter().find(|mention| mention.id == id)
			})
			.and_then(TeamsMention::user)
			.and_then(|user| user.id.clone());
		let name = format!("@{}", Self::raw(&element.children).trim());
		match user {
			Some(user) if user == self.me => OK,
			Some(user) => self.span(
				PostMark::Mention(TeamsIds::actor(&user)?),
				|reader| {
					reader.words(&name);
					OK
				},
			),
			// a channel, a team or a tag
			None => {
				self.words(&name);
				OK
			}
		}
	}

	/// A picture kept with the message is one of its files, and any other is
	/// where it is.
	fn read_picture(&mut self, element: &BsxElement) {
		let Some(source) = TeamsMarkup::attribute(element, "src") else {
			return;
		};
		let hosted = source
			.split_once("/hostedContents/")
			.and_then(|(_, rest)| rest.strip_suffix("/$value"))
			.filter(|id| !id.is_empty() && !id.contains('/'));
		match hosted {
			Some(id) => {
				let id = SmolStr::new(id);
				if !self.pictures.contains(&id) {
					self.pictures.push(id);
				}
			}
			None if source.starts_with("https://") => self.words(source),
			None => {}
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
	fn words(&mut self, text: &str) {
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

	fn marked(&mut self, mark: PostMark, children: &[BsxNode]) -> Result {
		self.span(mark, |reader| reader.read_all(children))
	}

	/// Mark everything `read` adds to the text but the spaces around it.
	fn span(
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
	fn raw(nodes: &[BsxNode]) -> String {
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

	fn html(content: &str) -> TeamsBody {
		TeamsBody {
			content_type: "html".into(),
			content: Some(content.into()),
		}
	}

	fn mention(id: i64, user: &str) -> TeamsMention {
		TeamsMention {
			id,
			mentioned: Some(TeamsFrom {
				user: Some(TeamsIdentity {
					id: Some(user.into()),
					display_name: None,
				}),
				..default()
			}),
		}
	}

	fn read(content: &str) -> TeamsRead {
		TeamsMarkup::read(
			&html(content),
			&[mention(0, "U7"), mention(1, "ME")],
			"ME",
		)
		.unwrap()
	}

	/// The bodies of
	/// <https://learn.microsoft.com/en-us/graph/api/chatmessage-post> and
	/// <https://learn.microsoft.com/en-us/microsoftteams/platform/task-modules-and-cards/cards/cards-format>.
	#[beet::test]
	fn reads_every_mark() {
		for (html, markdown) in [
			("Hello World", "Hello World"),
			(
				"<p>bold: <strong>Bold Text</strong></p><p>italic: \
				 <em>Italic Text</em></p><p>strikethrough: <strike>Strike \
				 text</strike></p>",
				"bold: **Bold Text**\nitalic: _Italic Text_\nstrikethrough: \
				 ~~Strike text~~",
			),
			(
				"<h1>Header 1</h1><h3>Header 3</h3>",
				"# Header 1\n### Header 3",
			),
			(
				"bullet list <ul><li>text</li><li><p>more</p></li></ul>",
				"bullet list \n- text\n- more",
			),
			(
				"<ol><li>one<ul><li>in</li></ul></li><li>two</li></ol>",
				"1. \
			  one\n  - in\n2. two",
			),
			(
				"<p>hyperlink: <a href=\"https://www.example.com/?a=1&amp;b=2\">\
				 Example</a></p>",
				"hyperlink: [Example](https://www.example.com/?a=1&b=2)",
			),
			(
				"<a href=\"https://example.com/a\">https://example.com/a</a>",
				"https://example.com/a",
			),
			(
				"<blockquote>one<br>two</blockquote><p>three</p>",
				"> one\n> two\nthree",
			),
			(
				"\n<codeblock class=\"rust\"><code>let a = &amp;b;<br>a\
				 </code></codeblock>",
				"```rust\nlet a = &b;\na\n```",
			),
			("run <code>a &lt; b</code>", "run `a < b`"),
			(
				"<at id=\"0\">Jane Smith</at> and <at id=\"7\">General</at>",
				"[@Jane Smith](actor:microsoft_teams:U7) and @General",
			),
			("<at id=\"1\">Me</at>&nbsp;hi", "hi"),
			("<p>one</p>\n<p>&nbsp;</p>\n<p>two</p>", "one\n\ntwo"),
			("<div><div>one</div>\n<div>two</div></div>", "one\ntwo"),
			(
				"<table><tbody><tr><td>a</td><td>b</td></tr>\
				 <tr><td>c</td><td>d</td></tr></tbody></table>",
				"a | b\nc | d",
			),
			(
				"nice <emoji id=\"like\" alt=\"👍\" title=\"Like\"></emoji>",
				"nice 👍",
			),
			(
				"<p></p>\n<attachment id=\"1728422677844\"></attachment>\ntest \
				 reply\n<p></p>",
				"test reply",
			),
			("<systemEventMessage/>", ""),
			("a < b and <never closed", "a < b and <never closed"),
		] {
			read(html).markdown.as_str().xpect_eq(markdown);
		}
	}

	/// Only what is kept with the message is asked for as a file.
	#[beet::test]
	fn a_picture_is_a_file() {
		let found = read(
			"<div>look<img height=\"63\" src=\"https://graph.microsoft.com/v1.0/chats/19:2da4@thread.v2/messages/1/hostedContents/aWQ9eF8/$value\" width=\"67\"></div>\
			 <img src=\"https://example.com/cat.gif\">\
			 <img src=\"https://graph.microsoft.com/v1.0/me/messages\">",
		);
		found.pictures.xpect_eq(vec![SmolStr::new("aWQ9eF8")]);
		found.markdown.as_str().xpect_contains("cat.gif");
	}

	#[beet::test]
	fn plain_text_is_no_markup() {
		TeamsMarkup::read(
			&TeamsBody {
				content_type: "text".into(),
				content: Some("a <b> & c".into()),
			},
			&[],
			"ME",
		)
		.unwrap()
		.markdown
		.as_str()
		.xpect_eq("a <b> & c");
	}

	#[beet::test]
	fn writes_every_mark() {
		for (markdown, html) in [
			(
				"**bold** and *italic* and ~~gone~~",
				"<strong>bold</strong> and <em>italic</em> and <s>gone</s>",
			),
			("**a _b_ c**", "<strong>a <em>b</em> c</strong>"),
			("run `a < b`", "run <code>a &lt; b</code>"),
			(
				"see\n```rust\nlet a = &b;\na\n```\ndone",
				"see<codeblock class=\"rust\"><code>let a = &amp;b;<br>a\
				 </code></codeblock>done",
			),
			(
				"```klingon\nqa\n```",
				"<codeblock class=\"plaintext\"><code>qa</code></codeblock>",
			),
			(
				"> one\n> two\n\nthree",
				"<blockquote>one<br>two</blockquote><br>three",
			),
			(
				"[the page](https://example.com/?c=1&d=2)",
				"<a href=\"https://example.com/?c=1&amp;d=2\">the page</a>",
			),
			("hi [@Ann](actor:discord:7)", "hi @Ann"),
			// what only looks like a mark rings nobody
			("<at id=\"0\">Ann</at>", "&lt;at id=\"0\"&gt;Ann&lt;/at&gt;"),
		] {
			TeamsMarkup::write(markdown).html.as_str().xpect_eq(html);
		}
	}

	#[beet::test]
	fn a_mention_names_somebody() {
		let written = TeamsMarkup::write(
			"[@Ann](actor:microsoft_teams:U7), [@Bo](actor:microsoft_teams:U8)",
		);
		written
			.html
			.as_str()
			.xpect_eq("<at id=\"0\">Ann</at>, <at id=\"1\">Bo</at>");
		written.mentions[1].clone().xpect_eq(serde_json::json!({
			"id": 1, "mentionText": "Bo", "mentioned": {"user": {
				"id": "U8", "displayName": "Bo", "userIdentityType": "aadUser",
			}},
		}));
	}

	/// What a new text leaves of a message.
	#[beet::test]
	fn an_edit_keeps_what_is_attached() {
		TeamsMarkup::kept(
			&html(
				"<attachment id=\"1\"></attachment><p>old<img \
				 src=\"https://e.com/a\"></p><attachment id=\"F\"></attachment>",
			),
			Some("1"),
		)
		.xpect_eq((
			"<attachment id=\"1\"></attachment>".to_string(),
			"<img src=\"https://e.com/a\"><attachment id=\"F\"></attachment>"
				.to_string(),
		));
	}
}
