//! [`ContractChecks`], the nine checks every contract's suite is made of.
use super::*;
use crate::prelude::*;
use beet::prelude::*;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

/// The checks a contract's suite is made of, each over one method of its
/// handle and each error naming the method:
///
/// 1. [`pages`](Self::pages), [`listing`](Self::listing): a listing read to its
///    end.
/// 2. [`read`](Self::read), and [`read_bytes`](Self::read_bytes) for a file's:
///    a lapsed token refreshed once and unseen, a second refusal answered.
/// 3. The same two: a throttle obeyed to the vendor's own time, and one
///    past the client's patience answered with it.
/// 4. [`missing`](Self::missing), [`missing_parent`](Self::missing_parent), and
///    a refused scope by [`read`](Self::read).
/// 5. [`read`](Self::read), [`act`](Self::act), [`spoiled`](Self::spoiled),
///    [`settles`](Self::settles): a malformed reply, never quoted.
/// 6. [`act`](Self::act): done once for each [`CallToken`].
/// 7. [`act`](Self::act), [`spoiled`](Self::spoiled): a lost reply said to be
///    one, and never repeated. [`settles`](Self::settles): one harmless to
///    repeat.
/// 8. [`ability`](Self::ability): what is lacking says so, what is declared
///    works.
/// 9. [`hides_credential`](Self::hides_credential), and every error met by the
///    others.
#[derive(Clone)]
pub struct ContractChecks {
	mock: MockTransport,
	/// The acts asked for so far, which tells one from the next.
	acts: Arc<AtomicUsize>,
}

impl ContractChecks {
	pub fn new(mock: &MockTransport) -> Self {
		Self {
			mock: mock.clone(),
			acts: default(),
		}
	}

	/// The vendor asked, for what it was sent.
	pub fn mock(&self) -> &MockTransport { &self.mock }

	/// Check 1, for the listing a mock holds most of: every item, over at least
	/// three pages.
	///
	/// A mock holds an empty page with a `next` among them, where its vendor or
	/// a filter of the adapter's can answer one.
	pub async fn pages<T: Send>(
		&self,
		what: &str,
		ask: impl Fn(Option<PageCursor>) -> Reply<Paged<T>> + Send + Sync,
	) -> Result<Vec<T>> {
		let (items, pages) = self.read_all(what, ask).await?;
		if pages < 3 {
			bevybail!(
				"`{what}` was read in {pages} pages: give its mock at least \
				 three"
			);
		}
		items.xok()
	}

	/// Check 1, for any other listing: every item, over however many pages.
	pub async fn listing<T: Send>(
		&self,
		what: &str,
		ask: impl Fn(Option<PageCursor>) -> Reply<Paged<T>> + Send + Sync,
	) -> Result<Vec<T>> {
		self.read_all(what, ask).await.map(|(items, _)| items)
	}

	/// Checks 2 to 5 for a method that reads, `ask` being one that succeeds.
	pub async fn read<T: Send>(
		&self,
		what: &str,
		ask: impl Fn() -> Reply<T> + Send + Sync,
	) -> Result {
		self.read_bytes(what, &ask).await?;

		// 5. a reply the vendor does not document
		self.mock.fail_next(MockFault::Malformed);
		let answer = ask().await;
		self.mock.settle_faults();
		self.refusal(what, "a malformed reply", answer, &[
			ApiFailureKind::Invalid,
		])?;
		// none of which spoils the next
		self.ok(what, ask().await)?;
		OK
	}

	/// Checks 2 to 4 alone, as [`read`](Self::read) has them, for one that
	/// answers whatever bytes come, ie a file's.
	pub async fn read_bytes<T: Send>(
		&self,
		what: &str,
		ask: impl Fn() -> Reply<T> + Send + Sync,
	) -> Result {
		self.ok(what, ask().await)?;
		self.lapsed_token(what, &ask).await?;
		self.throttled(what, &ask).await?;

		// 4. a scope never granted
		let scope = MockRefusal::RefusedScope;
		if let Some(answer) = self.refused(scope, 1, &ask).await? {
			self.refusal(what, "a refused scope", answer, &[
				ApiFailureKind::MissingScope,
				ApiFailureKind::Forbidden,
			])?;
		}
		OK
	}

	/// Check 4 for a method that finds one item: a missing one is `None`.
	pub async fn missing<T: Send>(
		&self,
		what: &str,
		ask: impl Fn() -> Reply<Option<T>> + Send + Sync,
	) -> Result {
		let refusal = MockRefusal::NotFound;
		let Some(answer) = self.refused(refusal, 1, &ask).await? else {
			return OK;
		};
		match self.ok(what, answer)? {
			None => OK,
			Some(_) => bevybail!("`{what}` found an item that is missing"),
		}
	}

