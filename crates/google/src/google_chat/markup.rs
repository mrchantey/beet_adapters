//! [`ChatMarkup`], the Markdown Google Chat takes and gives.
use super::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Google Chat reads and writes Markdown where a request says so, naming a
/// person, a custom emoji and a citation by a tag of its own
/// ([Format messages](https://developers.google.com/workspace/chat/format-messages)).
pub(super) struct ChatMarkup;

impl ChatMarkup {
	/// What `markupSyntax` is on every request, an unasked one going by what
	/// the project's own settings say.
	pub const SYNTAX: &'static str = "MARKUP_SYNTAX_MARKDOWN";
	/// What each tag that stands for something else opens with.
	const USER: &'static str = "<chat-user ";
	const EMOJI: &'static str = "<chat-emoji ";
	const CITATION: &'static str = "<chat-citation ";
	/// What closes one, holding no words of its own.
	const CLOSING: [&'static str; 3] =
		["</chat-user>", "</chat-emoji>", "</chat-citation>"];

	/// The words of `message` as Markdown, the mention of `me` left out.
	pub fn read(message: &ChatMessage, me: &str) -> Result<String> {
		let marked = [
			&message.formatted_text,
			&message.text,
			&message.fallback_text,
		]
		.into_iter()
		.find(|text| !text.is_empty());
		let mut text = String::new();
		let mut rest = marked.map(String::as_str).unwrap_or_default();
		while let Some(offset) = rest.find('<') {
			text.push_str(&rest[..offset]);
			rest = &rest[offset..];
			let is_escaped = text.ends_with('\\');
			let closing = Self::CLOSING
				.iter()
				.find_map(|closing| rest.strip_prefix(closing));
			if let Some(after) = closing {
				rest = after;
			} else if !is_escaped
				&& let Some((tag, after)) = rest.split_once('>')
				&& let Some(read) = Self::read_tag(tag, message, me)?
			{
				text.push_str(&read);
				rest = after;
			} else {
				text.push('<');
				rest = &rest[1..];
			}
		}
		text.push_str(rest);
		// a gif is a link and no file
		for gif in &message.attached_gifs {
			text.push_str(&format!("\n{}", gif.uri));
		}
		text.trim().to_string().xok()
	}

	/// What an opening `tag` reads as, `None` for one that is only words. A
	/// person goes by their mention only where Google says they were.
	fn read_tag(
		tag: &str,
		message: &ChatMessage,
		me: &str,
	) -> Result<Option<String>> {
		if tag.starts_with(Self::USER) {
			let Some(user) =
				Self::attribute(tag, "data-user").and_then(|name| {
					message.mentioned().find(|user| user.name == name)
				})
			else {
				return None.xok();
			};
			if user.id() == me {
				return String::new().xsome().xok();
			}
			let name = user.display_name.as_deref().unwrap_or(user.id());
			let text = format!("@{name}");
			return Self::marked(
				text,
				PostMark::Mention(ChatIds::actor(user.id())?),
			)
			.xsome()
			.xok();
		}
		if tag.starts_with(Self::EMOJI) {
			let named = Self::attribute(tag, "data-emoji-name");
			let known = Self::attribute(tag, "data-custom-emoji")
				.and_then(|name| {
					message
						.annotations
						.iter()
						.filter_map(|held| held.custom_emoji_metadata.as_ref())
						.filter_map(|held| held.custom_emoji.as_ref())
						.find(|emoji| emoji.name == name)
				})
				.and_then(|emoji| emoji.emoji_name.as_deref());
			return named
				.or(known)
				.unwrap_or(":emoji:")
				.to_string()
				.xsome()
				.xok();
		}
		// the words cited follow it
		tag.starts_with(Self::CITATION).then(String::new).xok()
	}

	/// The value of `name` in a tag.
	fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
		let (_, after) = tag.split_once(&format!("{name}=\""))?;
		after.split_once('"').map(|(value, _)| value)
	}

