//! [`GoogleReplacement`], words to change where they stand.
use super::draft::*;
use beet::prelude::*;

/// Words, and those to stand in their place.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct GoogleReplacement {
	/// The words as they stand, within one paragraph and without Markdown's
	/// marks, ie `{{name}}`.
	pub find: String,
	/// Plain text, a line break in it beginning a paragraph.
	pub with: String,
	/// Change every place they are. Left out, they must be in one place alone.
	#[serde(default)]
	pub every: bool,
}

impl GoogleReplacement {
	/// Refuse what could change words other than those meant, since each is
	/// made of the text as the one before leaves it.
	pub(crate) fn validate(replacements: &[Self]) -> Result {
		if replacements.is_empty() {
			bevybail!("there is nothing to replace: give a replacement");
		}
		for (index, Self { find, .. }) in replacements.iter().enumerate() {
			Self::require_passage(find)?;
			for earlier in &replacements[..index] {
				if earlier.with.contains(find.as_str()) {
					bevybail!(
						"`{find}` is in what a replacement before it writes: \
						 put it first, or ask for it apart"
					);
				}
				if earlier.find.contains(find.as_str())
					|| find.contains(&earlier.find)
				{
					bevybail!(
						"`{}` and `{find}` are one within the other: ask for \
						 them apart",
						earlier.find
					);
				}
			}
		}
		OK
	}

	/// Refuse what is no passage, ie words of two paragraphs.
	pub(crate) fn require_passage(words: &str) -> Result {
		if words.trim().is_empty() || words.contains('\n') {
			bevybail!(
				"`{words}` is no passage: give some words of one paragraph"
			);
		}
		OK
	}

	/// Refuse words that are nowhere, and those in several places unless they
	/// `may_repeat`. `whole` is what was looked through.
	pub(crate) fn require_places(
		words: &str,
		count: usize,
		may_repeat: bool,
		whole: &str,
	) -> Result {
		match count {
			0 => bevybail!(
				"`{words}` is nowhere in the {whole}: give the words as they \
				 stand, within one paragraph and without Markdown's marks"
			),
			count if count > 1 && !may_repeat => bevybail!(
				"`{words}` is in {count} places: give more of the words around \
				 the one meant"
			),
			_ => OK,
		}
	}

	/// Refuse those that would run into one another where they are made, one
	/// taking words of another away or making more, `passages` being the text
	/// they are made in, a paragraph or less each.
	pub(crate) fn require_apart(
		replacements: &[Self],
		mut passages: Vec<String>,
	) -> Result {
		let count = |passages: &[String], words: &str| {
			passages
				.iter()
				.map(|passage| passage.matches(words).count())
				.sum::<usize>()
		};
		let counts = replacements
			.iter()
			.map(|replacement| count(&passages, &replacement.find))
			.collect::<Vec<_>>();
		for (replacement, before) in replacements.iter().zip(counts) {
			let find = &replacement.find;
			if count(&passages, find) != before {
				bevybail!(
					"a replacement before that of `{find}` changes where it \
					 is: ask for them apart"
				);
			}
			for passage in &mut passages {
				*passage = passage.replace(find.as_str(), &replacement.text());
			}
		}
		OK
	}

	/// What Google is given, without what it would take out itself.
	pub(crate) fn text(&self) -> String {
		self.with
			.replace("\r\n", "\n")
			.chars()
			.filter(|letter| !DraftParagraph::is_taken_out(*letter))
			.collect()
	}

	/// Each of them, for whoever consents to it.
	pub(crate) fn describe(replacements: &[Self]) -> String {
		replacements
			.iter()
			.map(|Self { find, with, every }| {
				let every = if *every { "every " } else { "" };
				format!("{every}`{find}` with `{with}`")
			})
			.collect::<Vec<_>>()
			.join(", ")
	}

	/// The words Google counts no place replaced of, `counts` being its answer
	/// to each.
	pub(crate) fn missed(
		replacements: &[Self],
		counts: &[usize],
	) -> Option<String> {
		let missed = replacements
			.iter()
			.enumerate()
			.filter(|(index, _)| {
				counts.get(*index).copied().unwrap_or_default() == 0
			})
			.map(|(_, replacement)| format!("`{}`", replacement.find))
			.collect::<Vec<_>>();
		(!missed.is_empty()).then(|| missed.join(", "))
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn refuses_those_that_run_together() {
		let replace = |pairs: &[(&str, &str)], text: &str| {
			let replacements = pairs
				.iter()
				.map(|(find, with)| GoogleReplacement {
					find: find.to_string(),
					with: with.to_string(),
					every: false,
				})
				.collect::<Vec<_>>();
			GoogleReplacement::require_apart(&replacements, vec![text.into()])
		};
		replace(&[("the", "a"), ("cup", "bowl")], "the blue cup").xpect_ok();
		// one takes the words of the next, or makes them again beside others
		for (pairs, text) in [
			([("the blue", "a"), ("blue cup", "bowl")], "the blue cup"),
			([("red", "blue"), ("blue cup", "bowl")], "red cup, blue cup"),
		] {
			replace(&pairs, text)
				.unwrap_err()
				.to_string()
				.xpect_contains("`blue cup` changes where it is");
		}
	}
}
