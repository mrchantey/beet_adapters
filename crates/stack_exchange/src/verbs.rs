//! What can be asked of a Stack Exchange site, and done there.
use crate::client::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Questions by words, tags or both, without their bodies.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn StackExchangeSearchQuestions(
	/// Words to find in the title or the body.
	#[param]
	text: Option<String>,
	/// A tag to have, one for each. A question with any one of them is found.
	#[param]
	tag: Vec<SmolStr>,
	/// A tag not to have, one for each.
	#[param]
	without: Vec<SmolStr>,
	/// Whether an answer was accepted, either being found where left out.
	#[param]
	accepted: Option<bool>,
	/// What comes first: `relevance`, which is the default, `activity`,
	/// `creation` or `votes`.
	#[param]
	order: Option<SmolStr>,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let search = StackExchangeSearch {
		text,
		tags: tag,
		without,
		is_accepted: accepted,
		order: match order {
			Some(order) => StackExchangeOrder::parse(&order)?,
			None => default(),
		},
	};
	let questions = ProductMount::own_of::<StackExchangeClient>(&cx.caller)
		.await?
		.search(&search, page.map(PageCursor::new).as_ref())
		.await?;
	MediaBytes::serialize(MediaType::Json, &questions)
}

/// A question with its answers and the comments on them, bodies in markdown.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn StackExchangeReadQuestion(
	/// The question's number, as its address has it.
	#[param(path)]
	question: u64,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let thread = ProductMount::own_of::<StackExchangeClient>(&cx.caller)
		.await?
		.thread(question)
		.await?;
	MediaBytes::serialize(MediaType::Json, &thread)
}

/// The questions and answers of the account itself on this site, those
/// something last happened to first.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn StackExchangePosts(
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let posts = ProductMount::own_of::<StackExchangeClient>(&cx.caller)
		.await?
		.posts(page.map(PageCursor::new).as_ref())
		.await?;
	MediaBytes::serialize(MediaType::Json, &posts)
}

/// What the account was told of on every site of the network, ie an answer or a
/// comment.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn StackExchangeInbox(
	/// Only what is unread.
	#[param]
	unread: bool,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let items = ProductMount::own_of::<StackExchangeClient>(&cx.caller)
		.await?
		.inbox(unread, None, page.map(PageCursor::new).as_ref())
		.await?;
	MediaBytes::serialize(MediaType::Json, &items)
}

/// Ask a question, which anybody can read.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn StackExchangeAsk(
	/// What is asked, in a line.
	#[param]
	title: String,
	/// The whole of it, in markdown.
	#[param]
	text: String,
	/// A tag the site has, one for each, and one at least.
	#[param]
	tag: Vec<SmolStr>,
	/// Names this act, so asking again posts once. Minted where left out.
	#[param]
	token: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let client =
		ProductMount::own_of::<StackExchangeClient>(&cx.caller).await?;
	let question = client
		.ask(
			&client.receipts(&cx.caller),
			title,
			text,
			tag,
			token.map_or_else(CallToken::mint, CallToken::new),
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &question)
}

/// Answer a question, which anybody can read.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn StackExchangeReply(
	/// The question's number.
	#[param(path)]
	question: u64,
	/// The answer, in markdown.
	#[param]
	text: String,
	/// Names this act, so asking again posts once. Minted where left out.
	#[param]
	token: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let client =
		ProductMount::own_of::<StackExchangeClient>(&cx.caller).await?;
	let answer = client
		.reply(
			&client.receipts(&cx.caller),
			question,
			text,
			token.map_or_else(CallToken::mint, CallToken::new),
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &answer)
}

/// Comment on a question or an answer, which anybody can read.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn StackExchangeCreateComment(
	/// The number of the question or the answer.
	#[param(path)]
	post: u64,
	/// What to say, in a line or two.
	#[param]
	text: String,
	/// Names this act, so asking again posts once. Minted where left out.
	#[param]
	token: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let client =
		ProductMount::own_of::<StackExchangeClient>(&cx.caller).await?;
	let comment = client
		.comment_on(
			&client.receipts(&cx.caller),
			post,
			text,
			token.map_or_else(CallToken::mint, CallToken::new),
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &comment)
}

/// Accept an answer to a question of the account's own that has none accepted.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn StackExchangeAccept(
	/// The answer's number.
	#[param(path)]
	answer: u64,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let answer = ProductMount::own_of::<StackExchangeClient>(&cx.caller)
		.await?
		.accept(answer)
		.await?;
	MediaBytes::serialize(MediaType::Json, &answer)
}

