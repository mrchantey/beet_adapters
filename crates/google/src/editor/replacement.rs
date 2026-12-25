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
