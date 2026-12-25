//! [`LineWords`], a text as LINE holds it, which has no markup but a mention.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use core::cell::RefCell;
use core::ops::Range;
use serde_json::Value as Json;
use serde_json::json;

/// The words of one message, and who is mentioned in them.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct LineWords {
	text: String,
	/// In the order each is named in the text, `{m0}` being the first.
	mentions: Vec<SmolStr>,
}

impl LineWords {
	/// By [Text message](https://developers.line.biz/en/reference/messaging-api/#text-message),
	/// counted in [utf-16](https://developers.line.biz/en/docs/messaging-api/text-character-count/).
	pub const LIMIT: TextLimit = TextLimit {
		utf16: 5_000,
		..TextLimit::UNLIMITED
	};
	/// "Up to 20 mentions can be substituted in a single message"
	/// ([Mention object](https://developers.line.biz/en/reference/messaging-api/#text-message-v2-mention-object)).
	const MENTIONS: usize = 20;

	/// `posts` as the one message they are in `chat`, a mention being words but
	/// where several people are, and there for anybody but a bot, ie the
	/// `account` itself, which LINE mentions none of.
	///
	/// # Errors
	/// Errors with [`VendorThreadError::TooLong`] past [`LIMIT`](Self::LIMIT),
	/// and for a post that is no words.
	pub fn write(
		posts: Vec<IntoPost>,
		chat: &LineChat,
		account: Option<&str>,
	) -> Result<Self> {
		// 1. everything as one Markdown text
		let mut parts = Vec::new();
		for post in posts {
			match post {
				IntoPost::Text(text) => parts.push(PostMarkup::parse(&text)),
				IntoPost::Url { url, .. } => parts.push(PostMarkup::plain(url)),
				_ => bevybail!("LINE is sent no such post"),
			}
		}
		// 2. its words, a brace doubled where one stands for a mention
		let is_mention = |mark: &PostMark| match mark {
			PostMark::Mention(actor) if chat.is_shared() => {
				VendorActor::vendor_id(Line::ID, actor).ok().filter(|user| {
					// a chat's id stands for whoever LINE names nobody
					user.starts_with('U') && Some(user.as_str()) != account
				})
			}
			_ => None,
		};
		let has_mentions = parts
			.iter()
			.flat_map(|part| &part.spans)
			.any(|span| is_mention(&span.mark).is_some());
		let mentions = RefCell::new(Vec::new());
		let text = parts
			.iter()
			.map(|part| {
				part.write_as(
					|words| match has_mentions {
						true => words.replace('{', "{{").replace('}', "}}"),
						false => words.into(),
					},
					|mark, words, written| match (is_mention(mark), mark) {
						(Some(user), _) => {
							let mut mentions = mentions.borrow_mut();
							if mentions.len() == Self::MENTIONS {
								return written;
							}
							mentions.push(user);
							format!("{{m{}}}", mentions.len() - 1)
						}
						(None, PostMark::Link(url))
							if url.to_string() != words =>
						{
							format!("{written} ({url})")
						}
						_ => written,
					},
				)
			})
			.collect::<Vec<_>>()
			.join("\n\n");
		// 3. what LINE takes of it
		if text.trim().is_empty() {
			bevybail!("there is nothing to send");
		}
		if let Some(found) = Self::LIMIT.exceeded_by(&text) {
			return Err(VendorThreadError::TooLong {
				limit: Self::LIMIT,
				found,
			}
			.into());
		}
		Self {
			text,
			mentions: mentions.into_inner(),
		}
		.xok()
	}

	/// The message object, quoting whatever `quote` is of
	/// ([Text message (v2)](https://developers.line.biz/en/reference/messaging-api/#text-message-v2)).
	pub fn message(self, quote: Option<SmolStr>) -> Json {
		let mut message = json!({ "type": "text", "text": self.text });
		if !self.mentions.is_empty() {
			message["type"] = "textV2".into();
			message["substitution"] = self
				.mentions
				.iter()
				.enumerate()
				.map(|(index, user)| {
					let mention = json!({
						"type": "mention",
						"mentionee": { "type": "user", "userId": user },
					});
					(format!("m{index}"), mention)
				})
				.collect::<serde_json::Map<_, _>>()
				.into();
		}
		if let Some(quote) = quote {
			message["quoteToken"] = quote.as_str().into();
		}
		message
	}