	/// Check 4 for a method that reads what is beneath an item: a missing item
	/// is [`NotFound`](ApiFailureKind::NotFound).
	pub async fn missing_parent<T: Send>(
		&self,
		what: &str,
		ask: impl Fn() -> Reply<T> + Send + Sync,
	) -> Result {
		let refusal = MockRefusal::NotFound;
		let Some(answer) = self.refused(refusal, 1, &ask).await? else {
			return OK;
		};
		self.refusal(what, "a missing parent", answer, &[
			ApiFailureKind::NotFound,
		])?;
		OK
	}

	/// Checks 5 to 7 for a method that acts by token.
	///
	/// `ask` does the act its number names, ie creating a task of that title,
	/// and `happened` counts how often that act has been done, as a read or
	/// [`MockTransport::calls`] tells. `is_keyed` is whether the vendor itself
	/// honors the token.
	pub async fn act<T: Send>(
		&self,
		what: &str,
		is_keyed: bool,
		ask: impl Fn(usize, CallToken) -> Reply<T> + Send + Sync,
		happened: impl Fn(usize) -> Reply<usize> + Send + Sync,
	) -> Result {
		// 6. twice under one token
		let act = self.next_act();
		let token = CallToken::new(format!("check-{act}"));
		self.ok(what, ask(act, token.clone()).await)?;
		self.ok(what, ask(act, token).await)?;
		match happened(act).await? {
			1 => {}
			count => bevybail!(
				"`{what}` asked for twice under one token happened {count} \
				 times"
			),
		}
		self.spoiled(what, is_keyed, ask, happened).await
	}

	/// Checks 5 and 7 alone, as [`act`](Self::act) has them, for one that asked
	/// for twice is refused, ie a refund.
	pub async fn spoiled<T: Send>(
		&self,
		what: &str,
		is_keyed: bool,
		ask: impl Fn(usize, CallToken) -> Reply<T> + Send + Sync,
		happened: impl Fn(usize) -> Reply<usize> + Send + Sync,
	) -> Result {
		// 7. any one of its replies lost
		let ready = |_| -> Reply { Box::pin(async { OK }) };
		let fault = MockFault::LoseReply;
		let lost = self
			.spoil_each_reply(what, fault, &ready, &ask, &happened)
			.await?;
		match (lost, is_keyed) {
			(0, false) => bevybail!(
				"`{what}` lost its reply and never answered \
				 `OutcomeUnknown`: it is `Keyed`, or it is sent again where \
				 that acts twice"
			),
			(1.., true) => bevybail!(
				"`{what}` is `Keyed` and answered `OutcomeUnknown`, where it \
				 may be sent again"
			),
			_ => {}
		}
		// 5. any one of its replies malformed
		let fault = MockFault::Malformed;
		self.spoil_each_reply(what, fault, &ready, &ask, &happened)
			.await?;
		OK
	}

	/// Checks 5 and 7 for a method that lands on the same result however often
	/// it is asked, ie an unsubscribe.
	///
	/// `ready` puts in place what the act its number names acts on, unspoiled,
	/// and `holds` is whether that act has been done, as a read tells.
	pub async fn settles<T: Send>(
		&self,
		what: &str,
		ready: impl Fn(usize) -> Reply + Send + Sync,
		ask: impl Fn(usize) -> Reply<T> + Send + Sync,
		holds: impl Fn(usize) -> Reply<bool> + Send + Sync,
	) -> Result {
		let ask = |act, _: CallToken| ask(act);
		let happened = |act| -> Reply<usize> {
			let holds = holds(act);
			Box::pin(async move { usize::from(holds.await?).xok() })
		};
		for fault in [MockFault::LoseReply, MockFault::Malformed] {
			self.spoil_each_reply(what, fault, &ready, &ask, &happened)
				.await?;
		}
		OK
	}

	/// Check 8: the answer of a method that needs an ability, `None` where it
	/// is lacking and said so.
	pub async fn ability<T: Send>(
		&self,
		what: &str,
		is_supported: bool,
		ask: Reply<T>,
	) -> Result<Option<T>> {
		let answer = ask.await;
		if is_supported {
			return self.ok(what, answer).map(Some);
		}
		match answer {
			Ok(_) => bevybail!(
				"`{what}` works, though its product lacks what it needs"
			),
			Err(err) => {
				self.clean(what, &err)?;
				match err.is::<Unsupported>() {
					true => None.xok(),
					false => bevybail!(
						"`{what}` needs what its product lacks, and answered \
						 no `Unsupported` but: {err}"
					),
				}
			}
		}
	}

