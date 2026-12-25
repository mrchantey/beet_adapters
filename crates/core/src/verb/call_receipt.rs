//! [`CallReceipts`]: an act asked twice under one token happens once.
use crate::prelude::*;
// the facade's prelude names the table element
use beet::net::prelude::Table;
use beet::prelude::*;

/// One act asked for by token, a row of the package's tables, keyed by its
/// product, account, tenant, act and token.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TypePath)]
pub struct CallReceipt {
	/// The row's key, never in its body.
	#[serde(skip)]
	key: SmolStr,
	pub token: SmolStr,
	pub act: SmolStr,
	/// A digest of the arguments.
	pub arguments: SmolStr,
	pub asked: Timestamp,
	/// When it is let go of, its token then naming a new act.
	pub lapses: Timestamp,
	pub outcome: CallOutcome,
}

/// What came of an act.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CallOutcome {
	/// Sent, or about to be.
	Asked,
	/// The ids of what was made.
	Done(Vec<SmolStr>),
	/// `OutcomeUnknown`, or part of it done, answered again as it was.
	Unsettled { error: Value },
}

/// The receipts of one product and account, over the package's
/// [`PackageTableStore`].
#[derive(Clone)]
pub struct CallReceipts {
	store: ReceiptStore,
	product: SmolStr,
	account: SmolStr,
	tenant: Option<TenantRef>,
	/// What every act by it is on.
	subject: Option<SmolStr>,
	kept: Duration,
}

impl CallReceipts {
	/// How long a receipt is kept unless its product
	/// [says](ProductTag::KEPT), after which its token names a new act.
	pub const KEPT: Duration = Duration::from_secs(30 * 24 * 60 * 60);

	/// Receipts in `store`.
	pub fn new(
		store: TableStore,
		product: impl Into<SmolStr>,
		account: impl Into<SmolStr>,
	) -> Self {
		Self {
			store: ReceiptStore::Held(store),
			product: product.into(),
			account: account.into(),
			tenant: None,
			subject: None,
			kept: Self::KEPT,
		}
	}

	/// Receipts in the tables of the package `tag` belongs to, found as each
	/// act is asked for, so a tag lands whichever of it and the store came
	/// first.
	pub fn nearest(
		tag: AsyncEntity,
		product: impl Into<SmolStr>,
		account: impl Into<SmolStr>,
	) -> Self {
		Self {
			store: ReceiptStore::Nearest(tag),
			product: product.into(),
			account: account.into(),
			tenant: None,
			subject: None,
			kept: Self::KEPT,
		}
	}

	/// The receipts of the acts on one thing, ie a payment, whose
	/// [`made`](Self::made) answers what all of them made.
	pub fn about(&self, subject: impl Into<SmolStr>) -> Self {
		Self {
			subject: Some(subject.into()),
			..self.clone()
		}
	}

	/// Keep each receipt for `kept` at the most.
	pub fn with_kept(mut self, kept: Duration) -> Self {
		self.kept = kept;
		self
	}

	/// Keep the acts in one tenant apart from another's.
	pub fn with_tenant(mut self, tenant: TenantRef) -> Self {
		self.tenant = Some(tenant);
		self
	}

	/// The tables the receipts are kept in.
	///
	/// # Errors
	/// Errors where the package declares no [`PackageTableStore`].
	pub async fn store(&self) -> Result<TableStore> {
		match &self.store {
			ReceiptStore::Held(store) => store.clone().xok(),
			ReceiptStore::Nearest(tag) => {
				tag.with_state::<PackageTableStoreQuery, _>(|entity, query| {
					query.get(entity)
				})
				.await?
			}
		}
	}

