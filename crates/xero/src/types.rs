//! What the accounting API sends, by
//! [its schema](https://raw.githubusercontent.com/XeroAPI/Xero-OpenAPI/master/xero_accounting.yaml).
//! A field every record has is required, so a reply that is not one is an error
//! and never an empty record.
use crate::prelude::*;
use crate::reader::ValidationError;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The records of a reply under their own plural, and where a list goes on.
#[derive(Deserialize)]
pub(crate) struct WireReply<T> {
	#[serde(
		alias = "Invoices",
		alias = "Payments",
		alias = "Contacts",
		alias = "Accounts",
		alias = "TaxRates",
		alias = "Items",
		alias = "Organisations"
	)]
	pub records: Vec<T>,
	#[serde(default)]
	pagination: Option<WirePagination>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WirePagination {
	page: u32,
	page_count: u32,
}

/// What a record says of its own write.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct WireVerdict {
	validation_errors: Vec<ValidationError>,
}

impl<T: DeserializeOwned> WireReply<T> {
	/// The records a listing answered.
	pub fn read(response: &ApiResponse) -> Result<Self> { response.json() }

	/// The one record a call was about.
	///
	/// # Errors
	/// Errors where it was refused, which a `200` may hold.
	pub fn one(action: &str, response: &ApiResponse) -> Result<T> {
		for verdict in response.json::<WireReply<WireVerdict>>()?.records {
			if !verdict.validation_errors.is_empty() {
				return Err(XeroOrganization::failure(
					action,
					ApiFailureKind::Invalid,
					ValidationError::join(&verdict.validation_errors),
				));
			}
		}
		let records = response.json::<Self>()?.records;
		records.into_iter().next().ok_or_else(|| {
			XeroOrganization::failure(
				action,
				match response.resend {
					Resend::Safe => ApiFailureKind::Unknown,
					_ => ApiFailureKind::OutcomeUnknown,
				},
				"the reply holds no record",
			)
		})
	}

	/// A page of what `func` makes of each record, `None` leaving it out.
	pub fn paged<O>(
		self,
		func: impl Fn(T) -> Result<Option<O>>,
	) -> Result<Paged<O>> {
		Paged {
			next: self
				.pagination
				.filter(|at| at.page < at.page_count)
				.map(|at| PageCursor::new((at.page + 1).to_string())),
			items: self
				.records
				.into_iter()
				.filter_map(|record| func(record).transpose())
				.collect::<Result<Vec<_>>>()?,
		}
		.xok()
	}
}

/// A time as `/Date(1539993600000+0000)/`, milliseconds since 1970 whatever
/// the offset beside them says.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(try_from = "String")]
pub(crate) struct WireTime(pub Timestamp);

impl WireTime {
	/// The day it falls on, a day being sent as its midnight in UTC.
	pub fn day(self) -> Date { self.0.into() }
}

impl TryFrom<String> for WireTime {
	type Error = String;
	fn try_from(text: String) -> std::result::Result<Self, String> {
		let millis = text
			.strip_prefix("/Date(")
			.and_then(|text| text.strip_suffix(")/"))
			.and_then(|text| {
				// past the first character, which may be a minus
				let offset = text
					.char_indices()
					.skip(1)
					.find(|(_, letter)| matches!(letter, '+' | '-'))
					.map_or(text.len(), |(index, _)| index);
				text[..offset].parse::<i64>().ok()
			});
		match millis {
			Some(millis) => Ok(Self(Timestamp::from_millis(millis))),
			None => Err("a time is not written as `/Date(0)/`".into()),
		}
	}
}

