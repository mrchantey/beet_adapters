//! What is said in the margin of a document.
use super::api::*;
use super::types::*;
use super::verbs::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// A comment and what was answered to it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GoogleDocComment {
	pub id: SmolStr,
	/// The words it is on, as they were when it was written.
	pub on: String,
	/// `None` where Google does not name them.
	pub author: Option<SmolStr>,
	/// Whether it is the account's own.
	pub is_own: bool,
	pub text: String,
	pub written: Option<Timestamp>,
	pub is_resolved: bool,
	pub replies: Vec<GoogleDocReply>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GoogleDocReply {
	pub id: SmolStr,
	/// `None` where Google does not name them.
	pub author: Option<SmolStr>,
	/// Whether it is the account's own.
	pub is_own: bool,
	/// Empty for one that only resolves the comment, or opens it again.
	pub text: String,
	pub written: Option<Timestamp>,
}

/// What a comment written came to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GoogleDocCommented {
	/// The comment, the one answered where it is an answer.
	pub comment: SmolStr,
	/// The answer.
	pub reply: Option<SmolStr>,
}

/// The comments on a document and their answers, those resolved among them.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleDocsComments(
	/// Its id, the part of its address between `/d/` and `/edit`.
	#[param(path)]
	document: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let document = GoogleDocId::parse(&document)?;
	let comments = ProductMount::own_of::<GoogleDocsApi>(&cx.caller)
		.await?
		.commented(&document)
		.await?
		.comments
		.into_iter()
		// one removed has nothing to say
		.filter(|thread| !thread.head_post.deleted)
		.map(GoogleDocComment::from)
		.collect::<Vec<_>>();
	MediaBytes::serialize(MediaType::Json, &comments)
}

/// Comment on some words of a document, or answer a comment, of which Google
/// tells whoever it would of one written there.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleDocsComment(
	/// The id of the document to comment in.
	#[param(path)]
	document: SmolStr,
	cx: ActionContext<Request>,
) -> Result<MediaBytes> {
	let document = GoogleDocId::parse(&document)?;
	let (api, receipts) = GoogleDocsApi::with_receipts(&cx.caller).await?;
	let input = cx.input.body.into_json::<GoogleDocsCommentInput>().await?;
	input.validate()?;
	let token = GoogleDocsApi::token(input.token.clone());
	let commented = api.comment_once(&receipts, document, input, token).await?;
	MediaBytes::serialize(MediaType::Json, &commented)
}

/// What [`GoogleDocsComment`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct GoogleDocsCommentInput {
	/// Plain text, 2,048 bytes at most.
	pub text: String,
	/// The words to comment on, in one place of the document alone, within one
	/// paragraph and without Markdown's marks. Either this or `reply_to`.
	#[serde(default)]
	pub on: Option<String>,
	/// The id of the tab they are in, any where left out.
	#[serde(default)]
	pub tab: Option<SmolStr>,
	/// The id of the comment to answer.
	#[serde(default)]
	pub reply_to: Option<SmolStr>,
	/// Resolve the comment answered.
	#[serde(default)]
	pub resolve: bool,
	/// Names this act, so asking again writes one. Minted where left out.
	#[serde(default)]
	pub token: Option<SmolStr>,
}

impl GoogleDocsCommentInput {
	/// The most Google takes of one
	/// ([InsertCommentRequest](https://developers.google.com/workspace/docs/api/reference/rest/v1/documents/request#insertcommentrequest)).
	const LONGEST: usize = 2_048;

	fn validate(&self) -> Result {
		if self.text.trim().is_empty() {
			bevybail!("a comment says something: give it `text`");
		}
		if self.text.len() > Self::LONGEST {
			bevybail!(
				"a comment is {} bytes at most, and this one is {}",
				Self::LONGEST,
				self.text.len()
			);
		}
		if self.on.is_some() == self.reply_to.is_some() {
			bevybail!(
				"a comment is `on` some words or a `reply_to` another: give \
				 one of the two"
			);
		}
		if self.reply_to.is_none() && self.resolve {
			bevybail!("only an answer to a comment resolves it");
		}
		if self.reply_to.is_some() && self.tab.is_some() {
			bevybail!("an answer is where its comment is: leave out the `tab`");
		}
		OK
	}
}

impl GoogleDocsComment {
	pub(super) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let named = GoogleDocsApi::named(&cx.caller, &cx.input).await?;
		let input = cx.input.body.into_json::<GoogleDocsCommentInput>().await?;
		input.validate()?;
		let GoogleDocsCommentInput {
			text, on, reply_to, ..
		} = &input;
		let place = match (on, reply_to) {
			(Some(on), _) => format!("comment on `{on}`"),
			(None, reply_to) => {
				let act = match input.resolve {
					true => "answer and resolve",
					false => "answer",
				};
				let comment = reply_to.as_deref().unwrap_or_default();
				format!("{act} the comment {comment}")
			}
		};
		format!("{place} in {named}: `{text}`").xok()
	}
}

impl From<WireThread> for GoogleDocComment {
	fn from(thread: WireThread) -> Self {
		let head = thread.head_post;
		Self {
			id: thread.comment_id,
			on: thread.plain_text_quote,
			author: head.author.display_name,
			is_own: head.author.me,
			text: head.content,
			written: head
				.create_time
				.as_deref()
				.and_then(Timestamp::parse_rfc3339),
			is_resolved: thread.status == "RESOLVED",
			replies: thread
				.replies
				.into_iter()
				.filter(|reply| !reply.deleted)
				.map(|reply| GoogleDocReply {
					id: reply.post_id,
					author: reply.author.display_name,
					is_own: reply.author.me,
					text: reply.content,
					written: reply
						.create_time
						.as_deref()
						.and_then(Timestamp::parse_rfc3339),
				})
				.collect(),
		}
	}
}