	/// Run `call` unless `token` already names this act, whose answer is then
	/// given again: `ids` says what was made, and `again` reads it.
	///
	/// A minted token is nobody's to ask again with, so it keeps no receipt.
	///
	/// # Errors
	/// Errors as `call` does, and
	/// - where the token is a caller's and there is no [`PackageTableStore`]
	/// - with a `409` where the token was given for other arguments
	/// - with [`ApiFailureKind::OutcomeUnknown`] where the first call never
	///   finished
	pub fn once<T: 'static + Send>(
		receipts: Option<&CallReceipts>,
		act: &'static str,
		token: CallToken,
		arguments: impl Serialize,
		call: impl 'static + Send + FnOnce(CallToken) -> Reply<T>,
		ids: fn(&T) -> Vec<SmolStr>,
		again: impl 'static + Send + FnOnce(Vec<SmolStr>) -> Reply<T>,
	) -> Reply<T> {
		if token.is_minted() {
			return call(token);
		}
		let receipts = receipts.cloned();
		let digest = CallToken::derive(&arguments);
		Box::pin(async move {
			// 1. claim the token, before anything is sent
			let receipts = receipts.ok_or_else(|| Self::no_store(act, ""))?;
			let table = receipts
				.store()
				.await
				.map_err(|err| Self::no_store(act, err))?
				.table::<CallReceipt>();
			let asked = Timestamp::now();
			let receipt = CallReceipt {
				key: receipts.key(act, &token).await?,
				token: token.as_str().into(),
				act: act.into(),
				arguments: digest?.as_str().into(),
				asked,
				lapses: KeptRows::lapses(asked, receipts.kept),
				outcome: CallOutcome::Asked,
			};
			let claimed = match receipt.claim(&table).await? {
				ReceiptClaim::Won(claimed) => claimed,
				ReceiptClaim::Held(held) => {
					return again(receipts.answer(&receipt, held)?).await;
				}
			};
			// 2. act
			let answer = call(token).await;
			// 3. keep what came of it, a failure to being no reason to say the
			// act failed: its receipt then reads as never finished
			let outcome = match &answer {
				Ok(made) => Some(CallOutcome::Done(ids(made))),
				Err(err) => CallOutcome::of_error(err),
			};
			if let Err(err) = receipt.settle(&table, claimed, outcome).await {
				warn!("the receipt of `{act}` was not settled: {err}");
			}
			answer
		})
	}

	/// The ids of what `act` has made [about](Self::about) one thing, as far
	/// back as a receipt is kept.
	///
	/// # Errors
	/// Errors where the package declares no [`PackageTableStore`].
	pub async fn made(&self, act: &str) -> Result<Vec<SmolStr>> {
		let about = self.prefix(act).await?;
		self.store()
			.await
			.map_err(|err| Self::no_store(act, err))?
			.table::<CallReceipt>()
			// `0` being the character after `/`
			.scan_all(
				Scan::default()
					.from(format!("{about}/"))
					.before(format!("{about}0")),
			)
			.await?
			.into_iter()
			.filter(|receipt| !receipt.has_lapsed())
			.flat_map(|receipt| match receipt.outcome {
				CallOutcome::Done(ids) => ids,
				_ => Vec::new(),
			})
			.collect::<Vec<_>>()
			.xok()
	}

	fn no_store(act: &str, cause: impl core::fmt::Display) -> BevyError {
		bevyhow!(
			"`{act}` was asked for by token, whose receipt is kept in the \
			 package's tables, and it has none: declare a \
			 `PackageTableStore`, or leave out the token. {cause}"
		)
	}

	/// The key of the act `token` names, hashed since a caller's token may
	/// hold what a key cannot.
	async fn key(&self, act: &str, token: &CallToken) -> Result<SmolStr> {
		format!(
			"{}/{}",
			self.prefix(act).await?,
			CallToken::derive(&token.as_str())?.as_str()
		)
		.xmap(SmolStr::from)
		.xok()
	}

	/// What the key of every `act` about its subject begins with.
	async fn prefix(&self, act: &str) -> Result<SmolStr> {
		let tenant = match &self.tenant {
			Some(tenant) => Some(tenant.get().await?.id),
			None => None,
		};
		CallToken::derive(&(
			&self.product,
			&self.account,
			tenant,
			act,
			&self.subject,
		))?
		.as_str()
		.xmap(SmolStr::new)
		.xok()
	}

	/// What `held` says of the act `asked` asks for again: the ids it made.
	fn answer(
		&self,
		asked: &CallReceipt,
		held: CallReceipt,
	) -> Result<Vec<SmolStr>> {
		let CallReceipt {
			token,
			act,
			arguments,
			asked: first_asked,
			outcome,
			..
		} = held;
		if arguments != asked.arguments {
			return Err(HttpError::new(
				StatusCode::CONFLICT,
				format!(
					"the token `{token}` was already given to `{act}` with \
					 other arguments: a new act needs a new token"
				),
			)
			.into());
		}
		let unsettled = match outcome {
			CallOutcome::Done(ids) => return Ok(ids),
			CallOutcome::Asked => UnsettledCall {
				message: format!(
					"asked for at {} and never seen to finish, so it may have \
					 happened: look before asking under another token",
					first_asked.format_iso8601_secs()
				),
				..default()
			},
			CallOutcome::Unsettled { error } => error.into_serde()?,
		};
		Err(unsettled.into_error(&self.product, &act))
	}
}

