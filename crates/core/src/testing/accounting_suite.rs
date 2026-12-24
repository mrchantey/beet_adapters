//! The suite of [`AccountingClient`].
use super::*;
use crate::prelude::*;
use beet::exports::futures_lite::StreamExt;
use beet::prelude::*;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

/// What a mock holds for the suite of [`AccountingClient`].
///
/// None of its invoices totals 5,000 or more, which the suite's own do.
#[derive(Clone)]
pub struct AccountingMockIds {
	/// What is owed to the business, over at least three pages of invoices.
	pub receivable: AccountingMockSide,
	/// What the business owes.
	pub payable: AccountingMockSide,
	/// Every payment of a receivable, at least one.
	pub payments: Vec<LedgerPaymentRef>,
	/// A bank account, which money reaches and leaves.
	pub bank: LedgerAccountId,
	/// What the business is paid in.
	pub currency: Currency,
	/// A day its books are closed on, `None` where the vendor closes none.
	pub closed: Option<Date>,
	/// How often the mock has emailed an invoice, which no method answers.
	pub emailed: Arc<dyn Fn(&InvoiceRef) -> usize + Send + Sync>,
}

/// What a mock holds in one [`InvoiceDirection`].
#[derive(Debug, Clone)]
pub struct AccountingMockSide {
	/// Every invoice there is, in any order: one open and one not, and one last
	/// changed two days or more before another.
	pub invoices: Vec<InvoiceRef>,
	/// Whom an invoice here is made out to, holding some of those above and not
	/// all.
	pub contact: ContactId,
	/// What a line here is booked to by account.
	pub account: LedgerAccountId,
	/// What a line here is booked to by item.
	pub item: LedgerItemId,
	/// A tax code of a rate above zero, for a line here.
	pub tax_code: TaxCodeId,
}

impl ContractSuite for AccountingClient {
	type MockIds = AccountingMockIds;

	fn run(handle: Self, mock: MockTransport, ids: Self::MockIds) -> Reply {
		Box::pin(async move {
			let suite = AccountingSuite {
				checks: ContractChecks::new(&mock),
				handle,
				ids,
			};
			for direction in AccountingSuite::DIRECTIONS {
				suite.invoices(direction).await?;
			}
			suite.listings().await?;
			suite.reads().await?;
			for direction in AccountingSuite::DIRECTIONS {
				suite.creates(direction).await?;
				suite.pays(direction).await?;
				suite.voids(direction).await?;
			}
			suite.abilities().await?;
			suite.checks.hides_credential(&suite.handle)
		})
	}
}

struct AccountingSuite {
	checks: ContractChecks,
	handle: AccountingClient,
	ids: AccountingMockIds,
}

impl AccountingSuite {
	const DIRECTIONS: [InvoiceDirection; 2] =
		[InvoiceDirection::Receivable, InvoiceDirection::Payable];

	/// The invoices of one direction are listed once and alone, and each filter
	/// answers what it says.
	async fn invoices(&self, direction: InvoiceDirection) -> Result {
		let Self { checks, handle, .. } = self;
		let side = self.side(direction);
		// 1. every one, once
		let ask = |page| handle.invoices(Self::filter(direction), page);
		let all = match direction {
			InvoiceDirection::Receivable => checks.pages("invoices", ask).await,
			InvoiceDirection::Payable => checks.listing("invoices", ask).await,
		}?;
		Self::is_whole(
			&format!("invoices of `{direction}`"),
			&side.invoices,
			all.iter().map(|invoice| invoice.invoice.clone()).collect(),
		)?;
		// 2. those owed
		let open = self
			.list(InvoiceFilter {
				open_only: true,
				..Self::filter(direction)
			})
			.await?;
		let is_open =
			|invoice: &&Invoice| invoice.status == InvoiceStatus::Open;
		let expected = all.iter().filter(is_open).count();
		if expected == 0 || expected == all.len() {
			bevybail!(
				"give the mock an invoice of `{direction}` open and one not"
			);
		}
		self.expect(
			"invoices",
			"`open_only` filter",
			open.len() == expected && open.iter().all(|open| is_open(&open)),
		)?;
		// 3. those of one contact
		let theirs = self
			.list(InvoiceFilter {
				contact: Some(side.contact.clone()),
				..Self::filter(direction)
			})
			.await?;
		let is_theirs = |invoice: &&Invoice| invoice.contact == side.contact;
		let expected = all.iter().filter(is_theirs).count();
		if expected == 0 || expected == all.len() {
			bevybail!(
				"give the contact of `{direction}` some of the mock's invoices"
			);
		}
		self.expect(
			"invoices",
			"`contact` filter",
			theirs.len() == expected
				&& theirs.iter().all(|theirs| is_theirs(&theirs)),
		)?;
		// 4. those changed since the last was, a vendor that filters by whole
		// days answering a day more
		let Some(newest) = all.iter().map(|invoice| invoice.updated).max()
		else {
			bevybail!("the mock holds no invoice of `{direction}`");
		};
		let since = self
			.list(InvoiceFilter {
				since: Some(newest),
				..Self::filter(direction)
			})
			.await?;
		let day_before = newest - Duration::from_secs(24 * 60 * 60);
		self.expect(
			"invoices",
			"`since` filter",
			since.len() < all.len()
				&& since.iter().any(|invoice| invoice.updated == newest)
				&& since.iter().all(|invoice| invoice.updated >= day_before),
		)?;
		// 5. by its number, and never one of the other direction
		let Some(numbered) = all.iter().find(|invoice| {
			invoice.number.is_some() && invoice.status == InvoiceStatus::Open
		}) else {
			bevybail!("give an open invoice of `{direction}` a number");
		};
		let number = numbered.number.clone().unwrap_or_default();
		let found = handle.find_invoice(direction, number.clone()).await;
		let found = checks.ok("find invoice", found)?;
		self.expect(
			"find invoice",
			"number",
			found.iter().any(|found| found.invoice == numbered.invoice)
				&& found.iter().all(|found| {
					found.number.as_ref() == Some(&number)
						&& found.invoice.direction == direction
				}),
		)?;
		let turned = InvoiceRef {
			direction: Self::other(direction),
			id: numbered.invoice.id.clone(),
		};
		let turned = checks.ok("invoice", handle.invoice(turned).await)?;
		// two families of ids may share one, so it need only be another
		self.expect(
			"invoice",
			"refusal of the wrong direction",
			turned.is_none_or(|turned| turned.number != numbered.number),
		)
	}

