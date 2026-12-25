//! [`TeamsMarkup`], the HTML of a Teams message as Markdown and back.
use super::ids::*;
use super::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::cell::RefCell;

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
		let pictures = RefCell::new(Vec::new());
		let own = |element: &BsxElement,
		           reader: &mut PostHtml|
		 -> Result<bool> {
			let children = element.children.as_slice();
			match element.tag.as_str() {
				"pre" | "codeblock" => {
					let language = PostHtml::attribute(element, "class")
						.filter(|class| {
							!class.is_empty() && *class != Self::NO_LANGUAGE
						});
					reader.code_block(language, children)?;
				}
				"at" => {
					let name = format!("@{}", PostHtml::raw(children).trim());
					match Self::mentioned(element, mentions) {
						Some(user) if user == me => {}
						Some(user) => {
							let user = TeamsIds::actor(&user)?;
							reader.span(PostMark::Mention(user), |reader| {
								reader.words(&name);
								OK
							})?;
						}
						None => reader.words(&name),
					}
				}
				"emoji" => {
					if let Some(emoji) = PostHtml::attribute(element, "alt") {
						reader.words(emoji);
					}
				}
				// one kept with the message is one of its files, and any other
				// is where it is
				"img" => {
					let source =
						PostHtml::attribute(element, "src").unwrap_or_default();
					match Self::hosted(source) {
						Some(id) => {
							let mut pictures = pictures.borrow_mut();
							if !pictures.contains(&id) {
								pictures.push(id);
							}
						}
						None if source.starts_with("https://") => {
							reader.words(source);
						}
						None => {}
					}
				}
				// each stands for something of the message's own
				"attachment" | "systemEventMessage" => {}
				_ => return false.xok(),
			}
			true.xok()
		};
		let markup = PostMarkup::from_html(&Self::nodes(body.content()), &own)?;
		TeamsRead {
			markdown: markup.to_markdown().trim().to_string(),
			pictures: pictures.into_inner(),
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
			match (element.tag.as_str(), PostHtml::attribute(element, "id")) {
				("attachment", Some(id)) if Some(id) == quoted => {
					before.push_str(&Self::attachment(id));
				}
				("attachment", Some(id)) => {
					after.push_str(&Self::attachment(id));
				}
				("img", _)
					if let Some(source) =
						PostHtml::attribute(element, "src") =>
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

	/// Markdown as Teams takes it. Whatever only looks like a mark of its is
	/// escaped, so `<at>` typed by hand rings nobody.
	pub fn write(markdown: &str) -> TeamsWritten {
		let mut mentions = Vec::new();
		let html = PostMarkup::parse(markdown).to_html(|mark, words| {
			match mark {
				PostMark::CodeBlock { language } => {
					let language = language
						.as_deref()
						.filter(|language| Self::LANGUAGES.contains(language))
						.unwrap_or(Self::NO_LANGUAGE);
					Some(format!(
						"<codeblock class=\"{language}\"><code>{}</code>\
						 </codeblock>",
						PostHtml::escape(words)
					))
				}
				PostMark::Mention(actor) => {
					// one of another product stays its name
					let user = TeamsIds::user(actor).ok()?;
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
					Some(format!(
						"<at id=\"{id}\">{}</at>",
						PostHtml::escape(name)
					))
				}
				_ => None,
			}
		});
		TeamsWritten { html, mentions }
	}

	/// Whom `<at id="0">` names, by the message's own list of them, `None` for a
	/// channel, a team or a tag.
	fn mentioned(
		element: &BsxElement,
		mentions: &[TeamsMention],
	) -> Option<SmolStr> {
		let id = PostHtml::attribute(element, "id")?.parse::<i64>().ok()?;
		mentions
			.iter()
			.find(|mention| mention.id == id)
			.and_then(TeamsMention::user)
			.and_then(|user| user.id.clone())
	}

	/// The id of a picture kept with the message, `None` for one elsewhere.
	fn hosted(source: &str) -> Option<SmolStr> {
		source
			.split_once("/hostedContents/")
			.and_then(|(_, rest)| rest.strip_suffix("/$value"))
			.filter(|id| !id.is_empty() && !id.contains('/'))
			.map(SmolStr::new)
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