/// Delete a question, an answer or a comment of the account's own, which
/// nothing here brings back.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn StackExchangeRemove(
	/// What it is: `question`, `answer` or `comment`.
	#[param(path)]
	kind: SmolStr,
	/// Its number.
	#[param(path)]
	id: u64,
	cx: ActionContext<RequestParts>,
) -> Result {
	ProductMount::own_of::<StackExchangeClient>(&cx.caller)
		.await?
		.remove(StackExchangeKind::parse(&kind)?, id)
		.await
}

impl StackExchangeClient {
	fn receipts(&self, caller: &AsyncEntity) -> CallReceipts {
		CallReceipts::nearest(
			caller.clone(),
			StackExchange::ID,
			SmolStr::new(self.account.name()),
		)
	}

	/// The client a call is to, and the number it gives `name`.
	async fn called(
		cx: &ActionContext<Request>,
		name: &str,
	) -> Result<(Self, u64)> {
		let id = match cx.input.params().last(name) {
			// as an agent gives a number
			Some(ParamInput::Json(json)) => {
				MediaType::Json.deserialize::<u64>(json.as_bytes())?
			}
			_ => Verb::argument(&cx.input, name)?.parse::<u64>()?,
		};
		let client = ProductMount::own_of::<Self>(&cx.caller).await?;
		(client, id).xok()
	}
}

impl StackExchangeAsk {
	/// The whole of what would be asked, for whoever is asked to consent to it.
	pub(crate) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let title = Verb::argument(&cx.input, "title")?;
		let text = Verb::argument(&cx.input, "text")?;
		let mut tags = Vec::new();
		for input in cx.input.params().inputs("tag") {
			match input {
				ParamInput::Text(tag) => tags.push(tag.clone()),
				// as an agent gives them all
				ParamInput::Json(json) => tags.extend(
					MediaType::Json
						.deserialize::<Vec<SmolStr>>(json.as_bytes())?,
				),
				ParamInput::Bare | ParamInput::Remove => {}
			}
		}
		let tags = tags.join(", ");
		let client =
			ProductMount::own_of::<StackExchangeClient>(&cx.caller).await?;
		format!(
			"ask everybody on {}, tagged {tags}: `{title}`\n\n{text}",
			client.site
		)
		.xok()
	}
}

impl StackExchangeReply {
	/// What would be answered, and to what.
	pub(crate) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let (client, id) = StackExchangeClient::called(&cx, "question").await?;
		let text = Verb::argument(&cx.input, "text")?;
		let question = client.question(id).await?;
		format!("answer `{}` on {}\n\n{text}", question.title, client.site)
			.xok()
	}
}

impl StackExchangeCreateComment {
	/// What would be said, and of what.
	pub(crate) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let (client, id) = StackExchangeClient::called(&cx, "post").await?;
		let text = Verb::argument(&cx.input, "text")?;
		let post = client.post(id).await?;
		format!("comment on the {} {}\n\n{text}", post.kind, post.url).xok()
	}
}

impl StackExchangeAccept {
	/// Whose answer would be accepted, and to what.
	pub(crate) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let (client, id) = StackExchangeClient::called(&cx, "answer").await?;
		let (question, answer) = client.answer(id).await?;
		let author = answer
			.author
			.and_then(|author| author.name)
			.unwrap_or_else(|| "somebody".into());
		format!(
			"accept the answer {id} of {author} to `{}` on {}",
			question.title, client.site
		)
		.xok()
	}
}

impl StackExchangeRemove {
	/// What would be deleted.
	pub(crate) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let kind =
			StackExchangeKind::parse(&Verb::argument(&cx.input, "kind")?)?;
		let (client, id) = StackExchangeClient::called(&cx, "id").await?;
		let what = match kind {
			StackExchangeKind::Question => {
				let question = client.question(id).await?;
				format!("the question `{}`", question.title)
			}
			StackExchangeKind::Answer => {
				let (question, _) = client.answer(id).await?;
				format!("the answer {id} to `{}`", question.title)
			}
			StackExchangeKind::Comment => {
				let comment = client.comment(id).await?;
				format!("the comment `{}`", comment.body.unwrap_or_default())
			}
		};
		format!("delete {what} on {}, for good", client.site).xok()
	}
}
