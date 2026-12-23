//! [`AccountingProvider`] and [`AccountingClient`].
use super::accounting_verbs::describe_invoice;
use crate::prelude::*;
use beet::prelude::*;

/// The books of one business. Records money and never moves it.
pub trait AccountingProvider: ProductProvider {
	/// What was tried for an ability the product has not got.
	fn lacks(&self, ability: AccountingAbility) -> Option<&'static str>;

	fn invoices(
		&self,
		filter: InvoiceFilter,
		page: Option<PageCursor>,
	) -> Reply<Paged<Invoice>>;
	fn invoice(&self, invoice: InvoiceRef) -> Reply<Option<Invoice>>;
	/// By the number people quote, which finds what a lost reply left behind.
	fn find_invoice(
		&self,
		direction: InvoiceDirection,
		number: SmolStr,
	) -> Reply<Vec<Invoice>>;
	/// Enter an invoice, owed from the moment this answers. Tells nobody.
	fn create_invoice(
		&self,
		invoice: NewInvoice,
		token: CallToken,
	) -> Reply<Invoice>;
	/// A receivable as the customer sees it.
	fn invoice_pdf(&self, invoice: InvoiceRef) -> Reply<MediaBytes>;
	fn payments(
		&self,
		filter: LedgerPaymentFilter,
		page: Option<PageCursor>,
	) -> Reply<Paged<LedgerPayment>>;
	/// One payment, `None` once removed. Called only by
	/// [`AccountingClient::record_payment`], to answer a token asked again.
	fn payment(
		&self,
		payment: LedgerPaymentRef,
	) -> Reply<Option<LedgerPayment>>;
	/// Record that money already moved. Charges and pays nobody.
	fn record_payment(
		&self,
		payment: NewLedgerPayment,
		token: CallToken,
	) -> Reply<LedgerPayment>;
	/// The invoice is owed again. Refunds nobody.
	fn remove_payment(&self, payment: LedgerPaymentRef) -> Reply;
	/// Those of one side whose name contains `name`, under the same ids as the
	/// product's [`ContactBook`].
	fn contacts(
		&self,
		role: LedgerRole,
		name: Option<SmolStr>,
		page: Option<PageCursor>,
	) -> Reply<Paged<Contact>>;
	fn accounts(&self) -> Reply<Vec<LedgerAccount>>;
	fn tax_codes(&self) -> Reply<Vec<TaxCode>>;
	fn items(&self, page: Option<PageCursor>) -> Reply<Paged<LedgerItem>>;

	// by ability

	/// Email a receivable to its own customer. Needs
	/// [`AccountingAbility::Email`].
	fn email_invoice(&self, invoice: InvoiceRef, token: CallToken) -> Reply {
		let _ = (invoice, token);
		Unsupported::reply(self, AccountingAbility::Email)
	}
	/// Cancel an unpaid invoice, its number and record kept. Needs
	/// [`AccountingAbility::Void`] in its direction.
	fn void_invoice(&self, invoice: InvoiceRef) -> Reply {
		Unsupported::reply(self, AccountingAbility::Void(invoice.direction))
	}
	/// Remove an unpaid invoice, record included. Needs
	/// [`AccountingAbility::Delete`].
	fn delete_invoice(&self, invoice: InvoiceRef) -> Reply {
		let _ = invoice;
		Unsupported::reply(self, AccountingAbility::Delete)
	}
}

