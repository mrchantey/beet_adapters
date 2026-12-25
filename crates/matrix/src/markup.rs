//! [`MatrixMarkup`], Markdown as a room shows it and back.
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::cell::Cell;

/// The words of a [message](https://spec.matrix.org/latest/client-server-api/#mroommessage-msgtypes),
/// plain in its `body` and as HTML in its `formatted_body`.
pub(crate) struct MatrixMarkup;

/// Words as an event holds them.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MatrixWritten {
	/// Their Markdown.
	pub markdown: String,
	pub body: String,
	/// `None` where nothing is marked.
	pub html: Option<String>,
	/// Whom they mention, each once.
	pub mentions: Vec<SmolStr>,
}

/// Words as they were read.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct MatrixRead {
	pub markdown: String,
	/// Whether they are to the account by name.
	pub mentions_me: bool,
}

impl MatrixMarkup {
	const FORMAT: &'static str = "org.matrix.custom.html";
	/// How deep a client is to follow elements, from
	/// <https://spec.matrix.org/latest/client-server-api/#mroommessage-msgtypes>.
	const DEEPEST: usize = 100;
	/// The schemes an `href` may have, from
	/// <https://spec.matrix.org/latest/client-server-api/#mroommessage-msgtypes>.
	const SCHEMES: [&'static str; 5] =
		["https:", "http:", "ftp:", "mailto:", "magnet:"];
	/// <https://spec.matrix.org/latest/appendices/#matrixto-navigation>
	const LINK: &'static str = "https://matrix.to/#/";

	/// `markdown` as a message has it, `me` being nobody it need ring.
	pub fn write(markdown: &str, me: &str) -> MatrixWritten {
		let markup = PostMarkup::parse(markdown);
		let mut mentions = Vec::<SmolStr>::new();
		let html = markup.to_html(|mark, words| {
			let actor = match mark {
				PostMark::Mention(actor) => actor,
				PostMark::Link(url) => {
					return Self::unfollowed(&url.to_string(), words);
				}
				_ => return None,
			};
			// one of another product stays its name
			let user = MatrixIds::user(actor).ok()?;
			let name = words.strip_prefix('@').unwrap_or(words);
			let href = format!(
				"{}{}",
				Self::LINK,
				percent_ext::encode(&user, percent_ext::PATH_SAFE)
			);
			if user != me && !mentions.contains(&user) {
				mentions.push(user);
			}
			Some(format!(
				"<a href=\"{}\">{}</a>",
				html_ext::escape_xml_attribute(&href),
				PostHtml::escape(name)
			))
		});
		MatrixWritten {
			markdown: markdown.to_string(),
			body: markup.to_plain(),
			html: (!markup.spans.is_empty()).then_some(html),
			mentions,
		}
	}

	/// A link in words where `address` is of a scheme no client keeps in an
	/// `href`, `None` for one it does.
	fn unfollowed(address: &str, words: &str) -> Option<String> {
		let is_followed = Self::SCHEMES
			.iter()
			.any(|scheme| address.starts_with(scheme));
		(!is_followed).then(|| match words == address {
			true => PostHtml::escape(words),
			false => PostHtml::escape(&format!("{words} ({address})")),
		})
	}

	/// What the words of `content` say, `me` being who reads them.
	pub fn read(content: &Json, me: &str) -> MatrixRead {
		let body = content["body"].as_str().unwrap_or_default();
		let is_answer = content["m.relates_to"]["m.in_reply_to"].is_object();
		let body = match is_answer {
			true => Self::without_quote(body),
			false => body,
		};
		let names_me = Cell::new(false);
		let markdown = content["formatted_body"]
			.as_str()
			.filter(|_| content["format"] == Self::FORMAT)
			.filter(|html| !Self::is_deep(html))
			.and_then(|html| Self::read_html(html, me, &names_me).ok())
			.filter(|markdown| !markdown.is_empty())
			.unwrap_or_else(|| PostMarkup::plain(body.trim()).to_markdown());
		MatrixRead {
			markdown,
			// who is mentioned is said, but by a client that does not
			mentions_me: match &content["m.mentions"] {
				Json::Object(mentions) => mentions
					.get("user_ids")
					.and_then(Json::as_array)
					.is_some_and(|users| users.iter().any(|user| user == me)),
				_ => names_me.get() || body.contains(me),
			},
		}
	}

	fn read_html(
		html: &str,
		me: &str,
		names_me: &Cell<bool>,
	) -> Result<String> {
		let nodes = BsxNode::parse_document(html, &BsxParseConfig::html())?;
		let own = |element: &BsxElement, reader: &mut PostHtml| {
			match element.tag.as_str() {
				// what is answered, which old clients put before the answer
				"mx-reply" => {}
				"a" => {
					let user = PostHtml::attribute(element, "href")
						.and_then(Self::linked_user);
					let Some(user) = user else {
						return false.xok();
					};
					if user == me {
						names_me.set(true);
						return true.xok();
					}
					let name = PostHtml::raw(&element.children);
					let name =
						format!("@{}", name.trim().trim_start_matches('@'));
					let actor = MatrixIds::actor(&user)?;
					reader.span(PostMark::Mention(actor), |reader| {
						reader.words(&name);
						OK
					})?;
				}
				// a picture among words, ie an emoji of the room's own
				"img" => {
					if let Some(alt) = PostHtml::attribute(element, "alt") {
						reader.words(alt);
					}
				}
				_ => return false.xok(),
			}
			true.xok()
		};
		let markup = PostMarkup::from_html(&nodes, &own)?;
		let markdown = markup.to_markdown();
		let markdown = markdown.trim();
		// what came after the account's own name
		match names_me.get() {
			true => markdown.trim_start_matches([':', ',']).trim_start(),
			false => markdown,
		}
		.to_string()
		.xok()
	}

	/// Whom a link names, by
	/// <https://spec.matrix.org/latest/appendices/#uris>.
	fn linked_user(href: &str) -> Option<SmolStr> {
		let user = match href.strip_prefix(Self::LINK) {
			Some(id) => id.to_string(),
			None => format!("@{}", href.strip_prefix("matrix:u/")?),
		};
		let user = user.split('?').next()?;
		percent_ext::decode(user, false)
			.xsome()
			.filter(|user| user.starts_with('@') && user.contains(':'))
	}

	/// `body` without what it answers, which old clients quoted first as
	/// `> <@ann:example.org> what was said`.
	fn without_quote(body: &str) -> &str {
		if !body.starts_with("> <@") && !body.starts_with("> * <@") {
			return body;
		}
		let mut rest = body;
		while rest.starts_with("> ") {
			rest = rest.split_once('\n').map_or("", |(_, rest)| rest);
		}
		rest.trim_start()
	}

	/// Whether elements are nested past where they are followed, one never
	/// closed holding all after it.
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
}

impl MatrixWritten {
	/// Into `content`, over whatever words it held, ringing `rings` alone.
	pub fn put(&self, content: &mut Json, rings: &[SmolStr]) {
		content["body"] = self.body.as_str().into();
		match &self.html {
			Some(html) => {
				content["format"] = MatrixMarkup::FORMAT.into();
				content["formatted_body"] = html.as_str().into();
			}
			None => {
				if let Some(content) = content.as_object_mut() {
					content.remove("format");
					content.remove("formatted_body");
				}
			}
		}
		// said even of nobody, else names are looked for among the words
		content["m.mentions"] = match rings.is_empty() {
			true => json!({}),
			false => json!({ "user_ids": rings }),
		};
	}
}

#[cfg(test)]
mod test {
	use super::*;

