//! [`TelegramMarkup`], what Telegram marks in a text as Markdown and back.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::ops::Range;

/// A text and the [entities](https://core.telegram.org/bots/api#messageentity)
/// marking it, which are sent beside it, so nothing in it is ever escaped.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TelegramMarkup {
	pub text: String,
	pub entities: Vec<TelegramEntity>,
}

impl TelegramMarkup {
	/// What names somebody who has no name to mention them by, by
	/// <https://core.telegram.org/bots/api#formatting-options>.
	const USER: &'static str = "tg://user?id=";

	/// Whether `entities` mark `me` in `text`: by name, or in a command, which
	/// is to every bot that is not another.
	pub fn is_addressed(
		text: &str,
		entities: &[TelegramEntity],
		me: &TelegramIdentity,
	) -> bool {
		entities.iter().any(|entity| {
			let Some(range) = Self::bytes(text, entity) else {
				return false;
			};
			let words = &text[range];
			match entity.kind.as_str() {
				"mention" => me.is_named(words.trim_start_matches('@')),
				"text_mention" => {
					entity.user.as_ref().is_some_and(|user| user.id == me.id)
				}
				"bot_command" => words
					.split_once('@')
					.is_none_or(|(_, bot)| me.is_named(bot)),
				_ => false,
			}
		})
	}

	/// `text` as Markdown, the bot's own mention left out.
	pub fn read(
		text: &str,
		entities: &[TelegramEntity],
		me: &TelegramIdentity,
	) -> Result<String> {
		// 1. what is marked, and what is the address rather than the words
		let mut spans = Vec::new();
		let mut cuts = Vec::<Range<usize>>::new();
		for entity in entities {
			let Some(range) = Self::bytes(text, entity) else {
				continue;
			};
			let words = &text[range.clone()];
			let mark = match entity.kind.as_str() {
				"bold" => PostMark::Bold,
				"italic" => PostMark::Italic,
				"strikethrough" => PostMark::Strike,
				"code" => PostMark::Code,
				"pre" => PostMark::CodeBlock {
					language: entity.language.clone(),
				},
				"blockquote" | "expandable_blockquote" => PostMark::Quote,
				"text_link" => match entity.url.as_deref().map(Url::parse) {
					Some(Ok(url)) => PostMark::Link(url),
					_ => continue,
				},
				"text_mention" => match &entity.user {
					Some(user) if user.id == me.id => {
						cuts.push(range);
						continue;
					}
					Some(user) => {
						PostMark::Mention(TelegramIds::actor(user.id)?)
					}
					None => continue,
				},
				"mention" if me.is_named(words.trim_start_matches('@')) => {
					cuts.push(range);
					continue;
				}
				// a command keeps its word
				"bot_command" => {
					if let Some((command, bot)) = words.split_once('@')
						&& me.is_named(bot)
					{
						cuts.push(range.start + command.len()..range.end);
					}
					continue;
				}
				_ => continue,
			};
			spans.push(PostMarkupSpan { range, mark });
		}
		// 2. in the order they begin, an outer one first
		spans.sort_by_key(|span| {
			(span.range.start, core::cmp::Reverse(span.range.end))
		});
		let markup = PostMarkup {
			text: text.into(),
			spans,
		};
		Self::cut(markup, cuts)
			.to_markdown()
			.trim()
			.to_string()
			.xok()
	}

