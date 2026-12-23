//! What the books hold: invoices, payments, accounts, tax codes and items.
use crate::prelude::*;
use beet::prelude::*;

vendor_ids! {
	pub struct InvoiceId;
	pub struct LedgerPaymentId;
	/// Xero's `AccountID` and never its code, which a bank account may lack.
	pub struct LedgerAccountId;
	pub struct TaxCodeId;
	/// What a line names it by, ie Xero's item code.
	pub struct LedgerItemId;
}

/// Owed to the business, a sales invoice, or owed by it, a bill.
#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Reflect,
)]
pub enum InvoiceDirection {
	Receivable,
	Payable,
}

/// In a route, `receivable:1f0c`. One whose direction is wrong names nothing.
#[derive(
	Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Reflect,
)]
pub struct InvoiceRef {
	pub direction: InvoiceDirection,
	pub id: InvoiceId,
}

/// In a route, `receivable:77b2`.
#[derive(
	Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Reflect,
)]
pub struct LedgerPaymentRef {
	pub direction: InvoiceDirection,
	pub id: LedgerPaymentId,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct Invoice {
	pub invoice: InvoiceRef,
	pub number: Option<SmolStr>,
	pub contact: ContactId,
	pub contact_name: SmolStr,
	pub status: InvoiceStatus,
	pub dated: Date,
	pub due: Option<Date>,
	pub price_tax: PriceTax,
	/// Empty in a list where the product leaves them out.
	pub lines: Vec<InvoiceLine>,
	/// Worked out by the product, never sent to it.
	pub total_tax: Money,
	pub total: Money,
	pub amount_due: Money,
	pub updated: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum InvoiceStatus {
	/// Not in the books yet, so owed by nobody.
	Unposted,
	Open,
	Paid,
	/// Or a draft deleted with its record kept.
	Voided,
	Unknown(SmolStr),
}

/// Whether the prices of an invoice's lines hold their tax.
#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Reflect,
)]
pub enum PriceTax {
	Excluded,
	Included,
	Untaxed,
}

/// As it reads, discounts and tags left out, so never copied into a
/// [`NewInvoice`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct InvoiceLine {
	pub description: String,
	pub quantity: Decimal,
	pub unit_price: UnitPrice,
	/// `None` for a line of text alone.
	pub booking: Option<LineBooking>,
	pub tax_code: Option<TaxCodeId>,
}

/// A line naming both is read as its item.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum LineBooking {
	Account(LedgerAccountId),
	Item(LedgerItemId),
}

