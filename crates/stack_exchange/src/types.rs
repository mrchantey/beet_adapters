//! What Stack Exchange answers, as its
//! [types](https://api.stackexchange.com/docs) have it. A field of no value is
//! [left out](https://api.stackexchange.com/docs/absent-fields).
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// By the [wrapper](https://api.stackexchange.com/docs/wrapper).
#[derive(Debug, Deserialize)]
pub(crate) struct WireAnswer<T> {
	pub items: Vec<T>,
	#[serde(default)]
	pub has_more: bool,
	/// The seconds before the same method may be asked again.
	pub backoff: Option<u64>,
}

/// By [`network_user`](https://api.stackexchange.com/docs/types/network-user).
#[derive(Debug, Deserialize)]
pub(crate) struct WireNetworkUser {
	pub account_id: i64,
}

/// By [`shallow_user`](https://api.stackexchange.com/docs/types/shallow-user),
/// of which one who is gone may have
/// [nothing but its type](https://api.stackexchange.com/docs/user-types).
#[derive(Debug, Deserialize)]
pub(crate) struct WireUser {
	pub user_id: Option<u64>,
	pub display_name: Option<String>,
	pub reputation: Option<i64>,
	pub link: Option<String>,
}

/// By [`question`](https://api.stackexchange.com/docs/types/question).
#[derive(Debug, Deserialize)]
pub(crate) struct WireQuestion {
	pub question_id: u64,
	pub title: String,
	pub link: String,
	pub tags: Vec<SmolStr>,
	pub owner: Option<WireUser>,
	pub score: i64,
	pub view_count: u64,
	pub answer_count: u64,
	pub is_answered: bool,
	pub accepted_answer_id: Option<u64>,
	pub creation_date: i64,
	pub last_activity_date: i64,
	pub closed_reason: Option<String>,
	pub content_license: Option<SmolStr>,
	pub body: Option<String>,
}

/// By [`answer`](https://api.stackexchange.com/docs/types/answer).
#[derive(Debug, Deserialize)]
pub(crate) struct WireReply {
	pub answer_id: u64,
	pub question_id: u64,
	pub owner: Option<WireUser>,
	pub score: i64,
	pub is_accepted: bool,
	pub creation_date: i64,
	pub last_edit_date: Option<i64>,
	pub content_license: Option<SmolStr>,
	pub body: Option<String>,
}

/// By [`comment`](https://api.stackexchange.com/docs/types/comment).
#[derive(Debug, Deserialize)]
pub(crate) struct WireComment {
	pub comment_id: u64,
	pub post_id: u64,
	pub owner: Option<WireUser>,
	pub score: i64,
	pub creation_date: i64,
	pub content_license: Option<SmolStr>,
	pub body: Option<String>,
}

/// By [`post`](https://api.stackexchange.com/docs/types/post).
#[derive(Debug, Deserialize)]
pub(crate) struct WirePost {
	pub post_id: u64,
	/// `question`, `answer` or `article`.
	pub post_type: SmolStr,
	pub link: String,
	pub score: i64,
	pub creation_date: i64,
	pub last_activity_date: i64,
	pub body: Option<String>,
}

/// By [`inbox_item`](https://api.stackexchange.com/docs/types/inbox-item),
/// whose kinds "may be introduced without warning".
#[derive(Debug, Deserialize)]
pub(crate) struct WireInboxItem {
	pub item_type: SmolStr,
	pub title: String,
	pub link: String,
	pub creation_date: i64,
	pub is_unread: bool,
	pub question_id: Option<u64>,
	pub answer_id: Option<u64>,
	pub comment_id: Option<u64>,
	pub site: Option<WireSite>,
	pub body: Option<String>,
}

/// By [`site`](https://api.stackexchange.com/docs/types/site).
#[derive(Debug, Deserialize)]
pub(crate) struct WireSite {
	pub api_site_parameter: SmolStr,
}

/// A text as it is shown, which is encoded to stand in a page by any filter
/// that is not [`unsafe`](https://api.stackexchange.com/docs/filters).
fn shown(text: &str) -> String { html_ext::decode_references(text).into() }

/// A `body` as Markdown, which is HTML
/// [whatever the filter](https://api.stackexchange.com/docs/filters). One that
/// is no HTML to be followed is given as it is.
fn markdown(html: &str) -> String {
	/// A picture stands for itself, most being of what the words are about.
	fn own(element: &BsxElement, reader: &mut PostHtml) -> Result<bool> {
		if element.tag.as_str() != "img" {
			return false.xok();
		}
		let Some(source) = PostHtml::attribute(element, "src")
			.and_then(|source| Url::parse(source).ok())
		else {
			return false.xok();
		};
		let words = PostHtml::attribute(element, "alt")
			.filter(|words| !words.trim().is_empty())
			.unwrap_or("picture");
		reader.span(PostMark::Link(source), |reader| {
			reader.words(words);
			OK
		})?;
		true.xok()
	}
	PostHtml::parse(html)
		.and_then(|nodes| PostMarkup::from_html(&nodes, &own))
		.map(|markup| markup.to_markdown().trim().to_string())
		.unwrap_or_else(|_| html.to_string())
}

