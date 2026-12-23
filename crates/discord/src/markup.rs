//! [`DiscordMarkup`], Discord's own marks as Markdown and back.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use twilight_model::channel::message::AllowedMentions;

/// Discord renders Markdown, so all that differs is what
/// <https://docs.discord.com/developers/reference#message-formatting> writes in
/// angle brackets, ie `<@80351110224678912>`.
pub(crate) struct DiscordMarkup;

/// How the things a message names read.
pub(crate) struct DiscordNames<'a> {
	/// The account itself, whose mention is left out of what is said to it.
	pub me: Id<UserMarker>,
	/// A person's name, by id.
	pub user: &'a dyn Fn(Id<UserMarker>) -> Option<String>,
	/// A channel's name, by id.
	pub channel: &'a dyn Fn(Id<ChannelMarker>) -> Option<String>,
}

impl DiscordMarkup {
	/// `content` as Markdown, code left as it was written.
	pub fn read(content: &str, names: &DiscordNames) -> Result<String> {
		let mut text = String::with_capacity(content.len());
		let mut rest = content;
		while let Some(at) = rest.find(['`', '\\', '<']) {
			text.push_str(&rest[..at]);
			rest = &rest[at..];
			let taken = match rest.as_bytes()[0] {
				b'`' => Self::code(rest),
				// an escape, and what it escapes
				b'\\' => 1 + rest[1..].chars().next().map_or(0, char::len_utf8),
				_ => {
					if let Some((mark, after)) = rest[1..].split_once('>')
						&& let Some(read) = Self::mark(mark, names)?
					{
						text.push_str(&read);
						rest = after;
						continue;
					}
					1
				}
			};
			text.push_str(&rest[..taken]);
			rest = &rest[taken..];
		}
		text.push_str(rest);
		text.trim().to_string().xok()
	}

	/// The length of the code `text` opens with, else of its backticks.
	fn code(text: &str) -> usize {
		let ticks = text.len() - text.trim_start_matches('`').len();
		let mut from = ticks;
		while let Some(at) = text[from..].find('`') {
			let start = from + at;
			let run = text[start..].len()
				- text[start..].trim_start_matches('`').len();
			from = start + run;
			if run == ticks {
				return from;
			}
		}
		ticks
	}

	/// What `<mark>` reads as, `None` for one Discord does not document.
	fn mark(mark: &str, names: &DiscordNames) -> Result<Option<String>> {
		// a role, a person, a channel, a command, a time or an emoji
		if mark.strip_prefix("@&").is_some_and(Self::is_id) {
			return "@role".to_string().xsome().xok();
		}
		if let Some(id) = mark.strip_prefix('@') {
			let id = id.strip_prefix('!').unwrap_or(id);
			let Some(id) = Self::id::<UserMarker>(id) else {
				return None.xok();
			};
			if id == names.me {
				return String::new().xsome().xok();
			}
			let name = (names.user)(id).unwrap_or_else(|| id.to_string());
			let text = format!("@{name}");
			return PostMarkup {
				spans: vec![PostMarkupSpan {
					range: 0..text.len(),
					mark: PostMark::Mention(DiscordIds::actor(id)?),
				}],
				text,
			}
			.to_markdown()
			.xsome()
			.xok();
		}
		if let Some(id) = mark.strip_prefix('#') {
			return Self::id::<ChannelMarker>(id)
				.map(|id| {
					(names.channel)(id).map_or_else(
						|| "#channel".into(),
						|name| format!("#{name}"),
					)
				})
				.xok();
		}
		if let Some((name, id)) =
			mark.strip_prefix('/').and_then(|mark| mark.split_once(':'))
			&& Self::is_id(id)
		{
			return format!("/{name}").xsome().xok();
		}
		if let Some(time) = mark.strip_prefix("t:") {
			let secs = time.split(':').next().unwrap_or_default();
			return secs
				.parse::<i64>()
				.ok()
				// what a calendar holds, since anything may be typed
				.filter(|secs| (0..=253_402_300_799).contains(secs))
				.map(|secs| Timestamp::from_secs(secs).format_iso8601_secs())
				.xok();
		}
		if let Some((name, id)) = mark
			.strip_prefix("a:")
			.or_else(|| mark.strip_prefix(':'))
			.and_then(|mark| mark.split_once(':'))
			&& Self::is_id(id)
		{
			return format!(":{name}:").xsome().xok();
		}
		None.xok()
	}

