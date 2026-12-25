//! [`StackExchangeClient`], the API as one account asks it of one site.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

/// What a [`StackExchange`] asks through, shared by its verbs and its feeds.
#[derive(Debug, Clone, Component)]
pub(crate) struct StackExchangeClient {
	pub api: ApiClient,
	pub account: VendorAccount,
	/// The app's request key.
	pub key: SmolStr,
	/// The site, as the API's `site` names it.
	pub site: SmolStr,
	/// When each method may next be asked, of those told to wait.
	pub pauses: Arc<Mutex<HashMap<SmolStr, Timestamp>>>,
}

impl ProductProvider for StackExchangeClient {
	fn id(&self) -> &'static str { StackExchange::ID }
	fn describe(&self) -> String {
		format!("{} as `{}`", self.site, self.account.name())
	}
}

impl StackExchangeClient {
	/// The most a page holds
	/// ([paging](https://api.stackexchange.com/docs/paging)).
	const PAGE: &'static str = "100";
	/// The most ids one request may name
	/// ([batching](https://api.stackexchange.com/docs/vectors)).
	const MOST_IDS: usize = 100;
	/// The [built-in filter](https://api.stackexchange.com/docs/filters) that
	/// leaves no body out.
	const WITH_BODY: &'static str = "withbody";