	/// Markdown as Telegram takes it.
	///
	/// "All other entities can't contain each other", by
	/// <https://core.telegram.org/bots/api#formatting-options>, so code within
	/// bold words is code between them, and within a link is words. Nor can
	/// quotes be nested, so one within another is part of it.
	pub fn write(markdown: &str) -> Self {
		let PostMarkup { text, spans } = PostMarkup::parse(markdown);
		let is_code = |mark: &PostMark| {
			matches!(mark, PostMark::Code | PostMark::CodeBlock { .. })
		};
		let is_link = |mark: &PostMark| {
			matches!(mark, PostMark::Link(_) | PostMark::Mention(_))
		};
		let within = |inner: &PostMarkupSpan,
		              kind: &dyn Fn(&PostMark) -> bool| {
			spans.iter().any(|outer| {
				!core::ptr::eq(outer, inner)
					&& kind(&outer.mark)
					&& outer.range.start <= inner.range.start
					&& outer.range.end >= inner.range.end
			})
		};
		let mut entities = Vec::new();
		// where the last quote ends, an outer one coming before those in it
		let mut quoted = 0;
		for span in &spans {
			let (kind, url, language) = match &span.mark {
				PostMark::Bold => ("bold", None, None),
				PostMark::Italic => ("italic", None, None),
				PostMark::Strike => ("strikethrough", None, None),
				PostMark::Quote if span.range.end <= quoted => continue,
				PostMark::Quote => {
					quoted = span.range.end;
					("blockquote", None, None)
				}
				mark if is_code(mark) && within(span, &is_link) => continue,
				PostMark::Code => ("code", None, None),
				PostMark::CodeBlock { language } => {
					("pre", None, language.clone())
				}
				PostMark::Link(url) => {
					("text_link", Some(url.to_string()), None)
				}
				PostMark::Mention(actor) => match TelegramIds::user(actor) {
					Some(user) => (
						"text_link",
						Some(format!("{}{user}", Self::USER)),
						None,
					),
					// one of another product stays its name
					None => continue,
				},
			};
			let ranges =
				match matches!(kind, "bold" | "italic" | "strikethrough") {
					true => {
						let code = spans
							.iter()
							.filter(|inner| {
								is_code(&inner.mark) && !within(inner, &is_link)
							})
							.map(|inner| inner.range.clone());
						Self::without(span.range.clone(), code)
					}
					false => vec![span.range.clone()],
				};
			for range in ranges {
				let units =
					|range: Range<usize>| text[range].encode_utf16().count();
				entities.push(TelegramEntity {
					kind: kind.into(),
					offset: units(0..range.start),
					length: units(range),
					url: url.clone(),
					language: language.clone(),
					user: None,
				});
			}
		}
		Self { text, entities }
	}

	/// The bytes `entity` marks, `None` for any that are not of `text`.
	fn bytes(text: &str, entity: &TelegramEntity) -> Option<Range<usize>> {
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
		Some(place(entity.offset)?..place(entity.offset + entity.length)?)
			.filter(|range| !range.is_empty())
	}

	/// What is left of `range` between `holes`, which are in order.
	fn without(
		range: Range<usize>,
		holes: impl IntoIterator<Item = Range<usize>>,
	) -> Vec<Range<usize>> {
		let mut left = Vec::new();
		let mut start = range.start;
		for hole in holes {
			if hole.end <= start || hole.start >= range.end {
				continue;
			}
			left.push(start..hole.start.max(start));
			start = hole.end;
		}
		left.push(start..range.end.max(start));
		left.retain(|range| !range.is_empty());
		left
	}