/// "Rounded to the nearest whole second"
/// ([dates](https://api.stackexchange.com/docs/dates)).
fn time(secs: i64) -> Timestamp { Timestamp::from_secs(secs) }

impl WireUser {
	fn read(self) -> StackExchangeUser {
		StackExchangeUser {
			id: self.user_id,
			name: self.display_name.as_deref().map(shown),
			reputation: self.reputation,
			url: self.link.and_then(|link| Url::parse(link).ok()),
		}
	}
}

impl WireQuestion {
	pub fn read(self) -> Result<StackExchangeQuestion> {
		StackExchangeQuestion {
			id: self.question_id,
			title: shown(&self.title),
			url: Url::parse(&self.link)?,
			tags: self.tags,
			author: self.owner.map(WireUser::read),
			score: self.score,
			views: self.view_count,
			answers: self.answer_count,
			is_answered: self.is_answered,
			accepted_answer: self.accepted_answer_id,
			created: time(self.creation_date),
			active: time(self.last_activity_date),
			closed: self.closed_reason.as_deref().map(shown),
			license: self.content_license,
			body: self.body.as_deref().map(markdown),
		}
		.xok()
	}
}

impl WireReply {
	/// `question` being the address of the one it answers, which an answer
	/// goes by as the [type's examples](https://api.stackexchange.com/docs/types/answer)
	/// have it, no built-in filter saying its own.
	pub fn read(self, question: &Url) -> Result<StackExchangeAnswer> {
		let url = format!(
			"{}/{id}#{id}",
			question.to_string().trim_end_matches('/'),
			id = self.answer_id
		);
		StackExchangeAnswer {
			id: self.answer_id,
			question: self.question_id,
			url: Url::parse(url)?,
			author: self.owner.map(WireUser::read),
			score: self.score,
			is_accepted: self.is_accepted,
			created: time(self.creation_date),
			edited: self.last_edit_date.map(time),
			license: self.content_license,
			body: self.body.as_deref().map(markdown),
		}
		.xok()
	}
}

impl WireComment {
	pub fn read(self) -> StackExchangeComment {
		StackExchangeComment {
			id: self.comment_id,
			post: self.post_id,
			author: self.owner.map(WireUser::read),
			score: self.score,
			created: time(self.creation_date),
			license: self.content_license,
			body: self.body.as_deref().map(markdown),
		}
	}
}

impl WirePost {
	pub fn read(self) -> Result<StackExchangePost> {
		StackExchangePost {
			id: self.post_id,
			kind: self.post_type,
			url: Url::parse(&self.link)?,
			score: self.score,
			created: time(self.creation_date),
			active: time(self.last_activity_date),
			body: self.body.as_deref().map(markdown),
		}
		.xok()
	}
}

impl WireInboxItem {
	pub fn read(self) -> Result<StackExchangeInboxItem> {
		StackExchangeInboxItem {
			kind: self.item_type,
			site: self.site.map(|site| site.api_site_parameter),
			title: shown(&self.title),
			excerpt: self.body.as_deref().map(markdown),
			url: Url::parse(&self.link)?,
			created: time(self.creation_date),
			is_unread: self.is_unread,
			question: self.question_id,
			answer: self.answer_id,
			comment: self.comment_id,
		}
		.xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// What a post is written in, as every one of them is answered.
	#[beet::test]
	fn reads_a_body() {
		markdown(
			"<p>Why is <code>a &lt; b</code>?</p>\n\n<pre class=\"lang-rust \
			 prettyprint-override\"><code>let a = 1;\n</code></pre>\n<p>See \
			 <a href=\"https://example.com/x\">here</a> &amp; there.</p>",
		)
		.as_str()
		.xpect_contains("Why is `a < b`?")
		.xpect_contains("```\nlet a = 1;\n```")
		.xpect_contains("[here](https://example.com/x) & there.");
		markdown(
			"<p><img src=\"https://i.example.com/a.png\" alt=\"the \
			 trace\"></p>",
		)
		.xpect_eq("[the trace](https://i.example.com/a.png)");
		// what is not to be followed is given as it came
		let deep = "<b>".repeat(5_000);
		markdown(&deep).xpect_eq(deep);
	}

	/// A title is encoded, once.
	#[beet::test]
	fn reads_a_title() {
		shown("What does &quot;&amp;amp;&quot; mean in C&#39;s &lt;a&gt;?")
			.xpect_eq("What does \"&amp;\" mean in C's <a>?");
	}
}
