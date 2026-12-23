//! What the MYOB Business API sends, by
//! [its endpoints](https://developer.myob.com/apis/business/v2/). A field every
//! record has is required, so a reply that is not one is an error and never an
//! empty record.
//!
//! Where an endpoint's table and MYOB's own
//! [recorded answers](https://accountrightapi.myob.cloud/) differ, the answers
//! are followed.
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Where one side of the books is kept, and what it calls things.
pub(crate) struct MyobLedger {
	pub direction: InvoiceDirection,
	/// Every invoice of the side, its lines left out.
	pub documents: &'static str,
	/// The list of each layout, its invoices whole.
	pub layouts: &'static [&'static str],
	pub payments: &'static str,
	pub contacts: &'static str,
	/// Whom an invoice is with.
	pub party: &'static str,
	/// The time an invoice is asked for by, the nearest MYOB has to when it
	/// changed.
	pub changed: &'static str,
	/// The family of a contact's id.
	family: &'static str,
}

impl MyobLedger {
	pub const SALES: Self = Self {
		direction: InvoiceDirection::Receivable,
		documents: "Sale/Invoice",
		layouts: &[
			"Sale/Invoice/Service",
			"Sale/Invoice/Item",
			"Sale/Invoice/Professional",
			"Sale/Invoice/TimeBilling",
			"Sale/Invoice/Miscellaneous",
		],
		payments: "Sale/CustomerPayment",
		contacts: "Contact/Customer",
		party: "Customer",
		changed: "LastModified",
		family: "customer",
	};
	pub const PURCHASES: Self = Self {
		direction: InvoiceDirection::Payable,
		documents: "Purchase/Bill",
		layouts: &[
			"Purchase/Bill/Service",
			"Purchase/Bill/Item",
			"Purchase/Bill/Professional",
			"Purchase/Bill/Miscellaneous",
		],
		payments: "Purchase/SupplierPayment",
		contacts: "Contact/Supplier",
		party: "Supplier",
		changed: "Date",
		family: "supplier",
	};

	pub fn of(direction: InvoiceDirection) -> &'static Self {
		match direction {
			InvoiceDirection::Receivable => &Self::SALES,
			InvoiceDirection::Payable => &Self::PURCHASES,
		}
	}

	/// The id of a contact of this side, a customer and a supplier being cards
	/// of two kinds.
	pub fn contact_id(&self, uid: &str) -> String {
		format!("{}:{uid}", self.family)
	}

	/// The side a contact is of and its uid.
	///
	/// # Errors
	/// Errors for an id that is neither a customer's nor a supplier's.
	pub fn of_contact(id: &ContactId) -> Result<(&'static Self, &str)> {
		[&Self::SALES, &Self::PURCHASES]
			.into_iter()
			.find_map(|side| {
				let uid =
					id.as_str().strip_prefix(side.family)?.strip_prefix(':')?;
				is_uid(uid).then_some((side, uid))
			})
			.ok_or_else(|| {
				bevyhow!(
					"`{id}` is no contact at MYOB, whose ids are \
					 `customer:<uid>` and `supplier:<uid>`"
				)
			})
	}
}

/// Whether `id` could be any record's, which alone goes in a path or a filter.
pub(crate) fn is_uid(id: &str) -> bool {
	id.len() == 36
		&& id
			.chars()
			.all(|char| char.is_ascii_hexdigit() || char == '-')
}

/// A page of a list. The names are confirmed by MYOB's own
/// [SDK](https://github.com/MYOB-Technology/AccountRight_Live_API_.Net_SDK).
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireList<T> {
	pub items: Vec<T>,
	/// Where the list goes on, `None` on its last page.
	#[serde(default)]
	pub next_page_link: Option<String>,
}

/// A time as `2013-08-23T19:00:59.043`, naming no zone and so read as UTC.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(try_from = "String")]
pub(crate) struct WireTime(pub Timestamp);

impl WireTime {
	/// The day it names, which for a day is sent with any time of it.
	pub fn day(self) -> Date { self.0.into() }