	/// `markup` without `cuts`, each with the space after it.
	fn cut(mut markup: PostMarkup, mut cuts: Vec<Range<usize>>) -> PostMarkup {
		// from the last, so those before it stay where they are
		cuts.sort_by_key(|cut| core::cmp::Reverse(cut.start));
		for mut cut in cuts {
			let is_spaced = cut.start == 0
				|| markup.text[..cut.start].ends_with(char::is_whitespace);
			if is_spaced && markup.text[cut.end..].starts_with(' ') {
				cut.end += 1;
			}
			let moved = |place: usize| match place {
				place if place <= cut.start => place,
				place => place.max(cut.end) - cut.len(),
			};
			for span in &mut markup.spans {
				span.range = moved(span.range.start)..moved(span.range.end);
			}
			markup.text.replace_range(cut, "");
		}
		markup.spans.retain(|span| !span.range.is_empty());
		markup
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::json;

	fn me() -> TelegramIdentity {
		TelegramIdentity {
			id: 123_456,
			first_name: "Garden".into(),
			username: Some("beetmania_bot".into()),
			active_usernames: Vec::new(),
		}
	}

	fn entities(entities: serde_json::Value) -> Vec<TelegramEntity> {
		serde_json::from_value(entities).unwrap()
	}

	fn read(text: &str, marked: serde_json::Value) -> String {
		TelegramMarkup::read(text, &entities(marked), &me()).unwrap()
	}

	#[beet::test]
	fn reads_what_is_marked() {
		// the sample of https://core.telegram.org/bots/webhooks
		read(
			"Bold and italics",
			json!([
				{ "type": "italic", "offset": 9, "length": 7 },
				{ "type": "bold", "offset": 0, "length": 4 },
			]),
		)
		.as_str()
		.xpect_eq("**Bold** and _italics_");
		// an emoji is two units, and a mark past the end is none
		read(
			"🌱 beets",
			json!([
				{ "type": "strikethrough", "offset": 3, "length": 5 },
				{ "type": "bold", "offset": 3, "length": 50 },
				{ "type": "text_mention", "offset": 3, "length": 5,
					"user": { "id": 1111111, "is_bot": false, "first_name": "Test" } },
			]),
		)
		.as_str()
		.xpect_contains("🌱 ")
		.xpect_contains("(actor:telegram:1111111)");
	}

	/// A mention of the bot is whom it is said to, and not what is said.
	#[beet::test]
	fn leaves_out_the_address() {
		let marked = json!([
			{ "type": "mention", "offset": 0, "length": 14 },
			{ "type": "bold", "offset": 15, "length": 4 },
		]);
		read("@beetmania_bot when to sow?", marked.clone())
			.as_str()
			.xpect_eq("**when** to sow?");
		let said = |text: &str, marked| {
			TelegramMarkup::is_addressed(text, &entities(marked), &me())
		};
		said("@Beetmania_Bot when to sow?", marked.clone()).xpect_true();
		said("@somebody_else when to sow?", marked).xpect_false();
		// a command is to it unless it is to another
		let command = |length| json!([{ "type": "bot_command", "offset": 0, "length": length }]);
		read("/sow@beetmania_bot now", command(18))
			.as_str()
			.xpect_eq("/sow now");
		said("/sow now", command(4)).xpect_true();
		said("/sow@beetmania_bot now", command(18)).xpect_true();
		said("/sow@another_bot now", command(16)).xpect_false();
	}

	#[beet::test]
	fn marks_what_is_written() {
		let marks = |markdown: &str| {
			let TelegramMarkup { text, entities } =
				TelegramMarkup::write(markdown);
			let marks = entities
				.into_iter()
				.map(|held| (held.kind.to_string(), held.offset, held.length))
				.collect::<Vec<_>>();
			(text, marks)
		};
		let mark =
			|kind: &str, offset, length| (kind.to_string(), offset, length);
		// in utf-16 units, and with nothing escaped
		marks("🌱 **a_b & <c>**")
			.xpect_eq(("🌱 a_b & <c>".into(), vec![mark("bold", 3, 9)]));
		// code stands beside what is bold, and is words in a link
		marks("**run `beet` now**").xpect_eq(("run beet now".into(), vec![
			mark("bold", 0, 4),
			mark("bold", 8, 4),
			mark("code", 4, 4),
		]));
		marks("[`beet`](https://example.com)").1.xpect_eq(vec![mark(
			"text_link",
			0,
			4,
		)]);
		// a quote in a quote is one, and a later one its own
		marks(">> a\n> b\n\n> c").xpect_eq(("a\nb\n\nc".into(), vec![
			mark("blockquote", 0, 3),
			mark("blockquote", 5, 1),
		]));
		// somebody is named by a link
		let named = TelegramMarkup::write("[Ann](actor:telegram:1111111)");
		named.entities[0]
			.url
			.as_deref()
			.unwrap()
			.xpect_eq("tg://user?id=1111111");
		TelegramMarkup::write("[Ann](actor:slack:U1)")
			.entities
			.len()
			.xpect_eq(0);
	}
}
