//! [`PostSlug`], a slug WordPress keeps as it is given.
use beet::prelude::*;

/// A slug WordPress keeps as it is given, so an article saved at one is found
/// there again. Another is refused, since WordPress would make it its own and
/// say nothing.
///
/// By [`sanitize_title`](https://developer.wordpress.org/reference/functions/sanitize_title/),
/// which is [`remove_accents`](https://developer.wordpress.org/reference/functions/remove_accents/)
/// then [`sanitize_title_with_dashes`](https://developer.wordpress.org/reference/functions/sanitize_title_with_dashes/),
/// and [`wp_unique_post_slug`](https://developer.wordpress.org/reference/functions/wp_unique_post_slug/).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PostSlug(SmolStr);

impl PostSlug {
	/// The most bytes it holds, each past ASCII written as three.
	const MOST: usize = 200;

	/// A feed of the site's or an embed, by
	/// [`WP_Rewrite::$feeds`](https://developer.wordpress.org/reference/classes/wp_rewrite/).
	const RESERVED: [&'static str; 6] =
		["feed", "rdf", "rss", "rss2", "atom", "embed"];

	pub fn parse(slug: &str) -> Result<Self> {
		let refuse = |reason: &str| {
			bevyhow!(
				"WordPress would not keep `{slug}` as it is, {reason}: give \
				 another slug, ie `open-day`"
			)
		};
		if slug.is_empty() || slug.chars().all(|char| char.is_ascii_digit()) {
			return Err(refuse("a slug of digits alone being a date"));
		}
		if let Some(char) = slug.chars().find(|char| !Self::is_kept(*char)) {
			return Err(refuse(&format!("for its `{char}`")));
		}
		if slug.starts_with('-') || slug.ends_with('-') || slug.contains("--") {
			return Err(refuse("a dash being only between words"));
		}
		if Self::RESERVED.contains(&slug) {
			return Err(refuse("the site having its own"));
		}
		let written = slug.chars().map(|char| match char.is_ascii() {
			true => 1,
			false => char.len_utf8() * 3,
		});
		if written.sum::<usize>() > Self::MOST {
			return Err(refuse("being too long"));
		}
		Self(slug.into()).xok()
	}

	/// The slug a post holds, which it holds as its address writes it, ie
	/// `%e5%ba%ad`.
	pub fn read(held: &str) -> SmolStr {
		Url::coerce(format!("/{held}"))
			.last_segment()
			.unwrap_or_default()
			.into()
	}

	pub fn as_str(&self) -> &str { &self.0 }

	/// Whether a character is neither dropped nor written as another.
	fn is_kept(char: char) -> bool {
		match char {
			'a'..='z' | '0'..='9' | '-' | '_' => true,
			'\0'..='\u{7f}' => false,
			// accents, which it takes off, and letters it writes composed
			'\u{80}'..='\u{36f}'
			| '\u{1100}'..='\u{11ff}'
			| '\u{1e00}'..='\u{1eff}'
			| '\u{374}'
			| '\u{37e}'
			| '\u{387}'
			| '\u{3099}'..='\u{309a}'
			| '\u{f900}'..='\u{faff}' => false,
			// the euro sign, which it writes `e`
			'\u{20ac}' => false,
			// punctuation and marks, which it drops
			'\u{2000}'..='\u{206f}'
			| '\u{2100}'..='\u{214f}'
			| '\u{feff}'
			| '\u{fffc}' => false,
			char => !char.is_whitespace() && char.to_lowercase().eq([char]),
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn takes_only_what_is_kept() {
		for slug in ["open-day", "day_2", "2026-roses", "\u{5ead}\u{5712}"] {
			PostSlug::parse(slug).unwrap().as_str().xpect_eq(slug);
		}
		for slug in [
			"",
			"2026",
			"Open-Day",
			"open day",
			"open.day",
			"caf\u{e9}",
			"cafe\u{301}",
			"\u{20ac}5",
			"\u{304b}\u{3099}",
			"\u{416}",
			"open--day",
			"-open",
			"feed",
		] {
			PostSlug::parse(slug).xpect_err();
		}
		// nine bytes to each of these
		PostSlug::parse(&"\u{5ead}".repeat(22)).xpect_ok();
		PostSlug::parse(&"\u{5ead}".repeat(23)).xpect_err();
	}

	#[beet::test]
	fn reads_what_is_held() {
		PostSlug::read("%e5%ba%ad%e5%9c%92").xpect_eq("\u{5ead}\u{5712}");
	}
}