	/// The time, `None` for the first of a database, `1753-01-01`, or of a
	/// clock, `1970-01-01`, either standing for one nobody recorded.
	fn known(self) -> Option<Timestamp> {
		(self.day() > Date::default()).then_some(self.0)
	}

	/// A day as it is written.
	pub fn write(day: Date) -> String { format!("{day}T00:00:00") }
}

impl TryFrom<String> for WireTime {
	type Error = String;
	fn try_from(text: String) -> std::result::Result<Self, String> {
		// between them a space in the tables and a `T` in every example
		let text = text.trim_end_matches('Z').replacen(' ', "T", 1);
		Timestamp::parse_iso8601(&format!("{text}Z"))
			.map(Self)
			.ok_or_else(|| {
				"a time is not written as `2013-08-23T19:00:59`".into()
			})
	}
}

/// A record named within another.
#[derive(Deserialize)]
pub(crate) struct WireLink {
	#[serde(rename = "UID")]
	pub uid: SmolStr,
	#[serde(default, rename = "Name")]
	pub name: Option<SmolStr>,
	#[serde(default, rename = "Code")]
	pub code: Option<SmolStr>,
}

/// An invoice or a bill, of any layout. Its `Foreign` amounts are those in its
/// own currency, where that is not the file's.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireInvoice {
	#[serde(rename = "UID")]
	pub uid: String,
	#[serde(default)]
	pub number: Option<SmolStr>,
	/// A bill's number as its supplier has it.
	#[serde(default)]
	pub supplier_invoice_number: Option<SmolStr>,
	pub date: WireTime,
	#[serde(alias = "Customer", alias = "Supplier")]
	pub party: WireLink,
	pub status: String,
	#[serde(default)]
	pub is_tax_inclusive: bool,
	#[serde(default)]
	terms: Option<WireTerms>,
	#[serde(default)]
	lines: Option<Vec<WireLine>>,
	#[serde(default)]
	total_tax: Option<Decimal>,
	#[serde(default)]
	total_tax_foreign: Option<Decimal>,
	total_amount: Decimal,
	#[serde(default)]
	total_amount_foreign: Option<Decimal>,
	balance_due_amount: Decimal,
	#[serde(default)]
	balance_due_amount_foreign: Option<Decimal>,
	#[serde(default)]
	foreign_currency: Option<WireLink>,
	/// Of an invoice, and in no answer of a bill.
	#[serde(default)]
	last_modified: Option<WireTime>,
	/// `Service`, in the list of every layout alone.
	#[serde(default, alias = "InvoiceType", alias = "BillType")]
	pub layout: Option<SmolStr>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct WireTerms {
	#[serde(default)]
	due_date: Option<WireTime>,
}

/// A line of any layout, each naming its quantity in its own way.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct WireLine {
	#[serde(default, rename = "Type")]
	kind: Option<String>,
	#[serde(default)]
	description: Option<String>,
	#[serde(
		default,
		alias = "UnitCount",
		deserialize_with = "WireLine::nothing_is_none"
	)]
	service_quantity: Option<Decimal>,
	#[serde(
		default,
		alias = "ShipQuantity",
		alias = "BillQuantity",
		deserialize_with = "WireLine::nothing_is_none"
	)]
	item_quantity: Option<Decimal>,
	#[serde(default, deserialize_with = "WireLine::nothing_is_none")]
	hours: Option<Decimal>,
	#[serde(default, deserialize_with = "WireLine::nothing_is_none")]
	units: Option<Decimal>,
	#[serde(default)]
	unit_price: Option<Decimal>,
	#[serde(default)]
	unit_price_foreign: Option<Decimal>,
	/// A price by the hour.
	#[serde(default)]
	rate: Option<Decimal>,
	#[serde(default)]
	total: Option<Decimal>,
	#[serde(default)]
	total_foreign: Option<Decimal>,
	#[serde(default)]
	account: Option<WireLink>,
	#[serde(default)]
	item: Option<WireLink>,
	#[serde(default)]
	tax_code: Option<WireLink>,
}