	/// Check 9: nothing `handle` says of itself holds its credential.
	pub fn hides_credential<T: Contract + core::fmt::Debug>(
		&self,
		handle: &T,
	) -> Result {
		let described = handle.provider().describe();
		for (said, text) in
			[("describe", described), ("Debug", format!("{handle:?}"))]
		{
			if self.mock.is_credential_in(&text) {
				bevybail!("the `{said}` of `{}` holds a credential", T::PREFIX);
			}
		}
		OK
	}

	/// A number no act has had.
	pub fn next_act(&self) -> usize {
		self.acts.fetch_add(1, Ordering::Relaxed)
	}

	/// The answer of a call that must succeed, `what` naming it where it does
	/// not.
	pub fn ok<T>(&self, what: &str, answer: Result<T>) -> Result<T> {
		match answer {
			Ok(answer) => answer.xok(),
			Err(err) => {
				self.clean(what, &err)?;
				bevybail!("`{what}` failed: {err}")
			}
		}
	}

	// ---- what the checks are made of ----

	/// Every item of a listing, and in how many pages.
	async fn read_all<T: Send>(
		&self,
		what: &str,
		ask: impl Fn(Option<PageCursor>) -> Reply<Paged<T>> + Send + Sync,
	) -> Result<(Vec<T>, usize)> {
		let mut items = Vec::new();
		let mut cursors = Vec::<PageCursor>::new();
		loop {
			let page = self.ok(what, ask(cursors.last().cloned()).await)?;
			items.extend(page.items);
			match page.next {
				None => return (items, cursors.len() + 1).xok(),
				Some(next) if cursors.contains(&next) => {
					bevybail!("`{what}` goes round: a page names one before it")
				}
				Some(next) => cursors.push(next),
			}
		}
	}

	/// Check 2.
	async fn lapsed_token<T: Send>(
		&self,
		what: &str,
		ask: &(impl Fn() -> Reply<T> + Send + Sync),
	) -> Result {
		let lapsed = MockRefusal::LapsedToken;
		let unauthorized = &[ApiFailureKind::Unauthorized];
		let tokens = self.tokens();
		let Some(once) = self.refused(lapsed, 1, ask).await? else {
			return OK;
		};
		match self.tokens() - tokens {
			// a pasted key, which nothing refreshes
			0 if tokens == 0 => {
				self.refusal(what, "a refused key", once, unauthorized)?;
				return OK;
			}
			// one refreshed a moment ago is asked with again, not refreshed
			0 | 1 => self.ok(what, once)?,
			count => bevybail!("`{what}` refreshed one token {count} times"),
		};
		if let Some(twice) = self.refused(lapsed, 2, ask).await? {
			self.refusal(what, "a second refusal", twice, unauthorized)?;
		}
		OK
	}

	/// Check 3.
	async fn throttled<T: Send>(
		&self,
		what: &str,
		ask: &(impl Fn() -> Reply<T> + Send + Sync),
	) -> Result {
		// 1. past the client's patience
		const HOUR: Duration = Duration::from_secs(60 * 60);
		let throttled = MockRefusal::Throttled { wait: HOUR };
		let asked = Timestamp::now();
		let Some(answer) = self.refused(throttled, 1, ask).await? else {
			return OK;
		};
		if answer.is_ok() {
			// the vendor says no time, so its client paces itself
			return OK;
		}
		let kinds = &[ApiFailureKind::Throttled];
		let failure =
			self.refusal(what, "an hour's throttle", answer, kinds)?;
		let waits = failure
			.retry_at
			.map(|at| at.millis() - asked.millis())
			.unwrap_or_default();
		// a vendor may round to a minute
		if waits < HOUR.as_millis() as i64 - 60_000 {
			bevybail!(
				"`{what}` was throttled for an hour, and its error says no \
				 such time"
			);
		}
		// 2. within it, a second given for one the vendor rounds away
		let throttled = MockRefusal::Throttled {
			wait: Duration::from_secs(2),
		};
		let asked = Timestamp::now();
		if let Some(answer) = self.refused(throttled, 1, ask).await? {
			self.ok(what, answer)?;
			if Timestamp::now().millis() - asked.millis() < 1_000 {
				bevybail!("`{what}` asked again before its vendor said to");
			}
		}
		OK
	}