#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Reflect,
)]
pub enum AccountingAbility {
	Void(InvoiceDirection),
	Delete,
	Email,
	/// A [`LineBooking::Account`] in this direction.
	AccountLines(InvoiceDirection),
	/// [`PriceTax::Included`].
	TaxInclusivePrices,
	/// The vendor itself honors the token of an act.
	Keyed,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum AccountingError {
	/// The books are closed up to this day.
	#[error("the books are closed up to {until}")]
	PeriodLocked { until: Date },
	/// Remove them first.
	#[error("the invoice has payments, which must be removed first")]
	HasPayments,
	/// Some lines name accounts and others items. Refused by the handle.
	#[error("every line of an invoice names an account, or every one an item")]
	MixedBooking,
	/// A payable has no pdf and is emailed to nobody. Refused by the handle.
	#[error("only an invoice owed to the business has a pdf or is emailed")]
	ReceivableOnly,
}

contract_handle! {
	/// The books of the business it was landed by.
	pub struct AccountingClient(AccountingProvider, AccountingAbility);
	fn invoices(filter: InvoiceFilter, page: Option<PageCursor>) -> Paged<Invoice>;
	fn invoice(invoice: InvoiceRef) -> Option<Invoice>;
	fn find_invoice(direction: InvoiceDirection, number: SmolStr) -> Vec<Invoice>;
	fn payments(filter: LedgerPaymentFilter, page: Option<PageCursor>) -> Paged<LedgerPayment>;
	fn remove_payment(payment: LedgerPaymentRef) -> ();
	fn contacts(role: LedgerRole, name: Option<SmolStr>, page: Option<PageCursor>) -> Paged<Contact>;
	fn accounts() -> Vec<LedgerAccount>;
	fn tax_codes() -> Vec<TaxCode>;
	fn items(page: Option<PageCursor>) -> Paged<LedgerItem>;
	fn delete_invoice(invoice: InvoiceRef) -> (), needs Delete;
}

impl AccountingClient {
	/// [`AccountingProvider::create_invoice`], once for each token.
	///
	/// # Errors
	/// Errors before anything is sent for an invoice the books could not hold:
	/// no lines, lines booked two ways or in two currencies, or a taxed line
	/// with no tax code.
	pub fn create_invoice(
		&self,
		invoice: NewInvoice,
		token: CallToken,
	) -> Reply<Invoice> {
		if let Err(err) = self.check_invoice(&invoice) {
			return Box::pin(async move { Err(err) });
		}
		let direction = invoice.direction;
		let provider = self.provider.clone();
		let reader = self.provider.clone();
		CallReceipts::once(
			self.receipts.as_ref(),
			"accounting/create-invoice",
			token,
			invoice.clone(),
			move |token| provider.create_invoice(invoice, token),
			|invoice| vec![invoice.invoice.id.as_str().into()],
			move |ids| {
				Box::pin(async move {
					let id = InvoiceId::parse(Self::receipt_id(&ids)?)?;
					let invoice = InvoiceRef { direction, id };
					reader.invoice(invoice.clone()).await?.ok_or_else(|| {
						bevyhow!(
							"invoice `{invoice}` was created and is now gone"
						)
					})
				})
			},
		)
	}

	/// [`AccountingProvider::invoice_pdf`], of a receivable alone.
	pub fn invoice_pdf(&self, invoice: InvoiceRef) -> Reply<MediaBytes> {
		match invoice.direction {
			InvoiceDirection::Receivable => self.provider.invoice_pdf(invoice),
			InvoiceDirection::Payable => {
				Box::pin(async { Err(AccountingError::ReceivableOnly.into()) })
			}
		}
	}

	/// [`AccountingProvider::record_payment`], once for each token.
	pub fn record_payment(
		&self,
		payment: NewLedgerPayment,
		token: CallToken,
	) -> Reply<LedgerPayment> {
		let direction = payment.invoice.direction;
		let provider = self.provider.clone();
		let reader = self.provider.clone();
		CallReceipts::once(
			self.receipts.as_ref(),
			"accounting/record-payment",
			token,
			payment.clone(),
			move |token| provider.record_payment(payment, token),
			|payment| vec![payment.payment.id.as_str().into()],
			move |ids| {
				Box::pin(async move {
					let id = LedgerPaymentId::parse(Self::receipt_id(&ids)?)?;
					let payment = LedgerPaymentRef { direction, id };
					reader.payment(payment.clone()).await?.ok_or_else(|| {
						bevyhow!(
							"payment `{payment}` was recorded and is now gone"
						)
					})
				})
			},
		)
	}

	/// [`AccountingProvider::email_invoice`], once for each token and of a
	/// receivable alone.
	pub fn email_invoice(
		&self,
		invoice: InvoiceRef,
		token: CallToken,
	) -> Reply {
		if invoice.direction == InvoiceDirection::Payable {
			return Box::pin(async {
				Err(AccountingError::ReceivableOnly.into())
			});
		}
		if let Err(err) = self.require(AccountingAbility::Email) {
			return Box::pin(async move { Err(err.into()) });
		}
		let provider = self.provider.clone();
		CallReceipts::once(
			self.receipts.as_ref(),
			"accounting/email-invoice",
			token,
			invoice.clone(),
			move |token| provider.email_invoice(invoice, token),
			|_| Vec::new(),
			|_| Box::pin(async { OK }),
		)
	}