	const ME: &str = "@garden:example.org";

	fn html(html: &str) -> MatrixRead {
		MatrixMarkup::read(
			&json!({
				"msgtype": "m.text", "body": "plain",
				"format": "org.matrix.custom.html", "formatted_body": html,
			}),
			ME,
		)
	}

	#[beet::test]
	fn writes_what_a_room_shows() {
		let written = MatrixMarkup::write(
			"**[@Ann](actor:matrix:~40ann~3Aexample.org)**, a < b\nsow",
			ME,
		);
		written.body.as_str().xpect_eq("@Ann, a < b\nsow");
		written.html.as_deref().unwrap().xpect_eq(
			"<strong><a href=\"https://matrix.to/#/@ann:example.org\">Ann</a>\
			 </strong>, a &lt; b<br>sow",
		);
		written
			.mentions
			.xpect_eq(vec![SmolStr::new("@ann:example.org")]);
		// an address no client would follow is said in words
		let written = MatrixMarkup::write(
			"[call](tel://1) or [write](mailto:ann@example.org)",
			ME,
		);
		written.html.as_deref().unwrap().xpect_eq(
			"call (tel:1) or <a href=\"mailto:ann@example.org\">write</a>",
		);
		// nothing marked
		let written = MatrixMarkup::write("a < b", ME);
		written.html.xpect_none();
		// the account rings nobody by its own name, nor by another product's
		MatrixMarkup::write(
			"[@me](actor:matrix:~40garden~3Aexample.org) [@Bo](actor:slack:U1)",
			ME,
		)
		.mentions
		.xpect_eq(Vec::<SmolStr>::new());
	}