impl WireInvoice {
	/// When it changed, by MYOB.
	pub fn modified(&self) -> Option<Timestamp> {
		self.last_modified.and_then(WireTime::known)
	}

	/// When it changed, its own date standing in where MYOB does not say.
	pub fn updated(&self) -> Timestamp {
		self.modified().unwrap_or(self.date.0)
	}

	pub fn is_foreign(&self) -> bool { self.foreign_currency.is_some() }

	/// What it is in, `own` being the file's.
	pub fn currency(&self, own: Currency) -> Result<Currency> {
		match &self.foreign_currency {
			Some(foreign) => {
				Currency::parse(foreign.code.as_deref().unwrap_or_default())
			}
			None => own.xok(),
		}
	}

	/// Of an amount, the twin that is in the invoice's currency.
	fn amount(
		&self,
		own: Option<Decimal>,
		foreign: Option<Decimal>,
	) -> Decimal {
		match self.is_foreign() {
			true => foreign,
			false => own,
		}
		.unwrap_or_default()
	}

	fn total(&self) -> Decimal {
		self.amount(self.total_amount.xsome(), self.total_amount_foreign)
	}

	pub fn balance(&self) -> Decimal {
		self.amount(
			self.balance_due_amount.xsome(),
			self.balance_due_amount_foreign,
		)
	}

	/// Whether any of it was paid, or credited, which MYOB undoes alike.
	pub fn has_payments(&self) -> bool { self.total() != self.balance() }

	/// The number people quote: a bill's is its supplier's, where it has one.
	pub fn quoted_number(&self) -> Option<SmolStr> {
		[&self.supplier_invoice_number, &self.number]
			.into_iter()
			.flatten()
			.find(|number| !number.is_empty())
			.cloned()
	}

	fn status(&self) -> InvoiceStatus {
		match self.status.as_str() {
			"Open" => InvoiceStatus::Open,
			"Closed" => InvoiceStatus::Paid,
			// a sum owed the other way
			other => InvoiceStatus::Unknown(other.into()),
		}
	}

	/// Whether every line that is charged has the code for no tax, `untaxed`,
	/// and there is none.
	fn is_untaxed(&self, untaxed: &str) -> bool {
		let mut charged = self
			.lines
			.iter()
			.flatten()
			.filter(|line| line.is_charged())
			.peekable();
		charged.peek().is_some()
			&& charged.all(|line| {
				line.tax_code
					.as_ref()
					.and_then(|code| code.code.as_deref())
					.is_some_and(|code| code == untaxed)
			}) && self.amount(self.total_tax, self.total_tax_foreign)
			== Decimal::default()
	}

	/// The invoice, one of the side `ledger` in a file kept in `own`.
	pub fn read(
		self,
		ledger: &MyobLedger,
		own: Currency,
		untaxed: &str,
	) -> Result<Invoice> {
		let currency = self.currency(own)?;
		let is_foreign = self.is_foreign();
		Invoice {
			invoice: InvoiceRef {
				direction: ledger.direction,
				id: InvoiceId::parse(&self.uid)?,
			},
			number: self.quoted_number(),
			contact: ContactId::parse(&ledger.contact_id(&self.party.uid))?,
			contact_name: self.party.name.clone().unwrap_or_default(),
			status: self.status(),
			dated: self.date.day(),
			due: self
				.terms
				.as_ref()
				.and_then(|terms| terms.due_date)
				.map(WireTime::day),
			price_tax: match (self.is_untaxed(untaxed), self.is_tax_inclusive) {
				(true, _) => PriceTax::Untaxed,
				(false, true) => PriceTax::Included,
				(false, false) => PriceTax::Excluded,
			},
			total_tax: self
				.amount(self.total_tax, self.total_tax_foreign)
				.to_money(currency)?,
			total: self.total().to_money(currency)?,
			amount_due: self.balance().to_money(currency)?,
			updated: self.updated(),
			lines: self
				.lines
				.into_iter()
				.flatten()
				// a sum of the lines above it, which is no line of its own
				.filter(|line| !line.is("Subtotal"))
				.map(|line| line.read(currency, is_foreign))
				.collect::<Result<Vec<_>>>()?,
		}
		.xok()
	}
}