	/// [`AccountingProvider::void_invoice`], where the product voids one of
	/// this direction.
	pub fn void_invoice(&self, invoice: InvoiceRef) -> Reply {
		match self.require(AccountingAbility::Void(invoice.direction)) {
			Ok(()) => self.provider.void_invoice(invoice),
			Err(err) => Box::pin(async move { Err(err.into()) }),
		}
	}

	/// Refuse what the books could not hold, or this product cannot say.
	fn check_invoice(&self, invoice: &NewInvoice) -> Result {
		let Some(first) = invoice.lines.first() else {
			bevybail!("an invoice needs at least one line");
		};
		let by_account = first.booking.is_account();
		for line in &invoice.lines {
			if line.booking.is_account() != by_account {
				return Err(AccountingError::MixedBooking.into());
			}
			if line.unit_price.currency != first.unit_price.currency {
				bevybail!("every line of an invoice is in one currency");
			}
			if line.tax_code.is_none() && invoice.price_tax != PriceTax::Untaxed
			{
				bevybail!(
					"the line `{}` needs a tax code, unless the whole invoice \
					 is untaxed",
					line.description
				);
			}
		}
		if by_account {
			self.require(AccountingAbility::AccountLines(invoice.direction))?;
		}
		if invoice.price_tax == PriceTax::Included {
			self.require(AccountingAbility::TaxInclusivePrices)?;
		}
		OK
	}

	/// The one id a receipt of these acts holds.
	fn receipt_id(ids: &[SmolStr]) -> Result<&str> {
		ids.first()
			.map(SmolStr::as_str)
			.ok_or_else(|| bevyhow!("the receipt holds no id"))
	}
}

impl Contract for AccountingClient {
	const PREFIX: &'static str = "accounting";

	fn verbs() -> Vec<Verb> {
		vec![
			Verb::read::<AccountingInvoices>("accounting/invoices/:direction"),
			Verb::read::<AccountingInvoice>("accounting/invoice/:invoice"),
			Verb::read::<AccountingFindInvoice>(
				"accounting/find-invoice/:direction",
			),
			Verb::read::<AccountingInvoicePdf>(
				"accounting/invoice-pdf/:invoice",
			),
			Verb::read::<AccountingPayments>("accounting/payments/:direction"),
			Verb::read::<AccountingContacts>("accounting/contacts/:role"),
			Verb::read::<AccountingAccounts>("accounting/accounts"),
			Verb::read::<AccountingTaxCodes>("accounting/tax-codes"),
			Verb::read::<AccountingItems>("accounting/items"),
			Verb::write::<AccountingCreateInvoice>("accounting/create-invoice"),
			Verb::write::<AccountingRecordPayment>("accounting/record-payment"),
			Verb::write::<AccountingRemovePayment>(
				"accounting/remove-payment/:payment",
			),
			Verb::shared::<AccountingEmailInvoice>(
				"accounting/email-invoice/:invoice",
			)
			.shows(describe_invoice),
			Verb::shared::<AccountingVoidInvoice>(
				"accounting/void-invoice/:invoice",
			)
			.and(VerbLabel::Permanent)
			.shows(describe_invoice),
			Verb::shared::<AccountingDeleteInvoice>(
				"accounting/delete-invoice/:invoice",
			)
			.and(VerbLabel::Permanent)
			.shows(describe_invoice),
		]
	}
	fn provider(&self) -> &dyn ProductProvider { &*self.provider }
	fn with_receipts(mut self, receipts: CallReceipts) -> Self {
		self.receipts = Some(receipts);
		self
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Books that answer nothing, and lack every ability but account lines.
	struct EmptyBooks;

	impl EmptyBooks {
		fn nothing<T: 'static>() -> Reply<T> {
			Box::pin(async { bevybail!("the vendor was asked") })
		}
	}

	impl ProductProvider for EmptyBooks {
		fn id(&self) -> &'static str { "test" }
		fn describe(&self) -> String { "test".into() }
	}