	#[beet::test]
	fn reads_what_a_room_showed() {
		for (written, markdown) in [
			("<strong>Yes</strong><br>no", "**Yes**\nno"),
			(
				"<pre><code class=\"language-rust\">let a;\n</code></pre>",
				"```rust\nlet a;\n```",
			),
			(
				"<a href=\"https://matrix.to/#/%40ann%3Aexample.org\">Ann</a>?",
				"[@Ann](actor:matrix:~40ann~3Aexample.org)?",
			),
			(
				"<mx-reply><blockquote>before</blockquote></mx-reply>after",
				"after",
			),
			("<ul><li>beds</li><li>seeds</li></ul>", "- beds\n- seeds"),
			("<img src=\"mxc://e/a\" alt=\":beet:\"> up", ":beet: up"),
			// nothing in it, or more than is followed
			("", "plain"),
			(&"<b>".repeat(20_000), "plain"),
		] {
			html(written).markdown.as_str().xpect_eq(markdown);
		}
	}

	#[beet::test]
	fn knows_who_it_is_said_to() {
		// 1. by a link alone, and nothing left of the name
		let read = html(
			"<a href=\"https://matrix.to/#/@garden:example.org\">Garden</a>: \
			 sow?",
		);
		read.markdown.as_str().xpect_eq("sow?");
		read.mentions_me.xpect_true();
		// 2. as it says itself, whatever the words are
		let read = |mentions: Json| {
			MatrixMarkup::read(
				&json!({
					"body": "@garden:example.org sow?", "m.mentions": mentions,
				}),
				ME,
			)
			.mentions_me
		};
		read(json!({ "user_ids": [ME] })).xpect_true();
		read(json!({})).xpect_false();
		read(json!({ "room": true })).xpect_false();
		read(Json::Null).xpect_true();
	}

	#[beet::test]
	fn an_answer_does_not_say_what_it_answers() {
		let read = |body: &str| {
			MatrixMarkup::read(
				&json!({ "body": body, "m.relates_to": {
					"m.in_reply_to": { "event_id": "$a" },
				}}),
				ME,
			)
			.markdown
		};
		read("> <@ann:example.org> sow?\n> now?\n\nyes")
			.as_str()
			.xpect_eq("yes");
		// a quote of its own
		read("> sow\nyes").as_str().xpect_contains("sow");
	}
}
