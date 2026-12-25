//! What Stack Exchange has, as its verbs answer it.
use beet::prelude::*;

/// Whoever wrote something. Of one who is gone there may be no more than a
/// name, or nothing.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct StackExchangeUser {
	/// Their number on this site, which is another on every other.
	pub id: Option<u64>,
	pub name: Option<String>,
	pub reputation: Option<i64>,
	pub url: Option<Url>,
}

/// A question, its `body` only where it was asked for alone.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct StackExchangeQuestion {
	pub id: u64,
	pub title: String,
	pub url: Url,
	pub tags: Vec<SmolStr>,
	/// Whom to credit where it is shown.
	pub author: Option<StackExchangeUser>,
	pub score: i64,
	pub views: u64,
	/// How many answers it has.
	pub answers: u64,
	/// Whether an answer was accepted or voted for.
	pub is_answered: bool,
	/// The answer whoever asked it took.
	pub accepted_answer: Option<u64>,
	pub created: Timestamp,
	/// When something last happened to it, an answer or an edit among them.
	pub active: Timestamp,
	/// Why it takes no more answers, `None` while it does.
	pub closed: Option<String>,
	/// What its words may be used under, ie `CC BY-SA 4.0`.
	pub license: Option<SmolStr>,
	/// Markdown.
	pub body: Option<String>,
}

/// An answer to a question.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct StackExchangeAnswer {
	pub id: u64,
	pub question: u64,
	pub url: Url,
	pub author: Option<StackExchangeUser>,
	pub score: i64,
	/// Whether whoever asked took it.
	pub is_accepted: bool,
	pub created: Timestamp,
	pub edited: Option<Timestamp>,
	pub license: Option<SmolStr>,
	/// Markdown.
	pub body: Option<String>,
}

/// A comment on a question or an answer.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct StackExchangeComment {
	pub id: u64,
	/// The question or the answer it is on.
	pub post: u64,
	pub author: Option<StackExchangeUser>,
	pub score: i64,
	pub created: Timestamp,
	pub license: Option<SmolStr>,
	/// Markdown.
	pub body: Option<String>,
}

/// A question with what was said to it.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct StackExchangeThread {
	pub question: StackExchangeQuestion,
	/// The most voted for first, a hundred at most.
	pub answers: Vec<StackExchangeAnswer>,
	/// On the question and on [`answers`](Self::answers), the oldest first, a
	/// hundred at most.
	pub comments: Vec<StackExchangeComment>,
	/// Whether there are answers or comments beyond these.
	pub is_partial: bool,
}

/// A question or an answer of the account's own.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct StackExchangePost {
	pub id: u64,
	/// `question` or `answer`, or what else the site has.
	pub kind: SmolStr,
	pub url: Url,
	pub score: i64,
	pub created: Timestamp,
	pub active: Timestamp,
	/// Markdown.
	pub body: Option<String>,
}

/// Something the account was told of, on any site of the network.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct StackExchangeInboxItem {
	/// What it is, ie `new_answer` or `comment`, among words Stack Exchange may
	/// add to.
	pub kind: SmolStr,
	/// The site it is on, `None` for what is of the whole network.
	pub site: Option<SmolStr>,
	/// Of the post it is about.
	pub title: String,
	/// How what was written begins.
	pub excerpt: Option<String>,
	pub url: Url,
	pub created: Timestamp,
	pub is_unread: bool,
	pub question: Option<u64>,
	pub answer: Option<u64>,
	pub comment: Option<u64>,
}

/// What to search a site for, words or a tag at least.
#[derive(Debug, Default, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct StackExchangeSearch {
	pub text: Option<String>,
	/// Tags of which a question has any one.
	pub tags: Vec<SmolStr>,
	/// Tags of which it has none.
	pub without: Vec<SmolStr>,
	/// Whether an answer to it was accepted.
	pub is_accepted: Option<bool>,
	pub order: StackExchangeOrder,
}

/// Which questions come first.
#[derive(
	Debug, Default, Clone, Copy, PartialEq, Eq, Reflect, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum StackExchangeOrder {
	/// Those that fit the words best.
	#[default]
	Relevance,
	/// Those something last happened to.
	Activity,
	/// The newest.
	Creation,
	/// Those most voted for.
	Votes,
}

impl StackExchangeOrder {
	/// What the API's `sort` calls it.
	pub(crate) fn as_str(&self) -> &'static str {
		match self {
			Self::Relevance => "relevance",
			Self::Activity => "activity",
			Self::Creation => "creation",
			Self::Votes => "votes",
		}
	}

	/// # Errors
	/// Errors with the words there are.
	pub fn parse(text: &str) -> Result<Self> {
		[Self::Relevance, Self::Activity, Self::Creation, Self::Votes]
			.into_iter()
			.find(|order| order.as_str() == text)
			.ok_or_else(|| {
				bevyhow!(
					"`{text}` is no order: `relevance`, `activity`, `creation` or \
				 `votes`"
				)
			})
	}
}

/// What of the account's own can be taken away.
#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Reflect, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum StackExchangeKind {
	Question,
	Answer,
	Comment,
}

impl StackExchangeKind {
	pub(crate) fn as_str(&self) -> &'static str {
		match self {
			Self::Question => "question",
			Self::Answer => "answer",
			Self::Comment => "comment",
		}
	}

	/// # Errors
	/// Errors with the words there are.
	pub fn parse(text: &str) -> Result<Self> {
		[Self::Question, Self::Answer, Self::Comment]
			.into_iter()
			.find(|kind| kind.as_str() == text)
			.ok_or_else(|| {
				bevyhow!("`{text}` is no `question`, `answer` or `comment`")
			})
	}
}