	/// What `ask` answers where its next `times` requests are refused, `None`
	/// where the vendor never refuses so.
	async fn refused<T: Send>(
		&self,
		refusal: MockRefusal,
		times: usize,
		ask: &(impl Fn() -> Reply<T> + Send + Sync),
	) -> Result<Option<Result<T>>> {
		for _ in 0..times {
			self.mock.fail_next(MockFault::Refuse(refusal));
		}
		let answer = ask().await;
		let met = self.mock.settle_faults();
		match (met.never_given, met.met) {
			(true, _) => None.xok(),
			(false, 0) => bevybail!(
				"nothing was asked of the vendor, so {refusal:?} met no request"
			),
			_ => Some(answer).xok(),
		}
	}

	/// Do an act once for each request it makes, each made `ready` for, spoiling
	/// the reply to that one, and answer how many ended in
	/// [`OutcomeUnknown`](ApiFailureKind::OutcomeUnknown).
	///
	/// However it ends, an act that is said to be done was done once, one whose
	/// outcome is unknown at most once, and any other never.
	async fn spoil_each_reply<T: Send>(
		&self,
		what: &str,
		fault: MockFault,
		ready: &(impl Fn(usize) -> Reply + Send + Sync),
		ask: &(impl Fn(usize, CallToken) -> Reply<T> + Send + Sync),
		happened: &(impl Fn(usize) -> Reply<usize> + Send + Sync),
	) -> Result<usize> {
		/// More requests than any one act makes.
		const MOST: usize = 50;
		let mut unknown = 0;
		for passed in 0..MOST {
			let act = self.next_act();
			self.ok(what, ready(act).await)?;
			self.mock.fail_after(passed, fault);
			let answer = ask(act, CallToken::mint()).await;
			if self.mock.settle_faults().met == 0 {
				// it made no more requests than were let by
				self.ok(what, answer)?;
				return unknown.xok();
			}
			let count = happened(act).await?;
			let is_right = match &answer {
				Ok(_) => count == 1,
				Err(err) => {
					self.clean(what, err)?;
					match Self::failure(err).map(|failure| failure.kind) {
						Some(ApiFailureKind::OutcomeUnknown) => {
							unknown += 1;
							count <= 1
						}
						_ => count == 0,
					}
				}
			};
			if !is_right {
				let said = match answer {
					Ok(_) => "that it was done".to_string(),
					Err(err) => err.to_string(),
				};
				bevybail!(
					"`{what}` met {fault:?} at its request {}, happened \
					 {count} times and answered: {said}",
					passed + 1
				);
			}
		}
		bevybail!("`{what}` made {MOST} requests and was not done")
	}

	/// How many tokens the vendor has given.
	fn tokens(&self) -> usize {
		self.mock
			.calls()
			.iter()
			.filter(|call| call.action == "token")
			.count()
	}

	/// The failure `answer` is, which must be one of `kinds`.
	fn refusal<T>(
		&self,
		what: &str,
		met: &str,
		answer: Result<T>,
		kinds: &[ApiFailureKind],
	) -> Result<ApiFailure> {
		let Err(err) = answer else {
			bevybail!("`{what}` met {met} and answered as if it had not");
		};
		self.clean(what, &err)?;
		match Self::failure(&err) {
			Some(failure) if kinds.contains(&failure.kind) => failure.xok(),
			_ => bevybail!(
				"`{what}` met {met} and answered none of {kinds:?} but: {err}"
			),
		}
	}

	/// What an error means, a page that does not read being a reply that does
	/// not.
	fn failure(err: &BevyError) -> Option<ApiFailure> {
		match err.downcast_ref::<BrowserError>() {
			Some(BrowserError::SiteChanged { .. }) => {
				ApiFailure::new(ApiFailureKind::Invalid, err.to_string())
					.xsome()
			}
			Some(BrowserError::NeedsUser { .. }) => {
				ApiFailure::new(ApiFailureKind::Unauthorized, err.to_string())
					.xsome()
			}
			_ => err
				.downcast_ref::<ApiError>()
				.map(|err| err.failure.clone()),
		}
	}

	/// Check 9, of an error: nothing of the credential in it, nor of a reply
	/// that would not read. The error itself is never shown, since it leaks.
	fn clean(&self, what: &str, err: &BevyError) -> Result {
		for text in [err.to_string(), format!("{err:?}")] {
			if self.mock.is_credential_in(&text) {
				bevybail!("an error of `{what}` holds a credential");
			}
			if text.contains(MockTransport::MALFORMED) {
				bevybail!("an error of `{what}` quotes its vendor's reply");
			}
		}
		OK
	}
}