	/// An error of Stack Exchange's own kind, for what it answered with none.
	pub fn error(
		&self,
		action: &str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> ApiError {
		ApiError {
			product: StackExchange::ID.into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
	}

	// ---- asking ----

	/// Wait until `action` may be asked again, as its last answer told.
	///
	/// "When an application receives a response with the backoff field set, it
	/// must wait that many seconds before hitting the same method again"
	/// ([throttles](https://api.stackexchange.com/docs/throttle)).
	///
	/// # Errors
	/// Errors where that is longer than the client waits for a throttle.
	pub async fn pause(&self, action: &str) -> Result {
		let ready = self
			.pauses
			.lock()
			.unwrap_or_else(PoisonError::into_inner)
			.get(action)
			.copied();
		let Some(ready) = ready else {
			return OK;
		};
		let wait = ready.millis() - Timestamp::now().millis();
		if wait <= 0 {
			return OK;
		}
		let wait = Duration::from_millis(wait as u64);
		if wait > ApiClient::PATIENCE {
			let mut err = self.error(
				action,
				ApiFailureKind::Throttled,
				format!("asks for {} seconds between two", wait.as_secs()),
			);
			err.failure.retry_at = Some(ready);
			return Err(err.into());
		}
		wait_ext::sleep(wait).await;
		OK
	}

	/// What `answer` holds, keeping how long it asks to be left alone.
	pub fn read_answer<T: DeserializeOwned>(
		&self,
		action: &str,
		answer: ApiResponse,
	) -> Result<WireAnswer<T>> {
		let answer = answer.json::<WireAnswer<T>>()?;
		if let Some(backoff) = answer.backoff {
			let ready = Timestamp::now() + Duration::from_secs(backoff);
			self.pauses
				.lock()
				.unwrap_or_else(PoisonError::into_inner)
				.insert(action.into(), ready);
		}
		answer.xok()
	}

	/// Read what is of the whole network.
	async fn get_network<T: DeserializeOwned>(
		&self,
		action: &str,
		request: Request,
	) -> Result<WireAnswer<T>> {
		self.pause(action).await?;
		let request = request.with_param("key", &self.key);
		let answer = self.api.send(action, request, Resend::Safe).await?;
		self.read_answer(action, answer)
	}

	/// Read what is of this site.
	async fn get<T: DeserializeOwned>(
		&self,
		action: &str,
		request: Request,
	) -> Result<WireAnswer<T>> {
		self.get_network(action, request.with_param("site", &self.site))
			.await
	}

	/// `request` for the page `page` says, the first for `None`.
	fn paged(
		request: Request,
		page: Option<&PageCursor>,
	) -> Result<(Request, u32)> {
		let page = match page {
			None => 1,
			Some(page) => page.as_str().parse::<u32>().map_err(|_| {
				bevyhow!("`{}` is no page of a listing", page.as_str())
			})?,
		};
		let request = request
			.with_param("page", &page.to_string())
			.with_param("pagesize", Self::PAGE);
		(request, page).xok()
	}

	/// A page of what `read` makes of each item.
	fn page<T, O>(
		answer: WireAnswer<T>,
		page: u32,
		read: impl FnMut(T) -> Result<O>,
	) -> Result<Paged<O>> {
		Paged {
			items: answer.items.into_iter().map(read).collect::<Result<_>>()?,
			next: answer
				.has_more
				.then(|| PageCursor::new((page + 1).to_string())),
		}
		.xok()
	}

	/// Ids as the API takes several.
	fn join(ids: impl IntoIterator<Item = impl ToString>) -> String {
		ids.into_iter()
			.map(|id| id.to_string())
			.collect::<Vec<_>>()
			.join(";")
	}

	/// The one item an id names. One nobody has is answered by nothing.
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::NotFound`] where there is none.
	async fn require<T: DeserializeOwned>(
		&self,
		action: &str,
		path: &str,
		what: &str,
		id: u64,
	) -> Result<T> {
		let request = Request::get(format!("{path}/{id}"))
			.with_param("filter", Self::WITH_BODY);
		self.get::<T>(action, request)
			.await?
			.items
			.into_iter()
			.next()
			.ok_or_else(|| {
				self.error(
					action,
					ApiFailureKind::NotFound,
					format!("{} has no {what} {id}", self.site),
				)
				.into()
			})
	}

	// ---- reading ----

	/// By [`/search/advanced`](https://api.stackexchange.com/docs/advanced-search).
	///
	/// # Errors
	/// Errors where it searches for nothing.
	pub async fn search(
		&self,
		search: &StackExchangeSearch,
		page: Option<&PageCursor>,
	) -> Result<Paged<StackExchangeQuestion>> {
		if search.text.is_none() && search.tags.is_empty() {
			bevybail!("give words or a tag to search for");
		}
		// relevance is to words
		let order = match (search.order, &search.text) {
			(StackExchangeOrder::Relevance, None) => {
				StackExchangeOrder::Activity
			}
			(order, _) => order,
		};
		let mut request = Request::get("search/advanced")
			.with_param("order", "desc")
			.with_param("sort", order.as_str());
		if let Some(text) = &search.text {
			request = request.with_param("q", text);
		}
		if !search.tags.is_empty() {
			request = request.with_param("tagged", &search.tags.join(";"));
		}
		if !search.without.is_empty() {
			request =
				request.with_param("nottagged", &search.without.join(";"));
		}
		if let Some(is_accepted) = search.is_accepted {
			let is_accepted = match is_accepted {
				true => "True",
				false => "False",
			};
			request = request.with_param("accepted", is_accepted);
		}
		let (request, page) = Self::paged(request, page)?;
		let answer = self.get("search questions", request).await?;
		Self::page(answer, page, WireQuestion::read)
	}

	/// Questions of all of `tags`, which `;` parts, something happened to since
	/// a time, by [`/questions`](https://api.stackexchange.com/docs/questions).
	///
	/// The latest first, so that one moving while its pages are read pushes
	/// others onto the next, where they are told twice, and is itself told of
	/// at the next asking.
	pub async fn active_questions(
		&self,
		tags: &str,
		since: Option<Timestamp>,
		page: Option<&PageCursor>,
	) -> Result<Paged<StackExchangeQuestion>> {
		let mut request = Request::get("questions")
			.with_param("tagged", tags)
			.with_param("order", "desc")
			.with_param("sort", "activity");
		if let Some(since) = since {
			request = request.with_param("min", &since.secs().to_string());
		}
		let (request, page) = Self::paged(request, page)?;
		let answer = self.get("read questions", request).await?;
		Self::page(answer, page, WireQuestion::read)
	}

	pub async fn question(&self, id: u64) -> Result<StackExchangeQuestion> {
		self.require::<WireQuestion>(
			"read question",
			"questions",
			"question",
			id,
		)
		.await?
		.read()
	}

	/// An answer alone.
	pub async fn wire_answer(&self, id: u64) -> Result<WireReply> {
		self.require("read answer", "answers", "answer", id).await
	}

	/// An answer, and the question it is to.
	pub async fn answer(
		&self,
		id: u64,
	) -> Result<(StackExchangeQuestion, StackExchangeAnswer)> {
		let answer = self.wire_answer(id).await?;
		let question = self.question(answer.question_id).await?;
		let answer = answer.read(&question.url)?;
		(question, answer).xok()
	}

	pub async fn comment(&self, id: u64) -> Result<StackExchangeComment> {
		self.require::<WireComment>("read comment", "comments", "comment", id)
			.await?
			.read()
			.xok()
	}

	/// What a number is of, a question or an answer.
	pub async fn post(&self, id: u64) -> Result<StackExchangePost> {
		self.require::<WirePost>("read post", "posts", "post", id)
			.await?
			.read()
	}

	/// A question, its answers and the comments on them all.
	pub async fn thread(&self, id: u64) -> Result<StackExchangeThread> {
		let question = self.question(id).await?;
		let request = Request::get(format!("questions/{id}/answers"))
			.with_param("order", "desc")
			.with_param("sort", "votes")
			.with_param("pagesize", Self::PAGE)
			.with_param("filter", Self::WITH_BODY);
		let answers = self.get::<WireReply>("read answers", request).await?;
		let mut is_partial = answers.has_more;
		let answers = answers
			.items
			.into_iter()
			.map(|answer| answer.read(&question.url))
			.collect::<Result<Vec<_>>>()?;
		// the question is one of the ids
		let posts = std::iter::once(id)
			.chain(answers.iter().map(|answer| answer.id))
			.take(Self::MOST_IDS);
		is_partial |= answers.len() >= Self::MOST_IDS;
		let request =
			Request::get(format!("posts/{}/comments", Self::join(posts)))
				.with_param("order", "asc")
				.with_param("sort", "creation")
				.with_param("pagesize", Self::PAGE)
				.with_param("filter", Self::WITH_BODY);
		let comments =
			self.get::<WireComment>("read comments", request).await?;
		StackExchangeThread {
			question,
			answers,
			is_partial: is_partial || comments.has_more,
			comments: comments
				.items
				.into_iter()
				.map(WireComment::read)
				.collect(),
		}
		.xok()
	}

	/// The account's questions and answers, by
	/// [`/me/posts`](https://api.stackexchange.com/docs/me-posts).
	pub async fn posts(
		&self,
		page: Option<&PageCursor>,
	) -> Result<Paged<StackExchangePost>> {
		let request = Request::get("me/posts")
			.with_param("order", "desc")
			.with_param("sort", "activity")
			.with_param("filter", Self::WITH_BODY);
		let (request, page) = Self::paged(request, page)?;
		let answer = self.get("read posts", request).await?;
		Self::page(answer, page, WirePost::read)
	}

	/// What the account was told of, by
	/// [`/inbox`](https://api.stackexchange.com/docs/me-inbox), or what of it
	/// is unread, by
	/// [`/inbox/unread`](https://api.stackexchange.com/docs/inbox-unread).
	pub async fn inbox(
		&self,
		is_unread: bool,
		since: Option<Timestamp>,
		page: Option<&PageCursor>,
	) -> Result<Paged<StackExchangeInboxItem>> {
		let (action, path) = match is_unread {
			true => ("read unread inbox", "inbox/unread"),
			false => ("read inbox", "inbox"),
		};
		let mut request =
			Request::get(path).with_param("filter", Self::WITH_BODY);
		if let Some(since) = since {
			request = request.with_param("since", &since.secs().to_string());
		}
		let (request, page) = Self::paged(request, page)?;
		let answer = self.get_network(action, request).await?;
		Self::page(answer, page, WireInboxItem::read)
	}
}