	/// Everything else the mock holds is listed.
	async fn listings(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
		} = self;
		// 1. payments, each applied to something
		let payments = self.payments(InvoiceDirection::Receivable).await?;
		Self::is_whole(
			"payments",
			&ids.payments,
			payments
				.iter()
				.map(|payment| payment.payment.clone())
				.collect(),
		)?;
		self.expect(
			"payments",
			"invoices",
			payments.iter().all(|payment| !payment.applied.is_empty()),
		)?;
		// 2. whom an invoice is made out to, by a piece of the name in the
		// other case
		for (role, contact) in [
			(LedgerRole::Customer, &ids.receivable.contact),
			(LedgerRole::Supplier, &ids.payable.contact),
		] {
			let all = checks
				.listing("contacts", |page| handle.contacts(role, None, page))
				.await?;
			let Some(name) = all
				.iter()
				.find(|listed| listed.id == *contact)
				.map(Self::name)
			else {
				bevybail!("`contacts` leaves out the {role:?} `{contact}`");
			};
			let piece = name.split(' ').next().unwrap_or(&name).to_lowercase();
			let named = checks
				.listing("contacts", |page| {
					handle.contacts(role, Some(piece.as_str().into()), page)
				})
				.await?;
			self.expect(
				"contacts",
				"`name` filter",
				named.iter().any(|named| named.id == *contact)
					&& named.iter().all(|named| {
						Self::name(named).to_lowercase().contains(&piece)
					}),
			)?;
		}
		// 3. what a line and a payment name
		let accounts = checks.ok("accounts", handle.accounts().await)?;
		for account in
			[&ids.bank, &ids.receivable.account, &ids.payable.account]
		{
			if !accounts.iter().any(|listed| listed.id == *account) {
				bevybail!("`accounts` leaves out `{account}`");
			}
		}
		let codes = checks.ok("tax codes", handle.tax_codes().await)?;
		let items = checks.listing("items", |page| handle.items(page)).await?;
		for side in [&ids.receivable, &ids.payable] {
			if !codes.iter().any(|code| code.id == side.tax_code) {
				bevybail!("`tax_codes` leaves out `{}`", side.tax_code);
			}
			if !items.iter().any(|item| item.id == side.item) {
				bevybail!("`items` leaves out `{}`", side.item);
			}
		}
		OK
	}

	/// Each read, met by every way a vendor refuses one.
	async fn reads(&self) -> Result {
		let Self { checks, handle, .. } = self;
		let direction = InvoiceDirection::Receivable;
		let Some(first) = self.side(direction).invoices.first() else {
			bevybail!("the mock holds no receivable");
		};
		let invoice = || handle.invoice(first.clone());
		checks
			.read("invoices", || {
				handle.invoices(Self::filter(direction), None)
			})
			.await?;
		checks.read("invoice", invoice).await?;
		checks.missing("invoice", invoice).await?;
		checks
			.read("payments", || {
				handle.payments(Self::payment_filter(direction), None)
			})
			.await?;
		checks
			.read("contacts", || {
				handle.contacts(LedgerRole::Customer, None, None)
			})
			.await?;
		checks.read("accounts", || handle.accounts()).await?;
		// a receivable as its customer sees it
		let pdf = || handle.invoice_pdf(first.clone());
		let printed = checks.ok("invoice pdf", pdf().await)?;
		self.expect(
			"invoice pdf",
			"pdf",
			printed.bytes().starts_with(b"%PDF"),
		)?;
		checks.read("invoice pdf", pdf).await?;
		checks.missing_parent("invoice pdf", pdf).await
	}

	/// An invoice is entered as asked, once for each token, whatever becomes of
	/// the reply.
	async fn creates(&self, direction: InvoiceDirection) -> Result {
		let Self {
			checks,
			handle,
			ids,
		} = self;
		let side = self.side(direction);
		// 1. its prices without tax, with it, and with none
		for price_tax in
			[PriceTax::Excluded, PriceTax::Included, PriceTax::Untaxed]
		{
			let is_supported = price_tax != PriceTax::Included
				|| handle.supports(AccountingAbility::TaxInclusivePrices);
			let asked = NewInvoice {
				price_tax,
				lines: vec![NewInvoiceLine {
					quantity: Decimal::parse("2")?,
					unit_price: UnitPrice {
						amount: Decimal::parse("12.5")?,
						currency: ids.currency,
					},
					tax_code: (price_tax != PriceTax::Untaxed)
						.then(|| side.tax_code.clone()),
					..self.line(direction, 0)
				}],
				..self.new_invoice(direction, 0, checks.next_act())
			};
			let created = checks
				.ability(
					"create invoice",
					is_supported,
					handle.create_invoice(asked.clone(), CallToken::mint()),
				)
				.await?;
			if let Some(created) = created {
				self.is_as_asked(&asked, &created).await?;
			}
		}
		// 2. booked to an account, and to an item
		for (booking, is_supported) in [
			(
				LineBooking::Account(side.account.clone()),
				handle.supports(AccountingAbility::AccountLines(direction)),
			),
			(LineBooking::Item(side.item.clone()), true),
		] {
			let asked = NewInvoice {
				lines: vec![NewInvoiceLine {
					booking,
					..self.line(direction, 25)
				}],
				..self.new_invoice(direction, 25, checks.next_act())
			};
			let created = checks
				.ability(
					"create invoice",
					is_supported,
					handle.create_invoice(asked.clone(), CallToken::mint()),
				)
				.await?;
			if let Some(created) = created {
				self.is_as_asked(&asked, &created).await?;
			}
		}
		// 3. never in a period that is closed
		if let Some(closed) = ids.closed {
			let refused = handle
				.create_invoice(
					NewInvoice {
						dated: closed,
						..self.new_invoice(direction, 25, checks.next_act())
					},
					CallToken::mint(),
				)
				.await;
			let is_said = refused.is_err_and(|err| {
				matches!(
					err.downcast_ref::<AccountingError>(),
					Some(AccountingError::PeriodLocked { until })
						if *until >= closed
				)
			});
			self.expect("create invoice", "`PeriodLocked`", is_said)?;
		}
		// 4. once
		let total = |act: usize| Self::LARGE + act as i128;
		checks
			.act(
				"create invoice",
				handle.supports(AccountingAbility::Keyed),
				|act, token| {
					handle.create_invoice(
						self.new_invoice(direction, total(act), act),
						token,
					)
				},
				|act| self.count(direction, total(act)),
			)
			.await
	}

	/// A payment lowers what is due and a removed one raises it again, each
	/// recorded once.
	async fn pays(&self, direction: InvoiceDirection) -> Result {
		let Self {
			checks,
			handle,
			ids,
		} = self;
		let invoice = self.create(direction, 5_000).await?;
		// 1. a part of it
		let part = checks.ok(
			"record payment",
			self.pay(&invoice, 1_200, CallToken::mint()).await,
		)?;
		let left = self.read(&invoice).await?;
		self.expect(
			"record payment",
			"amount due",
			left.amount_due == self.money(3_800)?
				&& left.status == InvoiceStatus::Open,
		)?;
		self.expect(
			"record payment",
			"day and invoice",
			part.paid == Self::day(20)?
				&& part.payment.direction == direction
				&& part.applied
					== vec![AppliedPayment {
						invoice: invoice.clone(),
						amount: self.money(1_200)?,
					}],
		)?;
		let listed = self.payments(direction).await?;
		self.expect("payments", "new payment", listed.contains(&part))?;
		let others = self.payments(Self::other(direction)).await?;
		self.expect("payments", "direction", !others.contains(&part))?;
		// 2. never in another currency, and it keeps its invoice
		let foreign = match ids.currency.as_str() {
			"USD" => "EUR",
			_ => "USD",
		};
		let refused = handle
			.record_payment(
				NewLedgerPayment {
					amount: Decimal::parse("10")?
						.to_money(Currency::parse(foreign)?)?,
					..self.new_payment(&invoice, 10)?
				},
				CallToken::mint(),
			)
			.await;
		self.expect(
			"record payment",
			"refusal of another currency",
			refused.is_err()
				&& self.read(&invoice).await?.amount_due == left.amount_due,
		)?;
		if handle.supports(AccountingAbility::Void(direction)) {
			let refused = handle.void_invoice(invoice.clone()).await;
			Self::has_payments("void invoice", refused)?;
		}
		if handle.supports(AccountingAbility::Delete) {
			let refused = handle.delete_invoice(invoice.clone()).await;
			Self::has_payments("delete invoice", refused)?;
		}
		// 3. the rest of it
		let rest = checks.ok(
			"record payment",
			self.pay(&invoice, 3_800, CallToken::mint()).await,
		)?;
		let paid = self.read(&invoice).await?;
		self.expect(
			"record payment",
			"`Paid`",
			paid.status == InvoiceStatus::Paid
				&& paid.amount_due == self.money(0)?,
		)?;
		// 4. taken back
		for payment in [&part, &rest] {
			let removed = handle.remove_payment(payment.payment.clone()).await;
			checks.ok("remove payment", removed)?;
		}
		let owed = self.read(&invoice).await?;
		self.expect(
			"remove payment",
			"amount due again",
			owed.status == InvoiceStatus::Open
				&& owed.amount_due == self.money(5_000)?,
		)?;
		let left = self.payments(direction).await?;
		self.expect(
			"remove payment",
			"absence from the list",
			!left.iter().any(|left| {
				left.payment == part.payment || left.payment == rest.payment
			}),
		)?;
		// 5. once
		let invoice = self.create(direction, Self::LARGE * 2).await?;
		checks
			.act(
				"record payment",
				handle.supports(AccountingAbility::Keyed),
				|act, token| self.pay(&invoice, act as i128 + 1, token),
				|act| self.count_payments(&invoice, act as i128 + 1),
			)
			.await
	}

	/// A void keeps the record and owes nothing.
	async fn voids(&self, direction: InvoiceDirection) -> Result {
		let invoice = self.create(direction, 5_000).await?;
		let voided = self
			.checks
			.ability(
				"void invoice",
				self.handle.supports(AccountingAbility::Void(direction)),
				self.handle.void_invoice(invoice.clone()),
			)
			.await?;
		if voided.is_some() {
			let voided = self.read(&invoice).await?;
			self.expect(
				"void invoice",
				"`Voided`",
				voided.status == InvoiceStatus::Voided,
			)?;
		}
		OK
	}

	/// What the product declares works, and what it lacks says so.
	async fn abilities(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
		} = self;
		let direction = InvoiceDirection::Receivable;
		// 1. removed whole
		let invoice = self.create(direction, 5_000).await?;
		let deleted = checks
			.ability(
				"delete invoice",
				handle.supports(AccountingAbility::Delete),
				handle.delete_invoice(invoice.clone()),
			)
			.await?;
		if deleted.is_some() {
			let left = handle.invoice(invoice).await;
			let is_gone = checks.ok("invoice", left)?.is_none();
			self.expect("delete invoice", "absence", is_gone)?;
		}
		// 2. emailed, once for each token
		let invoice = self.create(direction, 5_000).await?;
		let is_emailed = handle.supports(AccountingAbility::Email);
		checks
			.ability(
				"email invoice",
				is_emailed,
				handle.email_invoice(invoice, CallToken::mint()),
			)
			.await?;
		if !is_emailed {
			return OK;
		}
		// each act counted from how often it had been emailed before
		let invoice = self.create(direction, 5_000).await?;
		let emailed = || (ids.emailed)(&invoice);
		let before = Mutex::new(HashMap::<usize, usize>::default());
		let before_act = |act: usize| {
			*before
				.lock()
				.unwrap_or_else(PoisonError::into_inner)
				.entry(act)
				.or_insert_with(emailed)
		};
		checks
			.act(
				"email invoice",
				handle.supports(AccountingAbility::Keyed),
				|act, token| {
					before_act(act);
					handle.email_invoice(invoice.clone(), token)
				},
				|act| {
					let count = emailed() - before_act(act);
					Box::pin(async move { count.xok() })
				},
			)
			.await
	}

	// ---- what the checks are made of ----

	/// The total of the first invoice the suite counts by its total, past any
	/// other it makes.
	const LARGE: i128 = 900_000;

	fn side(&self, direction: InvoiceDirection) -> &AccountingMockSide {
		match direction {
			InvoiceDirection::Receivable => &self.ids.receivable,
			InvoiceDirection::Payable => &self.ids.payable,
		}
	}

	fn other(direction: InvoiceDirection) -> InvoiceDirection {
		match direction {
			InvoiceDirection::Receivable => InvoiceDirection::Payable,
			InvoiceDirection::Payable => InvoiceDirection::Receivable,
		}
	}

	/// Every invoice of `direction`.
	fn filter(direction: InvoiceDirection) -> InvoiceFilter {
		InvoiceFilter {
			direction,
			contact: None,
			open_only: false,
			since: None,
		}
	}

	fn payment_filter(direction: InvoiceDirection) -> LedgerPaymentFilter {
		LedgerPaymentFilter {
			direction,
			since: None,
		}
	}

	/// What a contact is called, however its product keeps it.
	fn name(contact: &Contact) -> String {
		let details = &contact.details;
		let parts = [
			&details.display_name,
			&details.company_name,
			&details.given_name,
			&details.family_name,
		];
		parts
			.into_iter()
			.flatten()
			.map(SmolStr::as_str)
			.collect::<Vec<_>>()
			.join(" ")
	}

	/// A day of July 2030, in no period a mock closes.
	fn day(day: u32) -> Result<Date> { Date::from_civil(2030, 7, day) }

	/// `whole` of the currency's own unit, ie dollars.
	fn money(&self, whole: i128) -> Result<Money> {
		Decimal::from_millionths(whole * 1_000_000).to_money(self.ids.currency)
	}

	/// One of `price`, booked whichever way the product takes.
	fn line(&self, direction: InvoiceDirection, price: i128) -> NewInvoiceLine {
		let side = self.side(direction);
		let by_account = AccountingAbility::AccountLines(direction);
		NewInvoiceLine {
			description: "Conformance".into(),
			quantity: Decimal::from_millionths(1_000_000),
			unit_price: UnitPrice {
				amount: Decimal::from_millionths(price * 1_000_000),
				currency: self.ids.currency,
			},
			booking: match self.handle.supports(by_account) {
				true => LineBooking::Account(side.account.clone()),
				false => LineBooking::Item(side.item.clone()),
			},
			tax_code: None,
		}
	}

	/// An untaxed invoice of one line, so `price` is its total. Numbered by its
	/// act where the vendor honors no token, as [`NewInvoice::number`] asks.
	fn new_invoice(
		&self,
		direction: InvoiceDirection,
		price: i128,
		act: usize,
	) -> NewInvoice {
		let is_keyed = self.handle.supports(AccountingAbility::Keyed);
		NewInvoice {
			direction,
			number: (!is_keyed).then(|| format!("CHECK-{act}").into()),
			contact: self.side(direction).contact.clone(),
			dated: Date::from_civil(2030, 7, 1).unwrap_or_default(),
			due: Date::from_civil(2030, 7, 15).unwrap_or_default(),
			price_tax: PriceTax::Untaxed,
			lines: vec![self.line(direction, price)],
		}
	}

	async fn create(
		&self,
		direction: InvoiceDirection,
		price: i128,
	) -> Result<InvoiceRef> {
		let created = self
			.handle
			.create_invoice(
				self.new_invoice(direction, price, self.checks.next_act()),
				CallToken::mint(),
			)
			.await;
		self.checks.ok("create invoice", created)?.invoice.xok()
	}

	fn new_payment(
		&self,
		invoice: &InvoiceRef,
		amount: i128,
	) -> Result<NewLedgerPayment> {
		NewLedgerPayment {
			invoice: invoice.clone(),
			amount: self.money(amount)?,
			paid: Self::day(20)?,
			account: self.ids.bank.clone(),
		}
		.xok()
	}

	/// Pay `amount` of `invoice`.
	fn pay(
		&self,
		invoice: &InvoiceRef,
		amount: i128,
		token: CallToken,
	) -> Reply<LedgerPayment> {
		match self.new_payment(invoice, amount) {
			Ok(payment) => self.handle.record_payment(payment, token),
			Err(err) => Box::pin(async move { Err(err) }),
		}
	}

	/// The invoice as it reads now, which must be there.
	async fn read(&self, invoice: &InvoiceRef) -> Result<Invoice> {
		let read = self.handle.invoice(invoice.clone()).await;
		match self.checks.ok("invoice", read)? {
			Some(read) => read.xok(),
			None => bevybail!("`invoice` finds no `{invoice}`"),
		}
	}

	async fn list(&self, filter: InvoiceFilter) -> Result<Vec<Invoice>> {
		self.checks
			.listing("invoices", |page| {
				self.handle.invoices(filter.clone(), page)
			})
			.await
	}

	async fn payments(
		&self,
		direction: InvoiceDirection,
	) -> Result<Vec<LedgerPayment>> {
		self.checks
			.listing("payments", |page| {
				self.handle.payments(Self::payment_filter(direction), page)
			})
			.await
	}

	/// How many invoices of its contact have this total.
	fn count(&self, direction: InvoiceDirection, total: i128) -> Reply<usize> {
		let handle = self.handle.clone();
		let total = self.money(total);
		let filter = InvoiceFilter {
			contact: Some(self.side(direction).contact.clone()),
			..Self::filter(direction)
		};
		Box::pin(async move {
			let total = total?;
			let mut invoices = Box::pin(Paged::stream(move |page| {
				handle.invoices(filter.clone(), page)
			}));
			let mut count = 0;
			while let Some(invoice) = invoices.next().await {
				if invoice?.total == total {
					count += 1;
				}
			}
			count.xok()
		})
	}

	/// How many payments of this amount `invoice` has.
	fn count_payments(
		&self,
		invoice: &InvoiceRef,
		amount: i128,
	) -> Reply<usize> {
		let handle = self.handle.clone();
		let (invoice, amount) = (invoice.clone(), self.money(amount));
		Box::pin(async move {
			let applied = AppliedPayment {
				amount: amount?,
				invoice,
			};
			let filter = Self::payment_filter(applied.invoice.direction);
			let mut payments = Box::pin(Paged::stream(move |page| {
				handle.payments(filter.clone(), page)
			}));
			let mut count = 0;
			while let Some(payment) = payments.next().await {
				if payment?.applied.contains(&applied) {
					count += 1;
				}
			}
			count.xok()
		})
	}

	/// `created` is what was asked for, its tax and total worked out, and reads
	/// back as it was answered.
	async fn is_as_asked(
		&self,
		asked: &NewInvoice,
		created: &Invoice,
	) -> Result {
		let what = "create invoice";
		let read = self.read(&created.invoice).await?;
		self.expect(what, "invoice as it then reads", read == *created)?;
		self.expect(
			what,
			"contact, days and number",
			read.invoice.direction == asked.direction
				&& read.contact == asked.contact
				&& read.dated == asked.dated
				&& read.due == Some(asked.due)
				&& (asked.number.is_none() || read.number == asked.number),
		)?;
		self.expect(
			what,
			"`Open` status",
			read.status == InvoiceStatus::Open && read.amount_due == read.total,
		)?;
		let is_same = |(read, asked): (&InvoiceLine, &NewInvoiceLine)| {
			read.description == asked.description
				&& read.quantity == asked.quantity
				&& read.unit_price == asked.unit_price
				&& read.booking.as_ref() == Some(&asked.booking)
				&& (asked.tax_code.is_none() || read.tax_code == asked.tax_code)
		};
		self.expect(
			what,
			"lines",
			read.lines.len() == asked.lines.len()
				&& read.lines.iter().zip(&asked.lines).all(is_same),
		)?;
		// what its lines come to, their tax being in it or on top of it
		let lines = asked
			.lines
			.iter()
			.map(|line| line.unit_price.times(line.quantity))
			.collect::<Result<Vec<_>>>()?
			.into_iter()
			.try_fold(self.money(0)?, Money::checked_add)?;
		let total = match asked.price_tax {
			PriceTax::Excluded => lines.checked_add(read.total_tax)?,
			PriceTax::Included | PriceTax::Untaxed => lines,
		};
		let is_taxed = read.total_tax != self.money(0)?;
		self.expect(
			what,
			"total and tax",
			read.price_tax == asked.price_tax
				&& read.total == total
				&& is_taxed == (asked.price_tax != PriceTax::Untaxed),
		)
	}

	/// `listed` is all of `held`, each once.
	fn is_whole<T: PartialEq>(
		what: &str,
		held: &[T],
		listed: Vec<T>,
	) -> Result {
		match listed.len() == held.len()
			&& held.iter().all(|held| listed.contains(held))
		{
			true => OK,
			false => bevybail!(
				"`{what}` listed {} of the {} its mock holds, or others",
				listed.len(),
				held.len()
			),
		}
	}

	/// `answer` is refused for the invoice's payments.
	fn has_payments(what: &str, answer: Result) -> Result {
		match answer {
			Err(err)
				if err.downcast_ref::<AccountingError>()
					== Some(&AccountingError::HasPayments) =>
			{
				OK
			}
			_ => bevybail!(
				"`{what}` of an invoice with a payment answered no \
				 `HasPayments`"
			),
		}
	}

	fn expect(&self, what: &str, field: &str, holds: bool) -> Result {
		match holds {
			true => OK,
			false => bevybail!("`{what}` did not give its {field}"),
		}
	}
}