impl WireLine {
	/// A quantity of nothing, which a line priced whole may hold, is none.
	fn nothing_is_none<'de, D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> std::result::Result<Option<Decimal>, D::Error> {
		Option::<Decimal>::deserialize(deserializer)
			.map(|held| held.filter(|held| *held != Decimal::default()))
	}

	/// Whether it is of this type, `SubTotal` in the SDK and `Subtotal` in the
	/// documentation.
	fn is(&self, kind: &str) -> bool {
		self.kind
			.as_deref()
			.is_some_and(|held| held.eq_ignore_ascii_case(kind))
	}

	fn is_charged(&self) -> bool { !self.is("Header") && !self.is("Subtotal") }

	/// A line priced whole reads as one of its total, and a line of text alone
	/// as none of nothing.
	fn read(self, currency: Currency, is_foreign: bool) -> Result<InvoiceLine> {
		// an item is priced by how many are shipped, though its line may count
		// units beside them
		let quantity = self
			.item_quantity
			.or(self.service_quantity)
			.or(self.hours)
			.or(self.units);
		let (price, total) = match is_foreign {
			true => (self.unit_price_foreign, self.total_foreign),
			false => (self.unit_price.or(self.rate), self.total),
		};
		let (quantity, amount) =
			match (self.is("Header"), quantity.zip(price), total) {
				(true, _, _) => default(),
				(false, Some(priced), _) => priced,
				(false, None, total) => (
					Decimal::from_millionths(1_000_000),
					total.unwrap_or_default(),
				),
			};
		InvoiceLine {
			description: self.description.unwrap_or_default(),
			quantity,
			unit_price: UnitPrice { amount, currency },
			booking: match (self.item, self.account) {
				(Some(item), _) => {
					LineBooking::Item(LedgerItemId::parse(&item.uid)?).xsome()
				}
				(None, Some(account)) => {
					LineBooking::Account(LedgerAccountId::parse(&account.uid)?)
						.xsome()
				}
				(None, None) => None,
			},
			tax_code: self
				.tax_code
				.map(|code| TaxCodeId::parse(&code.uid))
				.transpose()?,
		}
		.xok()
	}
}

/// What a customer paid, or a supplier was.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WirePayment {
	#[serde(rename = "UID")]
	pub uid: String,
	pub date: WireTime,
	/// Under one name for a customer's and another for a supplier's.
	#[serde(alias = "Invoices", alias = "Lines")]
	applied: Vec<WireApplied>,
	#[serde(default)]
	foreign_currency: Option<WireLink>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct WireApplied {
	/// `Invoice` or `Bill`, an `Order` paid ahead, or `Purged` for one no
	/// longer kept, by MYOB's own
	/// [SDK](https://www.nuget.org/packages/MYOB.AccountRight.API.SDK).
	#[serde(rename = "Type")]
	kind: String,
	/// The invoice, where a customer paid it.
	#[serde(default, rename = "UID")]
	uid: Option<SmolStr>,
	/// The bill, where a supplier was paid.
	#[serde(default)]
	purchase: Option<WireLink>,
	#[serde(default)]
	amount_applied: Option<Decimal>,
	#[serde(default)]
	amount_applied_foreign: Option<Decimal>,
}

impl WirePayment {
	/// Its own date, since MYOB does not say when one changed.
	pub fn updated(&self) -> Timestamp { self.date.0 }