/// Where receipts are kept.
#[derive(Clone)]
enum ReceiptStore {
	Held(TableStore),
	/// The package tables of this tag.
	Nearest(AsyncEntity),
}

/// What came of claiming a token.
enum ReceiptClaim {
	/// The row is ours, at this version.
	Won(Cid),
	/// Somebody asked before.
	Held(CallReceipt),
}

impl CallReceipt {
	/// Whether an act that ended in `err` may have been done all the same.
	pub(crate) fn is_unsettled_by(err: &BevyError) -> bool {
		CallOutcome::of_error(err).is_some()
	}

	/// Write this row where there is none, in one step.
	async fn claim(&self, table: &Table<Self>) -> Result<ReceiptClaim> {
		// a row removed or replaced between the two looks is looked at again
		for _ in 0..3 {
			let expected = match table.get_with_cid(self.key()).await? {
				Some((held, _)) if !held.has_lapsed() => {
					return ReceiptClaim::Held(held).xok();
				}
				Some((_, cid)) => Precondition::Matches(cid),
				None => Precondition::Absent,
			};
			match table.put_if(self.clone(), expected).await {
				Ok(cid) => return ReceiptClaim::Won(cid).xok(),
				Err(err) if TableError::is_conflict(&err) => {}
				Err(err) => return Err(err),
			}
		}
		bevybail!(
			"`{}` is being asked for by several callers under one token",
			self.act
		)
	}

	/// Keep `outcome`, or forget the act where nothing happened.
	async fn settle(
		&self,
		table: &Table<Self>,
		claimed: Cid,
		outcome: Option<CallOutcome>,
	) -> Result {
		let expected = Precondition::Matches(claimed);
		match outcome {
			Some(outcome) => {
				let settled = Self {
					outcome,
					..self.clone()
				};
				table.put_if(settled, expected).await?;
				OK
			}
			None => table.remove_if(self.key(), expected).await,
		}
	}
}

impl LapsingRow for CallReceipt {
	fn lapses(&self) -> Option<Timestamp> { Some(self.lapses) }
	#[cfg(any(test, feature = "testing"))]
	fn set_lapses(&mut self, lapses: Timestamp) { self.lapses = lapses; }
}

/// The adapters' own bookkeeping, no collection of the package's.
impl TableStoreRow for CallReceipt {
	fn table_name() -> SmolStr { "call_receipt".into() }
	fn key(&self) -> TableKey { self.key.clone().into() }
	fn from_row(key: &TableKey, row: Row) -> Result<Self> {
		Self {
			key: key.as_str().into(),
			..row.into_serde()?
		}
		.xok()
	}
}

impl CallOutcome {
	/// What is kept of an act that ended in `err`, `None` where it proves that
	/// nothing happened, as every refusal does.
	fn of_error(err: &BevyError) -> Option<Self> {
		let unsettled = if let Some(err) = err.downcast_ref::<ApiError>() {
			// an `Unavailable` of a keyed call may be a lost reply
			match err.failure.kind {
				ApiFailureKind::OutcomeUnknown
				| ApiFailureKind::Unavailable => UnsettledCall {
					status: err.failure.status,
					code: err.failure.code.clone(),
					message: err.failure.message.clone(),
				},
				_ => return None,
			}
		} else if Self::is_refusal(err) {
			return None;
		} else {
			// words alone say nothing of when it failed, and an answer that
			// does not read is of an act that was done
			UnsettledCall::new(err.to_string())
		};
		Self::Unsettled {
			error: Value::from_serde(unsettled).unwrap_or_default(),
		}
		.xsome()
	}

	/// Whether `err` is a contract's own word that an act was not done.
	fn is_refusal(err: &BevyError) -> bool {
		if let Some(err) = err.downcast_ref::<SharedTablesError>() {
			return !matches!(err, SharedTablesError::PartlyWritten { .. });
		}
		if let Some(err) = err.downcast_ref::<VendorThreadError>() {
			return !matches!(err, VendorThreadError::PartlySent { .. });
		}
		err.is::<Unsupported>()
			// what stops a page being worked before anything is pressed, one
			// that follows being `SitePages::unknown`
			|| err.is::<BrowserError>()
			|| err.is::<VendorAccountError>()
			|| err.is::<AccountingError>()
			|| err.is::<BookingError>()
			|| err.is::<CalendarError>()
			|| err.is::<CommerceError>()
			|| err.is::<ContactError>()
			|| err.is::<FileDriveError>()
			|| err.is::<MailError>()
			|| err.is::<NewsletterError>()
			|| err.is::<SocialRefused>()
			|| err.is::<StaffError>()
			|| err.is::<TaskError>()
	}
}