	impl AccountingProvider for EmptyBooks {
		fn lacks(&self, ability: AccountingAbility) -> Option<&'static str> {
			match ability {
				AccountingAbility::AccountLines(_) => None,
				_ => Some("nothing"),
			}
		}
		fn invoices(
			&self,
			_: InvoiceFilter,
			_: Option<PageCursor>,
		) -> Reply<Paged<Invoice>> {
			Self::nothing()
		}
		fn invoice(&self, _: InvoiceRef) -> Reply<Option<Invoice>> {
			Self::nothing()
		}
		fn find_invoice(
			&self,
			_: InvoiceDirection,
			_: SmolStr,
		) -> Reply<Vec<Invoice>> {
			Self::nothing()
		}
		fn create_invoice(
			&self,
			_: NewInvoice,
			_: CallToken,
		) -> Reply<Invoice> {
			Self::nothing()
		}
		fn invoice_pdf(&self, _: InvoiceRef) -> Reply<MediaBytes> {
			Self::nothing()
		}
		fn payments(
			&self,
			_: LedgerPaymentFilter,
			_: Option<PageCursor>,
		) -> Reply<Paged<LedgerPayment>> {
			Self::nothing()
		}
		fn payment(&self, _: LedgerPaymentRef) -> Reply<Option<LedgerPayment>> {
			Self::nothing()
		}
		fn record_payment(
			&self,
			_: NewLedgerPayment,
			_: CallToken,
		) -> Reply<LedgerPayment> {
			Self::nothing()
		}
		fn remove_payment(&self, _: LedgerPaymentRef) -> Reply {
			Self::nothing()
		}
		fn contacts(
			&self,
			_: LedgerRole,
			_: Option<SmolStr>,
			_: Option<PageCursor>,
		) -> Reply<Paged<Contact>> {
			Self::nothing()
		}
		fn accounts(&self) -> Reply<Vec<LedgerAccount>> { Self::nothing() }
		fn tax_codes(&self) -> Reply<Vec<TaxCode>> { Self::nothing() }
		fn items(&self, _: Option<PageCursor>) -> Reply<Paged<LedgerItem>> {
			Self::nothing()
		}
	}

	fn line(booking: LineBooking) -> NewInvoiceLine {
		NewInvoiceLine {
			description: "Tuning".into(),
			quantity: Decimal::parse("1").unwrap(),
			unit_price: UnitPrice {
				amount: Decimal::parse("90").unwrap(),
				currency: Currency::parse("AUD").unwrap(),
			},
			booking,
			tax_code: None,
		}
	}

	fn invoice(price_tax: PriceTax, lines: Vec<NewInvoiceLine>) -> NewInvoice {
		NewInvoice {
			direction: InvoiceDirection::Receivable,
			number: None,
			contact: ContactId::parse("42").unwrap(),
			dated: Date::from_civil(2026, 7, 1).unwrap(),
			due: Date::from_civil(2026, 7, 15).unwrap(),
			price_tax,
			lines,
		}
	}

	fn payable() -> InvoiceRef { InvoiceRef::parse("payable:1f0c").unwrap() }

	#[beet::test]
	async fn refuses_lines_booked_two_ways() {
		let account =
			LineBooking::Account(LedgerAccountId::parse("sales").unwrap());
		let item = LineBooking::Item(LedgerItemId::parse("tuning").unwrap());
		AccountingClient::new(EmptyBooks)
			.create_invoice(
				invoice(PriceTax::Untaxed, vec![line(account), line(item)]),
				CallToken::mint(),
			)
			.await
			.unwrap_err()
			.downcast_ref::<AccountingError>()
			.cloned()
			.xpect_eq(Some(AccountingError::MixedBooking));
	}

	#[beet::test]
	async fn refuses_a_taxed_line_without_a_code() {
		let account =
			LineBooking::Account(LedgerAccountId::parse("sales").unwrap());
		AccountingClient::new(EmptyBooks)
			.create_invoice(
				invoice(PriceTax::Excluded, vec![line(account)]),
				CallToken::mint(),
			)
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("needs a tax code");
	}

	/// A bill has no pdf, and is refused before the vendor is asked.
	#[beet::test]
	async fn refuses_the_pdf_of_a_payable() {
		AccountingClient::new(EmptyBooks)
			.invoice_pdf(payable())
			.await
			.unwrap_err()
			.downcast_ref::<AccountingError>()
			.cloned()
			.xpect_eq(Some(AccountingError::ReceivableOnly));
	}

	#[beet::test]
	async fn refuses_to_void_where_lacking() {
		AccountingClient::new(EmptyBooks)
			.void_invoice(payable())
			.await
			.unwrap_err()
			.downcast_ref::<Unsupported>()
			.is_some()
			.xpect_true();
	}
}