	/// The payment, `None` for one of no invoice, ie of an order.
	pub fn read(
		self,
		ledger: &MyobLedger,
		own: Currency,
	) -> Result<Option<LedgerPayment>> {
		let currency = match &self.foreign_currency {
			Some(foreign) => {
				Currency::parse(foreign.code.as_deref().unwrap_or_default())?
			}
			None => own,
		};
		let is_foreign = self.foreign_currency.is_some();
		let applied = self
			.applied
			.into_iter()
			.filter(|applied| {
				!matches!(applied.kind.as_str(), "Order" | "Purged")
			})
			.map(|applied| {
				let uid = applied
					.purchase
					.map(|purchase| purchase.uid)
					.or(applied.uid)
					.ok_or_else(|| {
						bevyhow!("MYOB answered the payment of no invoice")
					})?;
				let amount = match is_foreign {
					true => applied.amount_applied_foreign,
					false => applied.amount_applied,
				};
				AppliedPayment {
					invoice: InvoiceRef {
						direction: ledger.direction,
						id: InvoiceId::parse(&uid)?,
					},
					amount: amount.unwrap_or_default().to_money(currency)?,
				}
				.xok()
			})
			.collect::<Result<Vec<_>>>()?;
		if applied.is_empty() {
			return None.xok();
		}
		LedgerPayment {
			payment: LedgerPaymentRef {
				direction: ledger.direction,
				id: LedgerPaymentId::parse(&self.uid)?,
			},
			paid: self.date.day(),
			applied,
		}
		.xsome()
		.xok()
	}
}

/// An entry of the journal, the one place that says when a bill was entered.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireJournal {
	pub source_transaction: WireSource,
	pub date_posted: WireTime,
}

/// What an entry of the journal is of.
#[derive(Deserialize)]
pub(crate) struct WireSource {
	#[serde(rename = "UID")]
	pub uid: SmolStr,
	/// `Bill`, or a payment of one.
	#[serde(default, rename = "TransactionType")]
	pub kind: Option<SmolStr>,
}

/// A customer's or a supplier's card, a person's or a company's.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireContact {
	#[serde(rename = "UID")]
	pub uid: String,
	#[serde(default)]
	pub company_name: Option<SmolStr>,
	#[serde(default)]
	pub first_name: Option<SmolStr>,
	#[serde(default)]
	pub last_name: Option<SmolStr>,
	pub is_individual: bool,
	#[serde(default)]
	pub is_active: Option<bool>,
	#[serde(default)]
	pub addresses: Option<Vec<WireAddress>>,
	#[serde(default)]
	last_modified: Option<WireTime>,
}

/// One of up to five addresses, by its place among them.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireAddress {
	#[serde(default)]
	location: Option<u32>,
	#[serde(default)]
	phone1: Option<SmolStr>,
	#[serde(default)]
	email: Option<SmolStr>,
}

impl WireContact {
	/// The place of the address a contact is reached at.
	pub const FIRST: u32 = 1;

	pub fn modified(&self) -> Option<Timestamp> {
		self.last_modified.and_then(WireTime::known)
	}

	/// The whole name, whichever of the two kinds it is.
	pub fn name(&self) -> String {
		let parts = match self.is_individual {
			true => [&self.first_name, &self.last_name],
			false => [&self.company_name, &None],
		};
		parts
			.into_iter()
			.flatten()
			.filter(|part| !part.is_empty())
			.map(SmolStr::as_str)
			.collect::<Vec<_>>()
			.join(" ")
	}