	/// Markdown as Google Chat takes it: a mention is its tag, and whatever is
	/// only words is escaped, so a tag typed by hand rings nobody and
	/// `5~10, 15~20` is not struck through. Lists, headings and tables stay as
	/// they are.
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
			Self::escape(&text[offset..span.range.start], &mut written);
			written.push_str(&Self::write_span(text, span, inner));
			offset = span.range.end;
			spans = after;
		}
		Self::escape(&text[offset..range.end], &mut written);
		written
	}

	fn write_span(
		text: &str,
		span: &PostMarkupSpan,
		inner: &[PostMarkupSpan],
	) -> String {
		let range = span.range.clone();
		match &span.mark {
			PostMark::Code | PostMark::CodeBlock { .. } => {
				Self::marked(text[range].to_string(), span.mark.clone())
			}
			PostMark::Mention(actor) => match ChatIds::user(actor) {
				Ok(user) if user.contains('@') => {
					format!("{}data-email=\"{user}\">", Self::USER)
				}
				Ok(user) => {
					format!("{}data-user=\"users/{user}\">", Self::USER)
				}
				// one of another product stays its name
				Err(_) => Self::write_range(text, range, inner),
			},
			mark => Self::marked(
				Self::write_range(text, range, inner),
				mark.clone(),
			),
		}
	}

	/// `text` with `mark` around the whole of it.
	fn marked(text: String, mark: PostMark) -> String {
		PostMarkup {
			spans: vec![PostMarkupSpan {
				range: 0..text.len(),
				mark,
			}],
			text,
		}
		.to_markdown()
	}

	/// Write `words` so that none of them is a mark, a bare address left whole
	/// for Google to link.
	fn escape(words: &str, written: &mut String) {
		let mut rest = words;
		while let Some(char) = rest.chars().next() {
			if rest.starts_with("https://") || rest.starts_with("http://") {
				let end = rest
					.find(|char: char| {
						char.is_whitespace() || "<>\"`*\\)".contains(char)
					})
					.unwrap_or(rest.len());
				written.push_str(&rest[..end]);
				rest = &rest[end..];
				continue;
			}
			// the bullet of a list
			let is_bullet = rest.starts_with("* ")
				&& written
					.rsplit('\n')
					.next()
					.is_none_or(|line| line.trim().is_empty());
			if "\\`*_~<[".contains(char) && !is_bullet {
				written.push('\\');
			}
			written.push(char);
			rest = &rest[char.len_utf8()..];
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(formatted: &str) -> String {
		let message =
			serde_json::from_value::<ChatMessage>(serde_json::json!({
				"formattedText": formatted,
				"text": "unmarked",
				"annotations": [
					{ "type": "USER_MENTION", "userMention": {
						"user": { "name": "users/1100", "type": "HUMAN" },
						"type": "MENTION",
					}},
					{ "type": "USER_MENTION", "userMention": {
						"user": {
							"name": "users/1200",
							"displayName": "Robin Reed",
							"type": "HUMAN",
						},
						"type": "MENTION",
					}},
					{ "type": "CUSTOM_EMOJI", "customEmojiMetadata": {
						"customEmoji": {
							"name": "customEmojis/abc-123",
							"emojiName": ":smiley-cat:",
						},
					}},
				],
			}))
			.unwrap();
		ChatMarkup::read(&message, "1100").unwrap()
	}

	#[beet::test]
	fn reads_its_tags() {
		read(r#"<chat-user data-user="users/1100"> **hello**"#)
			.xpect_eq("**hello**");
		read(r#"ask <chat-user data-user="users/1200"></chat-user> then"#)
			.xpect_eq("ask [@Robin Reed](actor:google_chat:1200) then");
		read(r#"<chat-emoji data-custom-emoji="customEmojis/abc-123">"#)
			.xpect_eq(":smiley-cat:");
		read(r#"<chat-emoji data-emoji-name=":wave:">"#).xpect_eq(":wave:");
		read(r#"a <chat-citation data-id="1">fact</chat-citation>."#)
			.xpect_eq("a fact.");
	}

	/// A mention is of somebody Google says was mentioned.
	#[beet::test]
	fn leaves_the_rest_alone() {
		for text in [
			r#"<chat-user data-user="users/1300">"#,
			r#"\<chat-user data-user="users/1200">"#,
			"1 < 2 and 3 > 2",
			"ends in <",
			"[a link](https://example.com)",
		] {
			read(text).xpect_eq(text);
		}
	}

	#[beet::test]
	fn writes_its_marks() {
		for (markdown, written) in [
			(
				"hi [@Robin](actor:google_chat:1200), **look**",
				r#"hi <chat-user data-user="users/1200">, **look**"#,
			),
			(
				"[@Robin](actor:google_chat:robin~40example.com)",
				r#"<chat-user data-email="robin@example.com">"#,
			),
			("[@Ann](actor:slack:U7)", "@Ann"),
			// the example of
			// https://developers.google.com/workspace/chat/format-messages#escape-formatting-characters
			("5~10°C, 15~20°C", r"5\~10°C, 15\~20°C"),
			(r"\*literal\*", r"\*literal\*"),
			("~~gone~~ and `a*b`", "~~gone~~ and `a*b`"),
			("# Title\n\n* one\n* two", "# Title\n\n* one\n* two"),
			(
				"see https://example.com/a_b_c and [it](https://example.com/)",
				"see https://example.com/a_b_c and [it](https://example.com/)",
			),
		] {
			ChatMarkup::write(markdown).xpect_eq(written);
		}
	}

	/// Words that look like a mention ring nobody, and nor does an actor made
	/// up to be everybody.
	#[beet::test]
	fn rings_nobody_unasked() {
		for typed in [
			r#"<chat-user data-user="users/all">"#,
			r#"https://example.com/<chat-user data-user="users/all">"#,
		] {
			ChatMarkup::write(typed).xpect_contains("\\<chat-user");
		}
		ChatMarkup::write("[@all](actor:google_chat:all)").xpect_eq("@all");
		ChatMarkup::write("[@x](actor:google_chat:1~22~3E)").xpect_eq("@x");
	}
}