/// The parts of an [`ApiError`] a receipt keeps, never a body.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
struct UnsettledCall {
	status: u16,
	code: SmolStr,
	message: String,
}

impl UnsettledCall {
	fn new(message: impl Into<String>) -> Self {
		Self {
			message: message.into(),
			..default()
		}
	}

	fn into_error(self, product: &str, act: &str) -> BevyError {
		ApiError {
			product: product.into(),
			action: act.into(),
			failure: ApiFailure {
				kind: ApiFailureKind::OutcomeUnknown,
				status: self.status,
				code: self.code,
				message: self.message,
				field: None,
				retry_at: None,
			},
		}
		.into()
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use std::sync::Arc;
	use std::sync::atomic::AtomicUsize;
	use std::sync::atomic::Ordering;

	/// An act that counts how often it happened.
	#[derive(Default, Clone)]
	struct Counted(Arc<AtomicUsize>);

	impl Counted {
		/// Ask for the act, `fails` saying how the vendor answers.
		fn ask(
			&self,
			receipts: Option<&CallReceipts>,
			token: CallToken,
			arguments: &str,
			fails: Option<ApiFailureKind>,
		) -> Reply<SmolStr> {
			let calls = self.0.clone();
			CallReceipts::once(
				receipts,
				"tasks/create",
				token,
				arguments,
				move |_| {
					Box::pin(async move {
						let count = calls.fetch_add(1, Ordering::SeqCst);
						match fails {
							None => SmolStr::new(format!("task-{count}")).xok(),
							Some(kind) => Err(failure(kind)),
						}
					})
				},
				|id| vec![id.clone()],
				|ids| Box::pin(async move { ids[0].clone().xok() }),
			)
		}
		fn happened(&self) -> usize { self.0.load(Ordering::SeqCst) }
	}

	fn failure(kind: ApiFailureKind) -> BevyError {
		ApiError {
			product: "trello".into(),
			action: "create".into(),
			failure: ApiFailure {
				kind,
				status: 0,
				code: default(),
				message: "no reply".into(),
				field: None,
				retry_at: None,
			},
		}
		.into()
	}

	fn receipts(store: &TableStore, account: &str) -> CallReceipts {
		CallReceipts::new(store.clone(), "trello", account)
	}

	fn store() -> TableStore { TableStore::new(InMemoryTableStore::new()) }

	fn kind(err: BevyError) -> ApiFailureKind {
		err.downcast_ref::<ApiError>().unwrap().failure.kind
	}

	#[beet::test]
	async fn one_token_happens_once() {
		let store = store();
		let work = receipts(&store, "work");
		let act = Counted::default();
		let token = || CallToken::new("july rent");
		let first = act.ask(Some(&work), token(), "a", None).await.unwrap();
		act.ask(Some(&work), token(), "a", None)
			.await
			.unwrap()
			.xpect_eq(first);
		act.happened().xpect_eq(1);
		// other arguments are another act, so the token is refused
		act.ask(Some(&work), token(), "b", None)
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("other arguments");
		act.happened().xpect_eq(1);
		// another account's token is its own
		act.ask(Some(&receipts(&store, "home")), token(), "a", None)
			.await
			.unwrap();
		act.happened().xpect_eq(2);
	}

	#[beet::test]
	async fn a_lost_reply_is_never_sent_again() {
		let work = receipts(&store(), "work");
		let act = Counted::default();
		let token = || CallToken::new("july rent");
		let lost = Some(ApiFailureKind::OutcomeUnknown);
		act.ask(Some(&work), token(), "a", lost).await.unwrap_err();
		act.ask(Some(&work), token(), "a", None)
			.await
			.unwrap_err()
			.xmap(kind)
			.xpect_eq(ApiFailureKind::OutcomeUnknown);
		act.happened().xpect_eq(1);
	}

	/// A caller gone between the claim and the answer leaves the act unknown.
	#[beet::test]
	async fn a_call_never_finished_is_unknown() {
		let work = receipts(&store(), "work");
		let token = || CallToken::new("july rent");
		let stopped = CallReceipts::once(
			Some(&work),
			"tasks/create",
			token(),
			"a",
			|_| -> Reply<SmolStr> { Box::pin(core::future::pending()) },
			|id| vec![id.clone()],
			|ids| Box::pin(async move { ids[0].clone().xok() }),
		);
		let waited = async {
			time_ext::sleep(Duration::from_millis(50)).await;
			SmolStr::new("stopped").xok()
		};
		beet::exports::futures_lite::future::or(stopped, waited)
			.await
			.unwrap();
		let act = Counted::default();
		act.ask(Some(&work), token(), "a", None)
			.await
			.unwrap_err()
			.xmap(kind)
			.xpect_eq(ApiFailureKind::OutcomeUnknown);
		act.happened().xpect_eq(0);
	}

	#[beet::test]
	async fn a_refusal_may_be_asked_again() {
		let work = receipts(&store(), "work");
		let act = Counted::default();
		let token = || CallToken::new("july rent");
		let refused = Some(ApiFailureKind::Throttled);
		act.ask(Some(&work), token(), "a", refused)
			.await
			.unwrap_err();
		act.ask(Some(&work), token(), "a", None).await.unwrap();
		act.happened().xpect_eq(2);
	}

	/// An answer that does not read is of an act that was done, and a contract's
	/// own error of one that was not.
	#[beet::test]
	fn only_a_refusal_proves_nothing_happened() {
		let unread = serde_json::from_str::<u32>("{}").unwrap_err();
		CallOutcome::of_error(&unread.into()).is_some().xpect_true();
		CallOutcome::of_error(&bevyhow!("no"))
			.is_some()
			.xpect_true();
		CallOutcome::of_error(&AccountingError::HasPayments.into())
			.is_none()
			.xpect_true();
	}

	/// Nor does a send that went in part, whose token would send that part again.
	#[beet::test]
	fn a_part_that_went_is_kept() {
		let sent = vec![VendorPostId::parse("1").unwrap()];
		let refused = BevyError::from(VendorThreadError::ReplyPeriodOver);
		CallOutcome::of_error(&refused).xpect_none();
		CallOutcome::of_error(
			&VendorThreadError::partly_sent(sent, &refused).into(),
		)
		.xpect_some();
	}

	#[beet::test]
	async fn a_token_needs_a_store() {
		let act = Counted::default();
		act.ask(None, CallToken::new("july rent"), "a", None)
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("PackageTableStore");
		act.happened().xpect_eq(0);
		// a minted one keeps no receipt, so needs none
		act.ask(None, CallToken::mint(), "a", None).await.unwrap();
		act.happened().xpect_eq(1);
	}

	/// What was made about one thing is told apart from all else.
	#[beet::test]
	async fn tells_what_was_made() {
		let work = receipts(&store(), "work");
		let act = Counted::default();
		let ask = |about: &str, token: &str, fails| {
			act.ask(Some(&work.about(about)), CallToken::new(token), "a", fails)
		};
		let first = ask("list-1", "a", None).await.unwrap();
		let second = ask("list-1", "b", None).await.unwrap();
		ask("list-2", "a", None).await.unwrap();
		let lost = Some(ApiFailureKind::OutcomeUnknown);
		ask("list-1", "c", lost).await.unwrap_err();
		let mut made = work.about("list-1").made("tasks/create").await.unwrap();
		made.sort();
		made.xpect_eq(vec![first, second]);
		work.made("tasks/create").await.unwrap().xpect_empty();
	}

	/// Kept as long as its product says, and then cleared though nobody asks.
	#[beet::test]
	async fn a_receipt_lapses() {
		const HOUR: Duration = Duration::from_secs(60 * 60);
		let store = store();
		let table = store.table::<CallReceipt>();
		let work = receipts(&store, "work").with_kept(HOUR * 48);
		let act = Counted::default();
		let ask = || act.ask(Some(&work), CallToken::new("rent"), "a", None);
		ask().await.unwrap();
		KeptRows::clear(&store).await.unwrap();
		let mut receipt = table.get_all().await.unwrap().remove(0);
		(receipt.lapses > receipt.asked + HOUR * 46).xpect_true();
		(receipt.lapses < receipt.asked + HOUR * 48).xpect_true();
		// its time over, whether or not it was cleared by then
		receipt.lapses = Timestamp::now();
		table.put(receipt).await.unwrap();
		ask().await.unwrap();
		act.happened().xpect_eq(2);
		KeptRows::pass_time(&store, HOUR * 46).await.unwrap();
		table.get_all().await.unwrap().len().xpect_eq(1);
		KeptRows::pass_time(&store, HOUR * 2).await.unwrap();
		table.get_all().await.unwrap().xpect_empty();
	}
}