	pub fn read(self, ledger: &MyobLedger) -> Result<Contact> {
		let filled =
			|text: Option<SmolStr>| text.filter(|text| !text.is_empty());
		let updated = self.modified();
		let (phone, email) = self
			.addresses
			.into_iter()
			.flatten()
			.find(|address| address.location == Some(Self::FIRST))
			.map(|address| (address.phone1, address.email))
			.unwrap_or_default();
		let of_person =
			|text: Option<SmolStr>| filled(text).filter(|_| self.is_individual);
		Contact {
			id: ContactId::parse(&ledger.contact_id(&self.uid))?,
			details: ContactDetails {
				given_name: of_person(self.first_name),
				family_name: of_person(self.last_name),
				display_name: None,
				email: filled(email),
				phone: filled(phone),
				company_name: filled(self.company_name)
					.filter(|_| !self.is_individual),
				custom_fields: default(),
			},
			archived: self.is_active == Some(false),
			updated,
		}
		.xok()
	}
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireAccount {
	#[serde(rename = "UID")]
	uid: String,
	name: SmolStr,
	classification: SmolStr,
	#[serde(default)]
	is_active: Option<bool>,
	/// A heading, which nothing is booked to.
	#[serde(default)]
	pub is_header: bool,
}

impl WireAccount {
	pub fn read(self) -> Result<LedgerAccount> {
		LedgerAccount {
			id: LedgerAccountId::parse(&self.uid)?,
			name: self.name,
			class: match self.classification.as_str() {
				"Asset" => AccountClass::Asset,
				"Liability" => AccountClass::Liability,
				"Equity" => AccountClass::Equity,
				"Income" | "OtherIncome" => AccountClass::Income,
				"CostOfSales" | "Expense" | "OtherExpense" => {
					AccountClass::Expense
				}
				other => AccountClass::Unknown(other.into()),
			},
			active: self.is_active != Some(false),
		}
		.xok()
	}
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireTaxCode {
	#[serde(rename = "UID")]
	pub uid: String,
	pub code: SmolStr,
	#[serde(default)]
	description: Option<SmolStr>,
}

impl WireTaxCode {
	/// Named by its code too, which is what people call it by.
	pub fn read(self) -> Result<TaxCode> {
		TaxCode {
			id: TaxCodeId::parse(&self.uid)?,
			name: match self.description {
				Some(description) if !description.is_empty() => {
					format!("{} {description}", self.code).into()
				}
				_ => self.code,
			},
		}
		.xok()
	}
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireItem {
	#[serde(rename = "UID")]
	uid: String,
	number: SmolStr,
	#[serde(default)]
	name: Option<SmolStr>,
	#[serde(default)]
	pub is_active: Option<bool>,
}

impl WireItem {
	pub fn read(self) -> Result<LedgerItem> {
		LedgerItem {
			id: LedgerItemId::parse(&self.uid)?,
			name: self
				.name
				.filter(|name| !name.is_empty())
				.unwrap_or(self.number),
		}
		.xok()
	}
}

/// The parts read of
/// [the preferences](https://developer.myob.com/apis/business/v2/company/preferences/).
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WirePreferences {
	system: WireSystem,
	#[serde(default)]
	pub reports_and_forms: WireForms,
	#[serde(default)]
	pub sales: Option<WireSales>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct WireSystem {
	/// Nothing may be dated before it.
	#[serde(default)]
	lock_period_prior_to: Option<WireTime>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub(crate) struct WireForms {
	pub email_defaults: Option<WireEmailDefaults>,
	/// Where the
	/// [table](https://developer.myob.com/apis/business/v2/company/preferences/)
	/// has it, the recorded answers having it among the defaults.
	pub company_send_email_profile: Option<WireSender>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub(crate) struct WireSales {
	pub terms: Option<WireSalesTerms>,
}

/// What a new customer begins with.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub(crate) struct WireSalesTerms {
	pub tax_code: Option<WireLink>,
	pub freight_tax_code: Option<WireLink>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub(crate) struct WireEmailDefaults {
	pub sales: Option<WireSalesEmails>,
	pub company_send_email_profile: Option<WireSender>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub(crate) struct WireSalesEmails {
	pub invoice: Option<WireEmail>,
}

/// What an email of an invoice says.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub(crate) struct WireEmail {
	pub subject: Option<String>,
	pub message: Option<String>,
	pub include_number_in_subject: bool,
}

/// Whom an email is from.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub(crate) struct WireSender {
	pub from_name: Option<String>,
	pub reply_to_email: Option<String>,
}

impl WirePreferences {
	/// The last day the books are closed on.
	pub fn closed_until(&self) -> Option<Date> {
		self.system
			.lock_period_prior_to
			.map(|open| open.day().add_days(-1))
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn reads_a_time() {
		let read = |text: &str| WireTime::try_from(text.to_string());
		// by the documentation's example, and by its table
		read("2013-08-23T19:00:59.043")
			.unwrap()
			.0
			.format_iso8601()
			.xpect_eq("2013-08-23T19:00:59.043Z");
		read("2013-08-11 13:33:02")
			.unwrap()
			.day()
			.to_string()
			.xpect_eq("2013-08-11");
		read("yesterday").unwrap_err();
		for unknown in ["1753-01-01T00:00:00", "1970-01-01T00:00:00"] {
			read(unknown).unwrap().known().xpect_eq(None);
		}
	}

	fn invoice(rest: &str) -> Invoice {
		serde_json::from_str::<WireInvoice>(&format!(
			r#"{{
				"UID": "4dc0436d-1e89-4935-b8bb-3d3866626047",
				"Number": "SJ000098", "Date": "2014-03-20T19:00:59.043",
				"Customer": {{ "UID": "97e9b42d-56db-4e57-9033-4714221041f1",
					"Name": "Chris Davis" }},
				"Status": "Open", "TotalAmount": 135, "BalanceDueAmount": 135,
				{rest}
			}}"#
		))
		.unwrap()
		.read(&MyobLedger::SALES, Currency::parse("AUD").unwrap(), "N-T")
		.unwrap()
	}

	/// Each layout names its quantity in its own way, or not at all.
	#[beet::test]
	fn reads_the_lines_of_every_layout() {
		let lines = invoice(
			r#""Lines": [
				{ "Type": "Transaction", "UnitCount": 2, "UnitPrice": 10.5,
					"Total": 21 },
				{ "Type": "Transaction", "UnitCount": null, "UnitPrice": null,
					"Total": 30 },
				{ "Type": "Transaction", "UnitCount": 0, "UnitPrice": 0,
					"Total": 31 },
				{ "Type": "Transaction", "ShipQuantity": 3, "UnitCount": 1,
					"UnitPrice": 4, "Total": 12 },
				{ "Type": "Transaction", "Hours": 1.5, "Rate": 40, "Total": 60 },
				{ "Type": "Header", "Description": "Parts" },
				{ "Type": "Subtotal", "Total": 153 }
			]"#,
		)
		.lines
		.into_iter()
		.map(|line| format!("{} x {}", line.quantity, line.unit_price.amount))
		.collect::<Vec<_>>();
		lines.xpect_eq(vec![
			"2 x 10.5", "1 x 30", "1 x 31", "3 x 4", "1.5 x 40", "0 x 0",
		]);
	}

	/// Neither an order nor a purged sale is an invoice to have paid.
	#[beet::test]
	fn applies_a_payment_to_invoices_alone() {
		let read = |lines: &str| {
			serde_json::from_str::<WirePayment>(&format!(
				r#"{{
					"UID": "962db553-3a04-43c6-a45e-d77d3d94bf87",
					"Date": "2014-03-26T00:00:00",
					"Invoices": [{lines}]
				}}"#
			))
			.unwrap()
			.read(&MyobLedger::SALES, Currency::parse("AUD").unwrap())
			.unwrap()
		};
		let purged = r#"{ "Type": "Purged", "AmountApplied": 5 }"#;
		read(purged).xpect_none();
		read(&format!(
			r#"{purged}, {{ "Type": "Invoice", "AmountApplied": 46.2,
				"UID": "4dc0436d-1e89-4935-b8bb-3d3866626047" }}"#
		))
		.unwrap()
		.applied
		.len()
		.xpect_eq(1);
	}

	/// One in another currency is read by the amounts in it.
	#[beet::test]
	fn reads_a_foreign_invoice() {
		let read = invoice(
			r#""TotalAmountForeign": 100, "BalanceDueAmountForeign": 40,
			"TotalTaxForeign": 0,
			"ForeignCurrency": { "UID": "a524972e-97d0-41cb-9b27-6ba8eb25f55a",
				"Code": "USD" },
			"Lines": [{ "Type": "Transaction", "UnitCount": 1,
				"UnitPrice": 135, "UnitPriceForeign": 100, "Total": 135,
				"TotalForeign": 100 }]"#,
		);
		read.total.to_string().xpect_eq("100.00 USD");
		read.amount_due.to_string().xpect_eq("40.00 USD");
		read.lines[0].unit_price.to_string().xpect_eq("100 USD");
	}
}
