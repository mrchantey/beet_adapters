//! What a [`StackExchangeClient`] does as its user.
use crate::client::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

impl StackExchangeClient {
	/// How long a `request_id` is surely known, "at least five minutes"
	/// ([duplicate requests](https://api.stackexchange.com/docs/duplicate-requests)).
	const KNOWN: Duration = Duration::from_secs(5 * 60);

	/// Do something, under a `request_id` of its own.
	///
	/// One seen before is refused, and is not answered as it was, so what was
	/// sent again and refused so was done or was not.
	async fn send_form<T: DeserializeOwned>(
		&self,
		action: &'static str,
		path: String,
		fields: &[(&str, &str)],
	) -> Result<WireAnswer<T>> {
		self.pause(action).await?;
		let id = CallToken::mint().vendor_key().to_string();
		let form = [
			("site", self.site.as_str()),
			("key", self.key.as_str()),
			("filter", "withbody"),
			// what it is to be, no page saying which it is unsaid
			("preview", "false"),
			("request_id", id.as_str()),
		]
		.iter()
		.chain(fields)
		.fold(Request::get(""), |form, (name, value)| {
			form.with_param(name, value)
		});
		let request = Request::post(path)
			.with_header_raw(
				"content-type",
				"application/x-www-form-urlencoded",
			)
			.with_body(form.query_string());
		let until = Timestamp::now() + Self::KNOWN;
		match self
			.api
			.send(action, request, Resend::Keyed { until })
			.await
		{
			Ok(answer) => self.read_answer(action, answer),
			Err(err) if Self::is_duplicate(&err) => Err(self
				.error(
					action,
					ApiFailureKind::OutcomeUnknown,
					"its answer was lost: look at `stack_exchange/posts` or \
					 the site before asking again",
				)
				.into()),
			Err(err) => Err(err),
		}
	}

	fn failure(err: &BevyError) -> Option<&ApiFailure> {
		err.downcast_ref::<ApiError>().map(|err| &err.failure)
	}

	fn is_duplicate(err: &BevyError) -> bool {
		Self::failure(err).is_some_and(|failure| {
			failure.kind == ApiFailureKind::Conflict
				&& failure.code == StackExchangeReader::DUPLICATE
		})
	}

	fn is_unknown(err: &BevyError) -> bool {
		Self::failure(err).is_some_and(|failure| {
			failure.kind == ApiFailureKind::OutcomeUnknown
		})
	}