#[cfg(test)]
pub(super) mod test {
	use super::*;
	use beet::exports::bytes::Bytes;
	use serde_json::json;
	use std::sync::MutexGuard;

	// ---- the adapter ----

	/// An account of a vendor that keeps an office.
	#[derive(Debug, Clone, Component, Reflect)]
	#[reflect(Component)]
	#[component(on_insert = VendorAccount::on_insert::<OfficeAccount>)]
	pub struct OfficeAccount {
		name: SmolStr,
	}

	impl OfficeAccount {
		pub fn base() -> Result<Url> {
			Url::parse("https://office.example.com/v1")
		}
	}

	impl VendorAccountProvider for OfficeAccount {
		fn vendor(&self) -> &'static str { "office" }
		fn name(&self) -> &SmolStr { &self.name }
		fn secret(&self) -> &SmolStr { &self.name }
		fn sign_in(&self, _secrets: &SecretStore) -> Result<VendorSignIn> {
			VendorSignIn::Key(KeyPlacement::Bearer).xok()
		}
		fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
			ApiClient::new("office", Self::base()?, auth, StatusReader).xok()
		}
		fn identity(&self, _: ApiClient) -> Reply<VendorAccountIdentity> {
			Box::pin(async { VendorAccountIdentity::default().xok() })
		}
	}

	/// A vendor that says what the contracts do in their own words, each call a
	/// `POST` of its arguments.
	#[derive(Clone)]
	pub struct OfficeApi(pub ApiClient);

	impl OfficeApi {
		pub fn call<T: 'static + Send + DeserializeOwned>(
			&self,
			action: &'static str,
			arguments: serde_json::Value,
			resend: Resend,
		) -> Reply<T> {
			let api = self.0.clone();
			Box::pin(async move {
				let request =
					Request::post(action).with_json_body(&arguments)?;
				api.send(action, request, resend).await?.json()
			})
		}

		/// As [`Self::call`], `None` where there is none.
		pub fn find<T: 'static + Send + DeserializeOwned>(
			&self,
			action: &'static str,
			arguments: serde_json::Value,
		) -> Reply<Option<T>> {
			let found = self.call(action, arguments, Resend::Safe);
			Box::pin(async move {
				match found.await {
					Err(err)
						if err.downcast_ref::<ApiError>().is_some_and(
							|err| err.failure.kind == ApiFailureKind::NotFound,
						) =>
					{
						None.xok()
					}
					found => found,
				}
			})
		}
	}

	/// An adapter's mistake a suite must find.
	#[derive(Debug, Default, Clone, Copy, PartialEq, Reflect)]
	#[reflect(Default)]
	pub enum OfficeFlaw {
		#[default]
		Absent,
		/// An act is sent again whenever its reply is lost, so happens twice.
		Resends,
		/// What narrows a listing is not told to the vendor.
		ForgetsFilters,
		/// What the product cannot store is left out and nobody told.
		Drops,
	}

	impl OfficeFlaw {
		/// How an act is sent, the vendor honoring no key.
		pub fn resend(self) -> Resend {
			match self {
				Self::Resends => Resend::Safe,
				_ => Resend::Once {
					look: "look in the office",
				},
			}
		}
	}

	/// Its books, which take a sale by item alone, void one and no bill, and
	/// email nobody. Its vendor allows one request a minute, which holds over
	/// no mock.
	#[derive(Debug, Clone, Component, Reflect)]
	#[reflect(Component)]
	#[component(on_insert = ProductMount::on_insert::<OfficeBooks>)]
	struct OfficeBooks {
		#[entities]
		account: Entity,
		#[reflect(default)]
		flaw: OfficeFlaw,
		#[reflect(default)]
		verbs: Vec<SmolStr>,
	}

	impl ProductTag for OfficeBooks {
		const ID: &'static str = "office_books";
		fn source(&self) -> ProductSource {
			ProductSource::Account(self.account)
		}
		fn verbs(&self) -> &[SmolStr] { &self.verbs }
		fn scopes() -> Vec<ScopeNeed> { Vec::new() }
		fn land(&self, mount: &mut ProductMount) -> Result {
			let api = mount.api(
				OfficeAccount::base()?,
				Audience::Account,
				StatusReader,
			)?;
			let api = mount.paced(api, Pace {
				at_once: 1,
				per_minute: 1,
				..Pace::UNLIMITED
			})?;
			mount.contract(AccountingClient::new(OfficeLedger {
				api: OfficeApi(api),
				flaw: self.flaw,
			}))
		}
	}

	#[derive(Clone)]
	struct OfficeLedger {
		api: OfficeApi,
		flaw: OfficeFlaw,
	}

	impl OfficeLedger {
		/// Refuse an invoice with a payment, then do `action` to it.
		fn take_back(
			&self,
			action: &'static str,
			invoice: InvoiceRef,
		) -> Reply {
			let this = self.clone();
			Box::pin(async move {
				let held =
					this.invoice(invoice.clone()).await?.ok_or_else(|| {
						bevyhow!("there is no invoice `{invoice}`")
					})?;
				if held.amount_due != held.total {
					return Err(AccountingError::HasPayments.into());
				}
				this.api.call(action, json!(invoice), Resend::Safe).await
			})
		}
	}

	impl ProductProvider for OfficeLedger {
		fn id(&self) -> &'static str { "office_books" }
		fn describe(&self) -> String { "office books".into() }
	}

	impl AccountingProvider for OfficeLedger {
		fn lacks(&self, ability: AccountingAbility) -> Option<&'static str> {
			match ability {
				AccountingAbility::Void(InvoiceDirection::Payable) => {
					Some("a bill is only deleted")
				}
				AccountingAbility::AccountLines(
					InvoiceDirection::Receivable,
				) => Some("a sale names an item"),
				AccountingAbility::Email => Some("it emails nobody"),
				AccountingAbility::TaxInclusivePrices => {
					Some("its prices leave tax out")
				}
				AccountingAbility::Keyed => Some("no key is documented"),
				_ => None,
			}
		}
		fn invoices(
			&self,
			mut filter: InvoiceFilter,
			page: Option<PageCursor>,
		) -> Reply<Paged<Invoice>> {
			if self.flaw == OfficeFlaw::ForgetsFilters {
				filter.open_only = false;
			}
			self.api
				.call("invoices", json!([filter, page]), Resend::Safe)
		}
		fn invoice(&self, invoice: InvoiceRef) -> Reply<Option<Invoice>> {
			self.api.find("invoice", json!(invoice))
		}
		fn find_invoice(
			&self,
			direction: InvoiceDirection,
			number: SmolStr,
		) -> Reply<Vec<Invoice>> {
			self.api.call(
				"find-invoice",
				json!([direction, number]),
				Resend::Safe,
			)
		}
		fn create_invoice(
			&self,
			invoice: NewInvoice,
			_: CallToken,
		) -> Reply<Invoice> {
			self.api
				.call("create-invoice", json!(invoice), self.flaw.resend())
		}
		fn invoice_pdf(&self, invoice: InvoiceRef) -> Reply<MediaBytes> {
			let printed = self.api.call::<String>(
				"print-invoice",
				json!(invoice),
				Resend::Safe,
			);
			Box::pin(async move {
				MediaBytes::new(MediaType::Pdf, printed.await?.into_bytes())
					.xok()
			})
		}
		fn payments(
			&self,
			filter: LedgerPaymentFilter,
			page: Option<PageCursor>,
		) -> Reply<Paged<LedgerPayment>> {
			self.api
				.call("payments", json!([filter, page]), Resend::Safe)
		}
		fn payment(
			&self,
			payment: LedgerPaymentRef,
		) -> Reply<Option<LedgerPayment>> {
			self.api.find("payment", json!(payment))
		}
		fn record_payment(
			&self,
			payment: NewLedgerPayment,
			_: CallToken,
		) -> Reply<LedgerPayment> {
			self.api
				.call("record-payment", json!(payment), self.flaw.resend())
		}
		fn remove_payment(&self, payment: LedgerPaymentRef) -> Reply {
			self.api
				.call("remove-payment", json!(payment), Resend::Safe)
		}
		fn contacts(
			&self,
			role: LedgerRole,
			name: Option<SmolStr>,
			_: Option<PageCursor>,
		) -> Reply<Paged<Contact>> {
			self.api.call("contacts", json!([role, name]), Resend::Safe)
		}
		fn accounts(&self) -> Reply<Vec<LedgerAccount>> {
			self.api.call("accounts", json!(null), Resend::Safe)
		}
		fn tax_codes(&self) -> Reply<Vec<TaxCode>> {
			self.api.call("tax-codes", json!(null), Resend::Safe)
		}
		fn items(&self, _: Option<PageCursor>) -> Reply<Paged<LedgerItem>> {
			self.api.call("items", json!(null), Resend::Safe)
		}
		fn void_invoice(&self, invoice: InvoiceRef) -> Reply {
			self.take_back("void-invoice", invoice)
		}
		fn delete_invoice(&self, invoice: InvoiceRef) -> Reply {
			self.take_back("delete-invoice", invoice)
		}
	}

	// ---- its mock ----

	/// The replies every part of the office gives alike.
	pub struct OfficeReplies;

	impl OfficeReplies {
		/// How many a page holds.
		const PAGE: usize = 3;

		/// The page of `items` that `cursor` names, by how many came before.
		pub fn page<T: Clone>(
			items: Vec<T>,
			cursor: Option<PageCursor>,
		) -> Paged<T> {
			let start = cursor
				.and_then(|cursor| cursor.as_str().parse::<usize>().ok())
				.unwrap_or_default();
			let end = start + Self::PAGE;
			Paged {
				next: (items.len() > end)
					.then(|| PageCursor::new(end.to_string())),
				items: items.into_iter().skip(start).take(Self::PAGE).collect(),
			}
		}

		pub fn refuse(refusal: MockRefusal) -> Option<Response> {
			match refusal {
				MockRefusal::LapsedToken => StatusCode::UNAUTHORIZED,
				MockRefusal::RefusedScope | MockRefusal::Forbidden => {
					StatusCode::FORBIDDEN
				}
				MockRefusal::NotFound => StatusCode::NOT_FOUND,
				MockRefusal::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
				MockRefusal::Throttled { wait } => {
					return Response::from_status(
						StatusCode::TOO_MANY_REQUESTS,
					)
					.with_header("retry-after", &wait.as_secs().to_string())
					.xsome();
				}
				// neither is in its documentation
				MockRefusal::CursorExpired | MockRefusal::QuotaSpent => {
					return None;
				}
			}
			.xmap(Response::from_status)
			.xsome()
		}
	}

	#[derive(Clone)]
	struct LedgerMock(Arc<Mutex<LedgerState>>);

	struct LedgerState {
		invoices: Vec<Invoice>,
		payments: Vec<LedgerPayment>,
		/// How many of either there have ever been.
		made: usize,
	}

	impl LedgerState {
		fn currency() -> Currency { Currency::parse("USD").unwrap() }

		fn id(&mut self) -> String {
			self.made += 1;
			self.made.to_string()
		}

		/// Enter `new`, a tenth of a taxed line being its tax.
		fn enter(&mut self, new: NewInvoice) -> Result<Invoice> {
			let currency = Self::currency();
			let mut total = Money::from_minor_units(0, currency);
			let mut total_tax = total;
			for line in &new.lines {
				let amount = line.unit_price.times(line.quantity)?;
				total = total.checked_add(amount)?;
				if new.price_tax != PriceTax::Untaxed {
					total_tax =
						total_tax.checked_add(Money::from_minor_units(
							amount.minor_units() / 10,
							currency,
						))?;
				}
			}
			let total = total.checked_add(total_tax)?;
			let invoice = Invoice {
				invoice: InvoiceRef {
					direction: new.direction,
					id: InvoiceId::parse(&self.id())?,
				},
				number: new.number,
				contact_name: new.contact.as_str().into(),
				contact: new.contact,
				status: InvoiceStatus::Open,
				dated: new.dated,
				due: Some(new.due),
				price_tax: new.price_tax,
				lines: new
					.lines
					.into_iter()
					.map(|line| InvoiceLine {
						description: line.description,
						quantity: line.quantity,
						unit_price: line.unit_price,
						booking: Some(line.booking),
						tax_code: line.tax_code,
					})
					.collect(),
				total_tax,
				total,
				amount_due: total,
				updated: Timestamp::now(),
			};
			self.invoices.push(invoice.clone());
			invoice.xok()
		}

		/// Work out again what `invoice` is owed.
		fn settle(&mut self, invoice: &InvoiceRef) -> Result {
			let paid = self
				.payments
				.iter()
				.flat_map(|payment| &payment.applied)
				.filter(|applied| applied.invoice == *invoice)
				.map(|applied| applied.amount)
				.collect::<Vec<_>>();
			let held = self
				.invoices
				.iter_mut()
				.find(|held| held.invoice == *invoice)
				.ok_or_else(|| bevyhow!("no such invoice"))?;
			held.amount_due =
				paid.into_iter().try_fold(held.total, Money::checked_sub)?;
			held.status = match held.amount_due.minor_units() {
				0 => InvoiceStatus::Paid,
				_ => InvoiceStatus::Open,
			};
			OK
		}

		fn contacts() -> Vec<(LedgerRole, Contact)> {
			let contact = |role, id: &str, name: &str| {
				(role, Contact {
					id: ContactId::parse(id).unwrap(),
					details: ContactDetails {
						display_name: Some(name.into()),
						..default()
					},
					archived: false,
					updated: None,
				})
			};
			vec![
				contact(LedgerRole::Customer, "wren", "Wren Hill"),
				contact(LedgerRole::Customer, "robin", "Robin Dale"),
				contact(LedgerRole::Supplier, "paper", "Paper Mill"),
				contact(LedgerRole::Supplier, "ink", "Ink Well"),
			]
		}

		fn answer(&mut self, action: &str, body: &[u8]) -> Result<Response> {
			match action {
				"invoices" => {
					let (filter, page) = serde_json::from_slice::<(
						InvoiceFilter,
						Option<PageCursor>,
					)>(body)?;
					let held =
						self.invoices
							.iter()
							.filter(|held| {
								held.invoice.direction == filter.direction
									&& filter
										.contact
										.as_ref()
										.is_none_or(|who| held.contact == *who)
									&& filter.since.is_none_or(|since| {
										held.updated >= since
									}) && (!filter.open_only
									|| held.status == InvoiceStatus::Open)
							})
							.cloned()
							.collect();
					Response::with_json(&OfficeReplies::page(held, page))
				}
				"invoice" | "print-invoice" => {
					let asked = serde_json::from_slice::<InvoiceRef>(body)?;
					match self
						.invoices
						.iter()
						.find(|held| held.invoice == asked)
					{
						None => Response::not_found().xok(),
						Some(_) if action == "print-invoice" => {
							Response::with_json(&"%PDF-1.4")
						}
						Some(held) => Response::with_json(held),
					}
				}
				"find-invoice" => {
					let (direction, number) = serde_json::from_slice::<(
						InvoiceDirection,
						SmolStr,
					)>(body)?;
					let held = self
						.invoices
						.iter()
						.filter(|held| {
							held.invoice.direction == direction
								&& held.number.as_ref() == Some(&number)
						})
						.collect::<Vec<_>>();
					Response::with_json(&held)
				}
				"create-invoice" => Response::with_json(
					&self.enter(serde_json::from_slice(body)?)?,
				),
				"void-invoice" | "delete-invoice" => {
					let asked = serde_json::from_slice::<InvoiceRef>(body)?;
					match action {
						"delete-invoice" => {
							self.invoices.retain(|held| held.invoice != asked);
						}
						_ => self
							.invoices
							.iter_mut()
							.filter(|held| held.invoice == asked)
							.for_each(|held| {
								held.status = InvoiceStatus::Voided;
							}),
					}
					Response::with_json(&())
				}
				"payments" => {
					let (filter, page) = serde_json::from_slice::<(
						LedgerPaymentFilter,
						Option<PageCursor>,
					)>(body)?;
					let held = self
						.payments
						.iter()
						.filter(|held| {
							held.payment.direction == filter.direction
						})
						.cloned()
						.collect();
					Response::with_json(&OfficeReplies::page(held, page))
				}
				"payment" => {
					let asked =
						serde_json::from_slice::<LedgerPaymentRef>(body)?;
					match self
						.payments
						.iter()
						.find(|held| held.payment == asked)
					{
						Some(held) => Response::with_json(held),
						None => Response::not_found().xok(),
					}
				}
				"record-payment" => {
					let new = serde_json::from_slice::<NewLedgerPayment>(body)?;
					if new.amount.currency() != Self::currency() {
						return Response::from_status(StatusCode::BAD_REQUEST)
							.xok();
					}
					let payment = LedgerPayment {
						payment: LedgerPaymentRef {
							direction: new.invoice.direction,
							id: LedgerPaymentId::parse(&self.id())?,
						},
						paid: new.paid,
						applied: vec![AppliedPayment {
							invoice: new.invoice.clone(),
							amount: new.amount,
						}],
					};
					self.payments.push(payment.clone());
					self.settle(&new.invoice)?;
					Response::with_json(&payment)
				}
				"remove-payment" => {
					let asked =
						serde_json::from_slice::<LedgerPaymentRef>(body)?;
					let removed = self
						.payments
						.extract_if(.., |held| held.payment == asked)
						.flat_map(|held| held.applied)
						.collect::<Vec<_>>();
					for applied in removed {
						self.settle(&applied.invoice)?;
					}
					Response::with_json(&())
				}
				"contacts" => {
					let (role, name) = serde_json::from_slice::<(
						LedgerRole,
						Option<SmolStr>,
					)>(body)?;
					let name = name.unwrap_or_default().to_lowercase();
					let held = Self::contacts()
						.into_iter()
						.filter(|(held, contact)| {
							*held == role
								&& contact
									.details
									.display_name
									.as_ref()
									.is_some_and(|held| {
										held.to_lowercase().contains(&name)
									})
						})
						.map(|(_, contact)| contact)
						.collect();
					Response::with_json(&Paged::whole(held))
				}
				"accounts" => {
					let account = |id: &str, class| LedgerAccount {
						id: LedgerAccountId::parse(id).unwrap(),
						name: id.into(),
						class,
						active: true,
					};
					Response::with_json(&[
						account("sales", AccountClass::Income),
						account("costs", AccountClass::Expense),
						account("bank", AccountClass::Asset),
					])
				}
				"tax-codes" => Response::with_json(&[TaxCode {
					id: TaxCodeId::parse("tenth")?,
					name: "A tenth".into(),
				}]),
				"items" => {
					Response::with_json(&Paged::whole(vec![LedgerItem {
						id: LedgerItemId::parse("hour")?,
						name: "An hour".into(),
					}]))
				}
				_ => Response::not_found().xok(),
			}
		}
	}

	impl Default for LedgerMock {
		fn default() -> Self {
			let mut state = LedgerState {
				invoices: default(),
				payments: default(),
				made: 0,
			};
			let sides = [
				(InvoiceDirection::Receivable, ["wren", "robin"], 7),
				(InvoiceDirection::Payable, ["paper", "ink"], 2),
			];
			for (direction, contacts, count) in sides {
				for index in 0..count {
					let entered = state
						.enter(NewInvoice {
							direction,
							number: Some(format!("{direction}-{index}").into()),
							contact: ContactId::parse(contacts[index % 2])
								.unwrap(),
							dated: Date::from_civil(2026, 1, 1).unwrap(),
							due: Date::from_civil(2026, 2, 1).unwrap(),
							price_tax: PriceTax::Untaxed,
							lines: vec![NewInvoiceLine {
								description: "Work".into(),
								quantity: Decimal::parse("1").unwrap(),
								unit_price: UnitPrice {
									amount: Decimal::parse("40").unwrap(),
									currency: LedgerState::currency(),
								},
								booking: LineBooking::Item(
									LedgerItemId::parse("hour").unwrap(),
								),
								tax_code: None,
							}],
						})
						.unwrap();
					// each a day older than the last, the first one paid
					let days = Duration::from_secs(index as u64 * 86_400);
					let held = state.invoices.last_mut().unwrap();
					held.updated = held.updated - days;
					if index == 0 {
						let paid = json!(NewLedgerPayment {
							invoice: entered.invoice,
							amount: entered.total,
							paid: Date::from_civil(2026, 1, 9).unwrap(),
							account: LedgerAccountId::parse("bank").unwrap(),
						});
						state
							.answer(
								"record-payment",
								paid.to_string().as_bytes(),
							)
							.unwrap();
					}
				}
			}
			Self(Arc::new(Mutex::new(state)))
		}
	}

	impl LedgerMock {
		fn state(&self) -> MutexGuard<'_, LedgerState> {
			self.0.lock().unwrap_or_else(PoisonError::into_inner)
		}

		fn ids(&self) -> AccountingMockIds {
			let state = self.state();
			let side =
				|direction, contact: &str, account: &str| AccountingMockSide {
					invoices: state
						.invoices
						.iter()
						.map(|held| held.invoice.clone())
						.filter(|held| held.direction == direction)
						.collect(),
					contact: ContactId::parse(contact).unwrap(),
					account: LedgerAccountId::parse(account).unwrap(),
					item: LedgerItemId::parse("hour").unwrap(),
					tax_code: TaxCodeId::parse("tenth").unwrap(),
				};
			AccountingMockIds {
				receivable: side(InvoiceDirection::Receivable, "wren", "sales"),
				payable: side(InvoiceDirection::Payable, "paper", "costs"),
				payments: state
					.payments
					.iter()
					.map(|held| held.payment.clone())
					.filter(|held| {
						held.direction == InvoiceDirection::Receivable
					})
					.collect(),
				bank: LedgerAccountId::parse("bank").unwrap(),
				currency: LedgerState::currency(),
				closed: None,
				emailed: Arc::new(|_| 0),
			}
		}
	}

	impl VendorMock for LedgerMock {
		fn install(&self, app: &mut App) {
			app.register_type::<OfficeAccount>()
				.register_type::<OfficeBooks>();
		}
		fn answer(
			&self,
			request: Request,
		) -> SendBoxedFuture<Result<Response>> {
			let this = self.clone();
			Box::pin(async move {
				let (parts, body) = request.into_parts();
				let body: Bytes = body.into_bytes().await?;
				let action = parts.path().last().cloned().unwrap_or_default();
				this.state().answer(&action, &body)
			})
		}
		fn refuse(
			&self,
			_: &Request,
			refusal: MockRefusal,
		) -> Option<Response> {
			OfficeReplies::refuse(refusal)
		}
		fn happen(&self, _: MockEvent) {}
	}

	// ---- its suite ----

	async fn run(flaw: OfficeFlaw) -> Result {
		let mock = LedgerMock::default();
		let ids = mock.ids();
		let scene = format!(
			r#"
<OfficeAccount bx:ref="office" name="office"/>
<OfficeBooks account=$entity:office flaw={flaw:?} verbs=["accounting"]/>
"#
		);
		MockTransport::new(mock)
			.run(&scene, move |scene| async move {
				let books = scene.handle::<AccountingClient>().await?;
				AccountingClient::run(books, scene.mock.clone(), ids).await
			})
			.await
	}

	async fn found(flaw: OfficeFlaw) -> String {
		run(flaw).await.unwrap_err().to_string()
	}

	/// Books that lack much of what may be lacked, and honor no key.
	#[beet::test(timeout_ms = 30_000)]
	async fn conforms() { run(OfficeFlaw::Absent).await.unwrap(); }

	/// One that enters an invoice again when its reply is lost is found out.
	#[beet::test(timeout_ms = 30_000)]
	async fn finds_an_act_done_twice() {
		found(OfficeFlaw::Resends)
			.await
			.xpect_contains("happened 2 times");
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn finds_a_filter_forgotten() {
		found(OfficeFlaw::ForgetsFilters)
			.await
			.xpect_contains("`open_only` filter");
	}
}