/// A record named within another.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireInvoiceContact {
	#[serde(rename = "ContactID")]
	pub contact_id: String,
	#[serde(default)]
	pub name: Option<SmolStr>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireInvoice {
	#[serde(rename = "Type")]
	pub kind: String,
	#[serde(rename = "InvoiceID")]
	pub invoice_id: String,
	#[serde(default)]
	pub invoice_number: Option<SmolStr>,
	pub contact: WireInvoiceContact,
	pub status: String,
	pub line_amount_types: String,
	pub date: WireTime,
	/// A draft may have none.
	#[serde(default)]
	pub due_date: Option<WireTime>,
	#[serde(default)]
	pub line_items: Vec<WireLine>,
	pub total_tax: Decimal,
	pub total: Decimal,
	pub amount_due: Decimal,
	#[serde(default)]
	pub amount_paid: Decimal,
	#[serde(default)]
	pub amount_credited: Decimal,
	pub currency_code: String,
	#[serde(rename = "UpdatedDateUTC")]
	pub updated: WireTime,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireLine {
	#[serde(default)]
	pub description: Option<String>,
	#[serde(default)]
	pub quantity: Option<Decimal>,
	#[serde(default)]
	pub unit_amount: Option<Decimal>,
	#[serde(default)]
	pub item_code: Option<SmolStr>,
	#[serde(default)]
	pub account_code: Option<SmolStr>,
	/// Spelled either way, by its schema and by its
	/// [documentation](https://developer.xero.com/documentation/api/accounting/invoices).
	#[serde(default, rename = "AccountID", alias = "AccountId")]
	pub account_id: Option<SmolStr>,
	#[serde(default)]
	pub tax_type: Option<SmolStr>,
}

/// An invoice as a feed asks for it, its summary leaving out most.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireChangedInvoice {
	#[serde(rename = "Type")]
	pub kind: String,
	#[serde(rename = "InvoiceID")]
	pub invoice_id: String,
	#[serde(rename = "UpdatedDateUTC")]
	pub updated: WireTime,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WirePayment {
	#[serde(rename = "PaymentID")]
	pub payment_id: String,
	pub payment_type: String,
	pub status: String,
	pub date: WireTime,
	/// In the currency of the invoice, `BankAmount` being the account's.
	pub amount: Decimal,
	#[serde(default)]
	pub invoice: Option<WirePaidInvoice>,
	#[serde(rename = "UpdatedDateUTC")]
	pub updated: WireTime,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WirePaidInvoice {
	#[serde(rename = "InvoiceID")]
	pub invoice_id: String,
	#[serde(default)]
	pub currency_code: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireContact {
	#[serde(rename = "ContactID")]
	pub contact_id: String,
	pub name: SmolStr,
	#[serde(default)]
	pub first_name: Option<SmolStr>,
	#[serde(default)]
	pub last_name: Option<SmolStr>,
	#[serde(default)]
	pub email_address: Option<SmolStr>,
	#[serde(default)]
	pub phones: Vec<WirePhone>,
	#[serde(default)]
	pub contact_status: Option<SmolStr>,
	#[serde(default, rename = "UpdatedDateUTC")]
	pub updated: Option<WireTime>,
}

/// One of the numbers a contact has, a `PhoneType` each.
#[derive(Default, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub(crate) struct WirePhone {
	pub phone_type: String,
	pub phone_number: Option<String>,
	pub phone_area_code: Option<String>,
	pub phone_country_code: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireAccount {
	#[serde(rename = "AccountID")]
	pub account_id: String,
	#[serde(default)]
	pub code: Option<SmolStr>,
	pub name: SmolStr,
	#[serde(default)]
	pub class: Option<SmolStr>,
	pub status: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireTaxRate {
	pub name: SmolStr,
	pub tax_type: String,
	#[serde(default)]
	pub status: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireItem {
	pub code: String,
	#[serde(default)]
	pub name: Option<SmolStr>,
}

/// The days its books are closed up to, by whom each binds.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireOrganization {
	#[serde(default)]
	pub period_lock_date: Option<WireTime>,
	#[serde(default)]
	pub end_of_year_lock_date: Option<WireTime>,
}

impl WireInvoice {
	/// The word for an invoice of `direction`, a credit note's being another.
	pub fn kind(direction: InvoiceDirection) -> &'static str {
		match direction {
			InvoiceDirection::Receivable => "ACCREC",
			InvoiceDirection::Payable => "ACCPAY",
		}
	}

	pub fn direction(kind: &str) -> Option<InvoiceDirection> {
		match kind {
			"ACCREC" => InvoiceDirection::Receivable.xsome(),
			"ACCPAY" => InvoiceDirection::Payable.xsome(),
			_ => None,
		}
	}

	pub fn currency(&self) -> Result<Currency> {
		Currency::parse(&self.currency_code)
	}

	/// Whether any of it was paid, or credited, which Xero undoes alike.
	pub fn has_payments(&self) -> bool {
		self.amount_paid != Decimal::default()
			|| self.amount_credited != Decimal::default()
	}

	pub fn status(&self) -> InvoiceStatus {
		match self.status.as_str() {
			"DRAFT" | "SUBMITTED" => InvoiceStatus::Unposted,
			"AUTHORISED" => InvoiceStatus::Open,
			"PAID" => InvoiceStatus::Paid,
			// a draft deleted keeps its record as a voided one does
			"VOIDED" | "DELETED" => InvoiceStatus::Voided,
			other => InvoiceStatus::Unknown(other.into()),
		}
	}

	/// Each line naming its account by code alone given the id at its place in
	/// `accounts`.
	pub fn with_accounts(
		mut self,
		accounts: impl IntoIterator<Item = Option<SmolStr>>,
	) -> Self {
		for (line, account) in self.line_items.iter_mut().zip(accounts) {
			if line.bare_code().is_some() {
				line.account_id = account;
			}
		}
		self
	}

	/// The invoice, one asked for by its direction having one.
	pub fn whole(self) -> Result<Invoice> {
		self.read()?.ok_or_else(|| {
			bevyhow!("Xero answered an invoice of neither direction")
		})
	}

	/// The invoice, `None` for one of neither direction.
	pub fn read(self) -> Result<Option<Invoice>> {
		let Some(direction) = Self::direction(&self.kind) else {
			return None.xok();
		};
		let currency = self.currency()?;
		let status = self.status();
		Invoice {
			invoice: InvoiceRef {
				direction,
				id: InvoiceId::parse(&self.invoice_id)?,
			},
			number: self.invoice_number.filter(|number| !number.is_empty()),
			contact: ContactId::parse(&self.contact.contact_id)?,
			contact_name: self.contact.name.unwrap_or_default(),
			status,
			dated: self.date.day(),
			due: self.due_date.map(WireTime::day),
			price_tax: match self.line_amount_types.as_str() {
				"Exclusive" => PriceTax::Excluded,
				"Inclusive" => PriceTax::Included,
				"NoTax" => PriceTax::Untaxed,
				other => bevybail!("`{other}` is no way Xero writes a price"),
			},
			lines: self
				.line_items
				.into_iter()
				.map(|line| line.read(currency))
				.collect::<Result<Vec<_>>>()?,
			total_tax: self.total_tax.to_money(currency)?,
			total: self.total.to_money(currency)?,
			amount_due: self.amount_due.to_money(currency)?,
			updated: self.updated.0,
		}
		.xsome()
		.xok()
	}
}

impl WireLine {
	/// The code of its account, where that is all it names.
	pub fn bare_code(&self) -> Option<&SmolStr> {
		match (&self.item_code, &self.account_id) {
			(None, None) => self.account_code.as_ref(),
			_ => None,
		}
		.filter(|code| !code.is_empty())
	}

	/// The price of a line of text alone reads as zero.
	fn read(self, currency: Currency) -> Result<InvoiceLine> {
		let filled =
			|text: Option<SmolStr>| text.filter(|text| !text.is_empty());
		InvoiceLine {
			description: self.description.unwrap_or_default(),
			quantity: self.quantity.unwrap_or_default(),
			unit_price: UnitPrice {
				amount: self.unit_amount.unwrap_or_default(),
				currency,
			},
			booking: match (filled(self.item_code), filled(self.account_id)) {
				(Some(code), _) => {
					LineBooking::Item(LedgerItemId::parse(&code)?).xsome()
				}
				(None, Some(id)) => {
					LineBooking::Account(LedgerAccountId::parse(&id)?).xsome()
				}
				(None, None) => None,
			},
			tax_code: filled(self.tax_type)
				.map(|code| TaxCodeId::parse(&code))
				.transpose()?,
		}
		.xok()
	}
}

impl WirePayment {
	/// The word for a payment of an invoice of `direction`, one of a credit
	/// note or a prepayment being another.
	pub fn kind(direction: InvoiceDirection) -> &'static str {
		match direction {
			InvoiceDirection::Receivable => "ACCRECPAYMENT",
			InvoiceDirection::Payable => "ACCPAYPAYMENT",
		}
	}

	pub fn is_removed(&self) -> bool { self.status == "DELETED" }
}

impl WireContact {
	pub fn read(self) -> Result<Contact> {
		let filled =
			|text: Option<SmolStr>| text.filter(|text| !text.is_empty());
		Contact {
			id: ContactId::parse(&self.contact_id)?,
			details: ContactDetails {
				given_name: filled(self.first_name),
				family_name: filled(self.last_name),
				display_name: filled(Some(self.name)),
				email: filled(self.email_address),
				phone: self
					.phones
					.iter()
					.find(|phone| phone.phone_type == WirePhone::DEFAULT)
					.and_then(WirePhone::read),
				company_name: None,
				custom_fields: default(),
			},
			archived: self
				.contact_status
				.is_some_and(|status| status != "ACTIVE"),
			updated: self.updated.map(|updated| updated.0),
		}
		.xok()
	}
}

impl WirePhone {
	/// The type of the number Xero shows first.
	const DEFAULT: &'static str = "DEFAULT";

	/// The whole number as one, `None` for the empty entry every contact has.
	fn read(&self) -> Option<SmolStr> {
		let parts = [
			&self.phone_country_code,
			&self.phone_area_code,
			&self.phone_number,
		];
		let parts = parts
			.into_iter()
			.flatten()
			.map(String::as_str)
			.filter(|part| !part.is_empty())
			.collect::<Vec<_>>();
		(!parts.is_empty()).then(|| parts.join(" ").into())
	}

	/// `phone` whole in the number, and the codes beside it emptied, since
	/// which of its digits are which is a guess.
	pub fn write(phone: &str) -> Self {
		Self {
			phone_type: Self::DEFAULT.into(),
			phone_number: Some(phone.into()),
			phone_area_code: Some(default()),
			phone_country_code: Some(default()),
		}
	}
}

impl WireAccount {
	pub fn read(self) -> Result<LedgerAccount> {
		LedgerAccount {
			id: LedgerAccountId::parse(&self.account_id)?,
			name: self.name,
			class: match self.class.unwrap_or_default().as_str() {
				"ASSET" => AccountClass::Asset,
				"LIABILITY" => AccountClass::Liability,
				"EQUITY" => AccountClass::Equity,
				"REVENUE" => AccountClass::Income,
				"EXPENSE" => AccountClass::Expense,
				other => AccountClass::Unknown(other.into()),
			},
			active: self.status == "ACTIVE",
		}
		.xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn reads_a_time() {
		let read = |text: &str| {
			WireTime::try_from(text.to_string())
				.map(|time| time.0.millis())
				.ok()
		};
		// as the schema's examples write one, either way
		read("/Date(1539993600000+0000)/").xpect_eq(Some(1539993600000));
		read("/Date(1573755038314)/").xpect_eq(Some(1573755038314));
		read("/Date(-3600000+0000)/").xpect_eq(Some(-3600000));
		read("2018-10-20T00:00:00").xpect_none();
	}

	#[beet::test]
	fn joins_a_phone() {
		WirePhone {
			phone_country_code: Some("61".into()),
			phone_area_code: Some("2".into()),
			phone_number: Some("5550 1234".into()),
			..default()
		}
		.read()
		.xpect_eq(Some("61 2 5550 1234".into()));
		WirePhone::write("+61 2 5550 1234")
			.read()
			.xpect_eq(Some("+61 2 5550 1234".into()));
		WirePhone::write("").read().xpect_none();
	}

	/// A bill as the documentation's example of a page has one, its amounts
	/// strings and its account's id spelled `AccountId`.
	#[beet::test]
	fn reads_a_documented_invoice() {
		let invoice = serde_json::from_str::<WireInvoice>(
			r#"{
			"Contact": {
				"ContactID": "9b9ba9e5-e907-4b4e-8210-54d82b0aa479",
				"Name": "PowerDirect"
			},
			"Date": "\/Date(1518685950940+0000)\/",
			"DueDate": "\/Date(1518685950940+0000)\/",
			"Status": "PAID",
			"LineAmountTypes": "Inclusive",
			"LineItems": [{
				"Description": "Monthly electricity",
				"UnitAmount": "78.26",
				"TaxType": "INPUT2",
				"TaxAmount": "11.74",
				"LineAmount": "78.26",
				"AccountCode": "445",
				"AccountId": "98bfb606-a55e-4c02-ae20-2f553d3d6fd7",
				"Quantity": "1.0000"
			}],
			"SubTotal": "78.26",
			"TotalTax": "11.74",
			"Total": "90.00",
			"UpdatedDateUTC": "\/Date(1518685950940+0000)\/",
			"CurrencyCode": "NZD",
			"Type": "ACCPAY",
			"InvoiceID": "96988e67-ecf9-466d-bfbf-0afa1725a649",
			"InvoiceNumber": "RPT445-1",
			"AmountDue": "0.00",
			"AmountPaid": "90.00",
			"AmountCredited": "0.00"
		}"#,
		)
		.unwrap()
		.whole()
		.unwrap();
		invoice.total.minor_units().xpect_eq(9000);
		invoice.lines[0].booking.xpect_eq(Some(LineBooking::Account(
			LedgerAccountId::parse("98bfb606-a55e-4c02-ae20-2f553d3d6fd7")
				.unwrap(),
		)));
	}
}