	/// Markdown as Discord takes it, and who it may ping: the people it
	/// mentions, so `@everyone` and a mention typed out by hand stay words that
	/// ring nobody. Never longer than `markdown`.
	pub fn write(markdown: &str) -> (String, AllowedMentions) {
		let mut allowed = AllowedMentions::default();
		let mut markup = PostMarkup::parse(markdown);
		let mentions = markup
			.spans
			.extract_if(.., |span| matches!(span.mark, PostMark::Mention(_)))
			.collect::<Vec<_>>();
		if mentions.is_empty() {
			return (markdown.to_string(), allowed);
		}
		// from the last, so the ranges before it still hold
		for PostMarkupSpan { range, mark } in mentions.into_iter().rev() {
			let PostMark::Mention(actor) = mark else {
				continue;
			};
			// one of another product stays its name
			let Ok(id) = DiscordIds::user(&actor) else {
				continue;
			};
			if !allowed.users.contains(&id) {
				allowed.users.push(id);
			}
			let written = format!("<@{id}>");
			let shift = |at: usize| match at {
				at if at >= range.end => at - range.len() + written.len(),
				at if at > range.start => range.start + written.len(),
				at => at,
			};
			for span in &mut markup.spans {
				span.range = shift(span.range.start)..shift(span.range.end);
			}
			markup.text.replace_range(range, &written);
		}
		allowed.users.reverse();
		(markup.to_markdown(), allowed)
	}

	fn is_id(text: &str) -> bool { Self::id::<UserMarker>(text).is_some() }

	fn id<T>(text: &str) -> Option<Id<T>> {
		text.parse::<u64>().ok().and_then(Id::new_checked)
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(content: &str) -> String {
		DiscordMarkup::read(content, &DiscordNames {
			me: Id::new(42),
			user: &|id| (id == Id::new(7)).then(|| "Ann".into()),
			channel: &|id| (id == Id::new(9)).then(|| "general".into()),
		})
		.unwrap()
	}

	/// Both spellings of the account's own mention are left out.
	#[beet::test]
	fn strips_its_own_mention() { read("<@42> hi <@!42>").xpect_eq("hi"); }

	#[beet::test]
	fn reads_every_mark() {
		read("<@7> see <#9>").xpect_eq("[@Ann](actor:discord:7) see #general");
		read("<@8>").xpect_eq("[@8](actor:discord:8)");
		read("<@&5> <#10>").xpect_eq("@role #channel");
		read("<:mmLol:216154654256398347> <a:b1nzy:392938283556143104>")
			.xpect_eq(":mmLol: :b1nzy:");
		read("</airhorn:816437322781949972>").xpect_eq("/airhorn");
		read("<t:1618953630:d>").xpect_eq("2021-04-20T21:20:30Z");
	}

	/// What is no mark is as it was written, and so is all code.
	#[beet::test]
	fn leaves_the_rest_alone() {
		for text in [
			"1 < 2 and 3 > 2",
			"`<@7>` and ```\n<@7>\n``` and \\<@7>",
			"an open ` and **bold**",
			"<https://example.com/>",
			"@everyone, look",
			"ends in \\",
			"ends in <",
		] {
			read(text).xpect_eq(text);
		}
	}

	#[beet::test]
	fn writes_a_mention() {
		let (text, allowed) = DiscordMarkup::write(
			"hi [@Ann](actor:discord:7), **ask [@Bo](actor:discord:8) again**",
		);
		text.xpect_eq("hi <@7>, **ask <@8> again**");
		allowed.users.xpect_eq(vec![Id::new(7), Id::new(8)]);
		allowed.parse.is_empty().xpect_true();
	}

	/// Words that look like a mention ring nobody.
	#[beet::test]
	fn pings_nobody_unasked() {
		let text = "@everyone <@7> *look*";
		let (written, allowed) = DiscordMarkup::write(text);
		written.xpect_eq(text);
		allowed.xpect_eq(AllowedMentions::default());
		DiscordMarkup::write("[@Ann](actor:slack:U7)")
			.0
			.xpect_eq("@Ann");
	}
}