	/// What somebody wrote as Markdown, each person mentioned in it an actor.
	pub fn read(text: String, mentions: &LineMention) -> Result<String> {
		let mut markup = PostMarkup::plain(text);
		for mention in &mentions.mentionees {
			if let Some(user) = &mention.user_id
				&& let Some(range) = Self::bytes(&markup.text, mention)
			{
				markup.spans.push(PostMarkupSpan {
					range,
					mark: PostMark::Mention(VendorActor::id(Line::ID, user)?),
				});
			}
		}
		markup.spans.sort_by_key(|span| span.range.start);
		markup.to_markdown().xok()
	}

	/// The bytes `mention` is, `None` for any that are not of `text`.
	fn bytes(text: &str, mention: &LineMentionee) -> Option<Range<usize>> {
		let place = |units: usize| {
			let mut left = units;
			for (byte, char) in text.char_indices() {
				if left == 0 {
					return Some(byte);
				}
				left = left.checked_sub(char.len_utf16())?;
			}
			(left == 0).then_some(text.len())
		};
		let end = mention.index.checked_add(mention.length)?;
		Some(place(mention.index)?..place(end)?)
			.filter(|range| !range.is_empty())
	}
}

#[cfg(test)]
mod test {
	use super::*;

	const ANN: &str = "U49585cd0d5";

	fn group() -> LineChat { LineChat::Group("Ca56f94637c".into()) }

	fn write(text: &str, chat: LineChat) -> Json {
		LineWords::write(vec![text.into()], &chat, None)
			.unwrap()
			.message(None)
	}

	/// Marks are dropped, a link keeping where it goes.
	#[beet::test]
	fn writes_words_alone() {
		let user = || LineChat::User(ANN.into());
		write("**Open** at {nine}, [map](https://example.com/a)", user())
			.xpect_eq(json!({
				"type": "text",
				"text": "Open at {nine}, map (https://example.com/a)",
			}));
		// nobody is mentioned to themselves
		write(&format!("hi [@Ann](actor:line:{ANN})"), user())
			.xpect_eq(json!({ "type": "text", "text": "hi @Ann" }));
		LineWords::write(vec!["one".into(), "two".into()], &user(), None)
			.unwrap()
			.text
			.xpect_eq("one\n\ntwo");
		LineWords::write(vec!["  ".into()], &user(), None).unwrap_err();
	}

	/// By the example of
	/// <https://developers.line.biz/en/reference/messaging-api/#text-message-v2>.
	#[beet::test]
	fn writes_a_mention_in_a_group() {
		write(
			&format!("Welcome, [@Ann](actor:line:{ANN})! {{x}}"),
			group(),
		)
		.xpect_eq(json!({
			"type": "textV2",
			"text": "Welcome, {m0}! {{x}}",
			"substitution": { "m0": {
				"type": "mention",
				"mentionee": { "type": "user", "userId": ANN },
			}},
		}));
		// another vendor's person is words
		write("hi [@Bo](actor:slack:U1)", group())["type"]
			.as_str()
			.unwrap()
			.xpect_eq("text");
		// the twenty first is too
		let many = format!("[@Ann](actor:line:{ANN}) ").repeat(21);
		let many = write(&many, group());
		many["substitution"].as_object().unwrap().len().xpect_eq(20);
		many["text"].as_str().unwrap().xpect_contains("{m19} @Ann");
	}

	/// The length is in utf-16, a face being two.
	#[beet::test]
	fn counts_as_line_does() {
		let fits = |count: usize| {
			LineWords::write(vec!["😀".repeat(count).into()], &group(), None)
		};
		fits(2_500).unwrap();
		matches!(
			fits(2_501).unwrap_err().downcast_ref::<VendorThreadError>(),
			Some(VendorThreadError::TooLong { .. })
		)
		.xpect_true();
	}

	/// Each by its place in utf-16, one LINE names nobody for staying words.
	#[beet::test]
	fn reads_who_is_mentioned() {
		let mention = |index, length, user_id: Option<&str>| LineMentionee {
			index,
			length,
			user_id: user_id.map(Into::into),
			is_self: false,
		};
		let mentions = LineMention {
			mentionees: vec![
				mention(0, 4, None),
				mention(8, 8, Some(ANN)),
				mention(90, 8, Some(ANN)),
			],
		};
		LineWords::read("@All 😀 @example Good Morning".into(), &mentions)
			.unwrap()
			.xpect_eq(format!(
				"@All 😀 [@example](actor:line:{ANN}) Good Morning"
			));
	}
}