/// One currency, every line booked the same way, no total or tax given.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct NewInvoice {
	pub direction: InvoiceDirection,
	/// Give one where [`AccountingAbility::Keyed`] is lacking.
	#[serde(default)]
	pub number: Option<SmolStr>,
	pub contact: ContactId,
	pub dated: Date,
	pub due: Date,
	pub price_tax: PriceTax,
	pub lines: Vec<NewInvoiceLine>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct NewInvoiceLine {
	pub description: String,
	pub quantity: Decimal,
	pub unit_price: UnitPrice,
	pub booking: LineBooking,
	/// Required unless the invoice is [`PriceTax::Untaxed`].
	#[serde(default)]
	pub tax_code: Option<TaxCodeId>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct InvoiceFilter {
	pub direction: InvoiceDirection,
	pub contact: Option<ContactId>,
	pub open_only: bool,
	pub since: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct LedgerPaymentFilter {
	pub direction: InvoiceDirection,
	pub since: Option<Timestamp>,
}

/// `applied` is how much went to each invoice, in that invoice's currency. A
/// removed payment is in no list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct LedgerPayment {
	pub payment: LedgerPaymentRef,
	pub paid: Date,
	pub applied: Vec<AppliedPayment>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AppliedPayment {
	pub invoice: InvoiceRef,
	pub amount: Money,
}

/// `account` is the bank or card account the money reached or left. An amount
/// in a currency not the invoice's is refused.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct NewLedgerPayment {
	pub invoice: InvoiceRef,
	pub amount: Money,
	pub paid: Date,
	pub account: LedgerAccountId,
}

#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Reflect,
)]
pub enum LedgerRole {
	Customer,
	Supplier,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct LedgerAccount {
	pub id: LedgerAccountId,
	pub name: SmolStr,
	pub class: AccountClass,
	pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum AccountClass {
	Asset,
	Liability,
	Equity,
	Income,
	Expense,
	Unknown(SmolStr),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct TaxCode {
	pub id: TaxCodeId,
	pub name: SmolStr,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct LedgerItem {
	pub id: LedgerItemId,
	pub name: SmolStr,
}

impl NewInvoice {
	/// Refuse what no books could hold, for a product's own verb that takes
	/// one. [`AccountingClient::create_invoice`] checks its own.
	///
	/// # Errors
	/// Errors where it has no lines, lines booked two ways or in two
	/// currencies, or a taxed line with no tax code.
	pub fn check(&self) -> Result {
		let Some(first) = self.lines.first() else {
			bevybail!("an invoice needs at least one line");
		};
		for line in &self.lines {
			if line.booking.is_account() != first.booking.is_account() {
				return Err(AccountingError::MixedBooking.into());
			}
			if line.unit_price.currency != first.unit_price.currency {
				bevybail!("every line of an invoice is in one currency");
			}
			if line.tax_code.is_none() && self.price_tax != PriceTax::Untaxed {
				bevybail!(
					"the line `{}` needs a tax code, unless the whole invoice \
					 is untaxed",
					line.description
				);
			}
		}
		OK
	}
}

impl LineBooking {
	pub fn is_account(&self) -> bool { matches!(self, Self::Account(_)) }
}

impl InvoiceDirection {
	/// Reads `receivable` or `payable`.
	pub fn parse(text: &str) -> Result<Self> {
		match text {
			"receivable" => Self::Receivable.xok(),
			"payable" => Self::Payable.xok(),
			other => {
				bevybail!("`{other}` is neither `receivable` nor `payable`")
			}
		}
	}
	pub fn as_str(&self) -> &'static str {
		match self {
			Self::Receivable => "receivable",
			Self::Payable => "payable",
		}
	}
	/// The direction before the first `:` and the id after it, which may hold
	/// others.
	fn split(text: &str) -> Result<(Self, &str)> {
		let (direction, id) = text.split_once(':').ok_or_else(|| {
			bevyhow!("`{text}` names no direction, ie `receivable:1f0c`")
		})?;
		(Self::parse(direction)?, id).xok()
	}
}

impl LedgerRole {
	/// Reads `customer` or `supplier`.
	pub fn parse(text: &str) -> Result<Self> {
		match text {
			"customer" => Self::Customer.xok(),
			"supplier" => Self::Supplier.xok(),
			other => {
				bevybail!("`{other}` is neither `customer` nor `supplier`")
			}
		}
	}
}

impl InvoiceRef {
	/// Reads what `Display` writes, ie `receivable:1f0c`.
	pub fn parse(text: &str) -> Result<Self> {
		let (direction, id) = InvoiceDirection::split(text)?;
		Self {
			direction,
			id: InvoiceId::parse(id)?,
		}
		.xok()
	}
}

impl LedgerPaymentRef {
	/// Reads what `Display` writes, ie `receivable:77b2`.
	pub fn parse(text: &str) -> Result<Self> {
		let (direction, id) = InvoiceDirection::split(text)?;
		Self {
			direction,
			id: LedgerPaymentId::parse(id)?,
		}
		.xok()
	}
}

impl core::fmt::Display for InvoiceDirection {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		f.write_str(self.as_str())
	}
}
impl core::fmt::Display for InvoiceRef {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		write!(f, "{}:{}", self.direction, self.id.as_str())
	}
}
impl core::fmt::Display for LedgerPaymentRef {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		write!(f, "{}:{}", self.direction, self.id.as_str())
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// A vendor's own id may hold a `:`, so only the first one splits.
	#[beet::test]
	fn references_round_trip() {
		for text in ["receivable:1f0c", "payable:bill:42"] {
			InvoiceRef::parse(text).unwrap().to_string().xpect_eq(text);
			LedgerPaymentRef::parse(text)
				.unwrap()
				.to_string()
				.xpect_eq(text);
		}
		InvoiceRef::parse("1f0c").unwrap_err();
		InvoiceRef::parse("owed:1f0c").unwrap_err();
		InvoiceRef::parse("payable:").unwrap_err();
	}
}