	/// What was made, `read` out of its answer.
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::OutcomeUnknown`] where the answer has none
	/// or it does not read, since it was not refused.
	fn made<T, O>(
		&self,
		action: &str,
		answer: WireAnswer<T>,
		read: impl FnOnce(T) -> Result<O>,
	) -> Result<O> {
		answer
			.items
			.into_iter()
			.next()
			.and_then(|item| read(item).ok())
			.ok_or_else(|| {
				self.error(
					action,
					ApiFailureKind::OutcomeUnknown,
					"it was not refused, and its answer does not say what was \
					 made: look at `stack_exchange/posts` or the site before \
					 asking again",
				)
				.into()
			})
	}

	/// By [`/questions/add`](https://api.stackexchange.com/docs/create-question).
	pub fn ask(
		&self,
		receipts: &CallReceipts,
		title: String,
		text: String,
		tags: Vec<SmolStr>,
		token: CallToken,
	) -> Reply<StackExchangeQuestion> {
		let (client, reader) = (self.clone(), self.clone());
		CallReceipts::once(
			Some(receipts),
			"ask",
			token,
			(self.site.clone(), title.clone(), text.clone(), tags.clone()),
			move |_| {
				Box::pin(async move {
					const ACTION: &str = "ask question";
					let answer = client
						.send_form::<WireQuestion>(
							ACTION,
							"questions/add".into(),
							&[
								("title", title.as_str()),
								("body", text.as_str()),
								("tags", tags.join(";").as_str()),
							],
						)
						.await?;
					client.made(ACTION, answer, WireQuestion::read)
				})
			},
			|question| vec![question.id.to_string().into()],
			move |ids| {
				Box::pin(
					async move { reader.question(Self::kept(&ids)?).await },
				)
			},
		)
	}

	/// By
	/// [`/questions/{id}/answers/add`](https://api.stackexchange.com/docs/create-answer).
	pub fn reply(
		&self,
		receipts: &CallReceipts,
		question: u64,
		text: String,
		token: CallToken,
	) -> Reply<StackExchangeAnswer> {
		let (client, reader) = (self.clone(), self.clone());
		CallReceipts::once(
			Some(receipts),
			"answer",
			token,
			(self.site.clone(), question, text.clone()),
			move |_| {
				Box::pin(async move {
					const ACTION: &str = "answer question";
					// whose address is the answer's
					let question = client.question(question).await?;
					let path = format!("questions/{}/answers/add", question.id);
					let answer = client
						.send_form::<WireReply>(ACTION, path, &[(
							"body",
							text.as_str(),
						)])
						.await?;
					client.made(ACTION, answer, |answer| {
						answer.read(&question.url)
					})
				})
			},
			|answer| vec![answer.id.to_string().into()],
			move |ids| {
				Box::pin(async move {
					reader.answer(Self::kept(&ids)?).await?.1.xok()
				})
			},
		)
	}

	/// By
	/// [`/posts/{id}/comments/add`](https://api.stackexchange.com/docs/create-comment).
	pub fn comment_on(
		&self,
		receipts: &CallReceipts,
		post: u64,
		text: String,
		token: CallToken,
	) -> Reply<StackExchangeComment> {
		let (client, reader) = (self.clone(), self.clone());
		CallReceipts::once(
			Some(receipts),
			"comment",
			token,
			(self.site.clone(), post, text.clone()),
			move |_| {
				Box::pin(async move {
					const ACTION: &str = "comment";
					let post = client.post(post).await?;
					let path = format!("posts/{}/comments/add", post.id);
					let answer = client
						.send_form::<WireComment>(ACTION, path, &[(
							"body",
							text.as_str(),
						)])
						.await?;
					client.made(ACTION, answer, |comment| comment.read().xok())
				})
			},
			|comment| vec![comment.id.to_string().into()],
			move |ids| {
				Box::pin(async move { reader.comment(Self::kept(&ids)?).await })
			},
		)
	}

	/// The number a receipt holds.
	fn kept(ids: &[SmolStr]) -> Result<u64> {
		ids.first()
			.ok_or_else(|| bevyhow!("its receipt names nothing"))?
			.parse::<u64>()?
			.xok()
	}

	/// Take an answer to the account's own question, by
	/// [`/answers/{id}/accept`](https://api.stackexchange.com/docs/accept-answer),
	/// one that is taken being answered as it is.
	pub async fn accept(&self, id: u64) -> Result<StackExchangeAnswer> {
		const ACTION: &str = "accept answer";
		let (question, answer) = self.answer(id).await?;
		if answer.is_accepted {
			return answer.xok();
		}
		let sent = self
			.send_form::<WireReply>(ACTION, format!("answers/{id}/accept"), &[])
			.await
			.and_then(|sent| {
				self.made(ACTION, sent, |answer| answer.read(&question.url))
			});
		match sent {
			// what is so already says what happened, though an answer kept
			// from before may not say it yet
			Err(err) if Self::is_unknown(&err) => match self.answer(id).await {
				Ok((_, answer)) if answer.is_accepted => answer.xok(),
				_ => Err(err),
			},
			sent => sent,
		}
	}

	/// Take away a post or a comment of the account's own, which nothing here
	/// brings back.
	pub async fn remove(&self, kind: StackExchangeKind, id: u64) -> Result {
		let (action, path) = match kind {
			StackExchangeKind::Question => ("delete question", "questions"),
			StackExchangeKind::Answer => ("delete answer", "answers"),
			StackExchangeKind::Comment => ("delete comment", "comments"),
		};
		// "in practice, this method will never return an object"
		let sent = self
			.send_form::<serde::de::IgnoredAny>(
				action,
				format!("{path}/{id}/delete"),
				&[],
			)
			.await;
		match sent {
			Ok(_) => OK,
			Err(err) if Self::is_unknown(&err) => {
				let found = match kind {
					StackExchangeKind::Question => {
						self.question(id).await.map(drop)
					}
					StackExchangeKind::Answer => {
						self.wire_answer(id).await.map(drop)
					}
					StackExchangeKind::Comment => {
						self.comment(id).await.map(drop)
					}
				};
				match found {
					Err(found)
						if Self::failure(&found).is_some_and(|failure| {
							failure.kind == ApiFailureKind::NotFound
						}) =>
					{
						OK
					}
					_ => Err(err),
				}
			}
			Err(err) => Err(err),
		}
	}
}
