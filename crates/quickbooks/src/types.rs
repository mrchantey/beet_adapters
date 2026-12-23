//! What the accounting API sends, named as in
//! [Intuit's schemas](https://github.com/intuit/QuickBooks-V3-Java-SDK/tree/develop/ipp-v3-java-data/src/main/xsd)
//! and shaped as the samples of its guides. A field every record has is
//! required, so a reply that is not one is an error and never an empty record.
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

/// Which list a contact is in, each with ids of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ContactFamily {
	Customer,
	Vendor,
}

impl ContactFamily {
	/// Its name in a query, and beneath which a reply holds one.
	pub fn entity(&self) -> &'static str {
		match self {
			Self::Customer => "Customer",
			Self::Vendor => "Vendor",
		}
	}

	/// Its name in a path and before an id, ie `customer:42`.
	pub fn as_str(&self) -> &'static str {
		match self {
			Self::Customer => "customer",
			Self::Vendor => "vendor",
		}
	}

	/// Whom an invoice of `direction` is with.
	pub fn of(direction: InvoiceDirection) -> Self {
		match direction {
			InvoiceDirection::Receivable => Self::Customer,
			InvoiceDirection::Payable => Self::Vendor,
		}
	}

	/// The contact this list has at `id`.
	pub fn contact(&self, id: &str) -> Result<ContactId> {
		ContactId::parse(&format!("{}:{id}", self.as_str()))
	}

	/// The list and the id within it, `None` for one that names no list.
	pub fn split(contact: &ContactId) -> Option<(Self, &str)> {
		let (family, id) = contact.as_str().split_once(':')?;
		let family = [Self::Customer, Self::Vendor]
			.into_iter()
			.find(|held| held.as_str() == family)?;
		Some((family, id))
	}
}

/// What an invoice of a direction is called.
pub(crate) trait InvoiceEntity {
	/// Its name in a query, and beneath which a reply holds one.
	fn entity(&self) -> &'static str;
	/// Its name in a path.
	fn segment(&self) -> &'static str;
	/// The name of a payment of one in a query.
	fn payment_entity(&self) -> &'static str;
	/// The name of a payment of one in a path.
	fn payment_segment(&self) -> &'static str;
}

impl InvoiceEntity for InvoiceDirection {
	fn entity(&self) -> &'static str {
		match self {
			Self::Receivable => "Invoice",
			Self::Payable => "Bill",
		}
	}
	fn segment(&self) -> &'static str {
		match self {
			Self::Receivable => "invoice",
			Self::Payable => "bill",
		}
	}
	fn payment_entity(&self) -> &'static str {
		match self {
			Self::Receivable => "Payment",
			Self::Payable => "BillPayment",
		}
	}
	fn payment_segment(&self) -> &'static str {
		match self {
			Self::Receivable => "payment",
			Self::Payable => "billpayment",
		}
	}
}

/// A number of up to seven decimal places, its seventh rounded away.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Json")]
pub(crate) struct WireDecimal(pub Decimal);

impl TryFrom<Json> for WireDecimal {
	type Error = String;
	fn try_from(value: Json) -> std::result::Result<Self, String> {
		serde_json::from_value::<Decimal>(value.clone())
			.ok()
			.or_else(|| {
				let float = match &value {
					Json::String(text) => text.parse::<f64>().ok(),
					value => value.as_f64(),
				}?;
				Decimal::parse(&format!("{float:.6}")).ok()
			})
			.map(Self)
			.ok_or_else(|| "a number is none".into())
	}
}

impl WireDecimal {
	pub fn is_zero(&self) -> bool { self.0 == Decimal::default() }

	/// `amount` shared over `by`, to the sixth place, half away from zero.
	pub fn divide(amount: Decimal, by: Decimal) -> Result<Decimal> {
		let (amount, by) = (amount.millionths(), by.millionths());
		if by == 0 {
			bevybail!("nothing is shared over none");
		}
		let sign = amount.signum() * by.signum();
		amount
			.abs()
			.checked_mul(1_000_000)
			.map(|scaled| {
				let by = by.abs();
				Decimal::from_millionths(sign * ((scaled + by / 2) / by))
			})
			.ok_or_else(|| bevyhow!("an amount is out of range"))
	}
}

/// A time with its offset, ie `2015-07-08T12:17:04-07:00`.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(try_from = "String")]
pub(crate) struct WireTime(pub Timestamp);

impl TryFrom<String> for WireTime {
	type Error = String;
	fn try_from(text: String) -> std::result::Result<Self, String> {
		Timestamp::parse_rfc3339(&text)
			.map(Self)
			.ok_or_else(|| "a time has another shape".into())
	}
}

/// A record named within another.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireReference {
	pub value: SmolStr,
	#[serde(default)]
	pub name: Option<SmolStr>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireMeta {
	pub last_updated_time: WireTime,
}

/// A record as a feed reads it, one deleted holding no more.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireChanged {
	pub id: SmolStr,
	#[serde(default)]
	pub sync_token: Option<SmolStr>,
	#[serde(default, rename = "status")]
	pub status: Option<SmolStr>,
	pub meta_data: WireMeta,
}

/// An invoice or a bill.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireInvoice {
	pub id: SmolStr,
	pub sync_token: SmolStr,
	#[serde(default)]
	pub doc_number: Option<SmolStr>,
	#[serde(alias = "CustomerRef", alias = "VendorRef")]
	pub contact: WireReference,
	pub txn_date: Date,
	#[serde(default)]
	pub due_date: Option<Date>,
	#[serde(default)]
	pub line: Vec<WireLine>,
	#[serde(default)]
	pub txn_tax_detail: Option<WireTaxDetail>,
	#[serde(default)]
	pub global_tax_calculation: Option<SmolStr>,
	pub total_amt: WireDecimal,
	#[serde(default)]
	pub balance: WireDecimal,
	#[serde(default)]
	pub currency_ref: Option<WireReference>,
	#[serde(default)]
	pub linked_txn: Vec<WireLink>,
	#[serde(default)]
	pub bill_email: Option<WireEmail>,
	#[serde(default)]
	pub private_note: Option<String>,
	#[serde(default, rename = "status")]
	pub status: Option<SmolStr>,
	pub meta_data: WireMeta,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub(crate) struct WireTaxDetail {
	pub total_tax: WireDecimal,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireLink {
	pub txn_id: SmolStr,
	pub txn_type: SmolStr,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub(crate) struct WireEmail {
	pub address: Option<SmolStr>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireLine {
	#[serde(default)]
	pub description: Option<String>,
	#[serde(default)]
	pub amount: WireDecimal,
	#[serde(default)]
	pub detail_type: SmolStr,
	#[serde(
		default,
		alias = "SalesItemLineDetail",
		alias = "ItemBasedExpenseLineDetail",
		alias = "AccountBasedExpenseLineDetail"
	)]
	pub detail: Option<WireLineDetail>,
	/// The lines of a bundle, which it only sums.
	#[serde(default)]
	pub group_line_detail: Option<WireGroup>,
	/// What a payment's line pays.
	#[serde(default)]
	pub linked_txn: Vec<WireLink>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireGroup {
	#[serde(default)]
	pub line: Vec<WireLine>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub(crate) struct WireLineDetail {
	pub item_ref: Option<WireReference>,
	pub account_ref: Option<WireReference>,
	pub unit_price: Option<WireDecimal>,
	pub qty: Option<WireDecimal>,
	pub tax_code_ref: Option<WireReference>,
	pub tax_inclusive_amt: Option<WireDecimal>,
}

/// A payment of invoices or of bills.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WirePayment {
	pub id: SmolStr,
	pub sync_token: SmolStr,
	pub txn_date: Date,
	#[serde(default)]
	pub line: Vec<WireLine>,
	#[serde(default)]
	pub currency_ref: Option<WireReference>,
	#[serde(default, rename = "status")]
	pub status: Option<SmolStr>,
	pub meta_data: WireMeta,
}

/// A customer or a vendor.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireContact {
	pub id: SmolStr,
	#[serde(default)]
	pub given_name: Option<SmolStr>,
	#[serde(default)]
	pub family_name: Option<SmolStr>,
	pub display_name: SmolStr,
	#[serde(default)]
	pub company_name: Option<SmolStr>,
	#[serde(default)]
	pub primary_email_addr: Option<WireEmail>,
	#[serde(default)]
	pub primary_phone: Option<WirePhone>,
	#[serde(default = "WireContact::active")]
	pub active: bool,
	pub meta_data: WireMeta,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub(crate) struct WirePhone {
	pub free_form_number: Option<SmolStr>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireAccount {
	pub id: SmolStr,
	pub name: SmolStr,
	#[serde(default)]
	pub classification: Option<SmolStr>,
	#[serde(default)]
	pub account_type: Option<SmolStr>,
	#[serde(default = "WireContact::active")]
	pub active: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireItem {
	pub id: SmolStr,
	pub name: SmolStr,
	#[serde(default, rename = "Type")]
	pub kind: Option<SmolStr>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireTaxCode {
	pub id: SmolStr,
	pub name: SmolStr,
	#[serde(default)]
	pub sales_tax_rate_list: WireRateList,
	#[serde(default)]
	pub purchase_tax_rate_list: WireRateList,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub(crate) struct WireRateList {
	pub tax_rate_detail: Vec<WireRateDetail>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireRateDetail {
	pub tax_rate_ref: WireReference,
	#[serde(default)]
	pub tax_type_applicable: Option<SmolStr>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireTaxRate {
	pub id: SmolStr,
	#[serde(default)]
	pub rate_value: WireDecimal,
}

#[derive(Deserialize)]
pub(crate) struct WireCompanyReply {
	#[serde(rename = "CompanyInfo")]
	pub company: WireCompany,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireCompany {
	pub company_name: SmolStr,
	#[serde(default)]
	pub country: Option<SmolStr>,
}

#[derive(Deserialize)]
pub(crate) struct WirePreferencesReply {
	#[serde(rename = "Preferences")]
	pub preferences: WirePreferences,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WirePreferences {
	#[serde(default)]
	pub accounting_info_prefs: WireAccountingPrefs,
	pub currency_prefs: WireCurrencyPrefs,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub(crate) struct WireAccountingPrefs {
	/// The last day of the books that are closed.
	pub book_close_date: Option<Date>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireCurrencyPrefs {
	pub home_currency: WireReference,
}

/// Whether `status` or a void's own mark says a record is void, `is_zeroed`
/// being whether its amounts are none.
fn is_void(
	status: Option<&SmolStr>,
	note: Option<&String>,
	is_zeroed: bool,
) -> bool {
	status.is_some_and(|status| status == "Voided")
		|| (is_zeroed
			&& note.is_some_and(|note| {
				note.trim_start().to_lowercase().starts_with("voided")
			}))
}

impl WireInvoice {
	pub fn currency(&self) -> Result<Option<Currency>> {
		self.currency_ref
			.as_ref()
			.map(|currency| Currency::parse(&currency.value))
			.transpose()
	}

	pub fn is_deleted(&self) -> bool {
		self.status
			.as_ref()
			.is_some_and(|status| status == "Deleted")
	}

	/// A void zeroes every amount and keeps the record, marked in its note.
	pub fn is_voided(&self) -> bool {
		is_void(
			self.status.as_ref(),
			self.private_note.as_ref(),
			self.total_amt.is_zero() && self.balance.is_zero(),
		)
	}

	/// Whether any of it was paid, by a payment or by a credit.
	pub fn has_payments(&self) -> bool {
		self.balance != self.total_amt
			|| self
				.linked_txn
				.iter()
				.any(|link| link.txn_type.contains("Payment"))
	}

	fn status(&self) -> InvoiceStatus {
		match self.balance.is_zero() {
			_ if self.is_voided() => InvoiceStatus::Voided,
			true => InvoiceStatus::Paid,
			false => InvoiceStatus::Open,
		}
	}

	/// `home` being the currency of one that names none.
	pub fn read(
		self,
		direction: InvoiceDirection,
		home: Currency,
	) -> Result<Invoice> {
		let currency = self.currency()?.unwrap_or(home);
		let status = self.status();
		let total_tax = self
			.txn_tax_detail
			.map(|detail| detail.total_tax)
			.unwrap_or_default();
		let lines = WireLine::flatten(self.line);
		let price_tax = match self.global_tax_calculation.as_deref() {
			Some("NotApplicable") => PriceTax::Untaxed,
			// told only where every line says what it was with its tax, its
			// prices being kept without
			Some("TaxInclusive")
				if lines.iter().all(WireLine::has_inclusive) =>
			{
				PriceTax::Included
			}
			Some(_) => PriceTax::Excluded,
			// never said in the United States
			None if total_tax.is_zero()
				&& lines.iter().all(|line| !line.is_taxed()) =>
			{
				PriceTax::Untaxed
			}
			None => PriceTax::Excluded,
		};
		Invoice {
			invoice: InvoiceRef {
				direction,
				id: InvoiceId::parse(&self.id)?,
			},
			number: self.doc_number.filter(|number| !number.is_empty()),
			contact: ContactFamily::of(direction)
				.contact(&self.contact.value)?,
			contact_name: self.contact.name.unwrap_or(self.contact.value),
			status,
			dated: self.txn_date,
			due: self.due_date,
			price_tax,
			lines: lines
				.into_iter()
				.map(|line| line.read(price_tax, currency))
				.collect::<Result<Vec<_>>>()?,
			total_tax: total_tax.0.to_money(currency)?,
			total: self.total_amt.0.to_money(currency)?,
			amount_due: self.balance.0.to_money(currency)?,
			updated: self.meta_data.last_updated_time.0,
		}
		.xok()
	}
}

impl WireLine {
	/// The lines a person wrote, those of a bundle in its place, leaving out
	/// subtotals and discounts.
	fn flatten(lines: Vec<Self>) -> Vec<Self> {
		lines
			.into_iter()
			.flat_map(|line| match line.group_line_detail {
				Some(group) => Self::flatten(group.line),
				None => vec![line],
			})
			.filter(|line| {
				line.detail.is_some() || line.detail_type == "DescriptionOnly"
			})
			.collect()
	}

	/// Whether it says what it is with its tax, as text need not.
	fn has_inclusive(&self) -> bool {
		self.detail
			.as_ref()
			.is_none_or(|detail| detail.tax_inclusive_amt.is_some())
	}

	fn is_taxed(&self) -> bool {
		self.detail
			.as_ref()
			.and_then(|detail| detail.tax_code_ref.as_ref())
			.is_some_and(|code| code.value != UsTaxCode::NON)
	}

	fn read(
		self,
		price_tax: PriceTax,
		currency: Currency,
	) -> Result<InvoiceLine> {
		let description = self.description.unwrap_or_default();
		let price = |amount| UnitPrice { amount, currency };
		let Some(detail) = self.detail else {
			return InvoiceLine {
				description,
				quantity: default(),
				unit_price: price(default()),
				booking: None,
				tax_code: None,
			}
			.xok();
		};
		// 1. what the line comes to, as its prices are told
		let included = detail
			.tax_inclusive_amt
			.filter(|_| price_tax == PriceTax::Included);
		let amount = included.unwrap_or(self.amount).0;
		// 2. what it is booked to, an account's line keeping no quantity
		let (description, quantity, unit_price, booking) =
			match (detail.item_ref, detail.account_ref) {
				(Some(item), _) => {
					let quantity =
						detail.qty.map_or(LineNote::ONE, |qty| qty.0);
					let unit_price = match (included, detail.unit_price) {
						(None, Some(unit_price)) => unit_price.0,
						_ if quantity == Decimal::default() => default(),
						_ => WireDecimal::divide(amount, quantity)?,
					};
					let id = LedgerItemId::parse(&item.value)?;
					(
						description,
						quantity,
						unit_price,
						Some(LineBooking::Item(id)),
					)
				}
				(None, account) => {
					let note = LineNote::read(description, amount, currency);
					let booking = account
						.map(|account| {
							LedgerAccountId::parse(&account.value)
								.map(LineBooking::Account)
						})
						.transpose()?;
					(note.description, note.quantity, note.unit_price, booking)
				}
			};
		InvoiceLine {
			description,
			quantity,
			unit_price: price(unit_price),
			booking,
			tax_code: detail
				.tax_code_ref
				.filter(|_| price_tax != PriceTax::Untaxed)
				.map(|code| TaxCodeId::parse(&code.value))
				.transpose()?,
		}
		.xok()
	}
}

/// The two codes a line takes in the United States, where the tax itself is
/// worked out from the customer's address.
pub(crate) struct UsTaxCode;

impl UsTaxCode {
	pub const TAX: &'static str = "TAX";
	pub const NON: &'static str = "NON";
}

/// A line booked to an account, which keeps an amount and neither a quantity
/// nor a price, so both are written after its description, ie
/// `Ribbon (2 x 12.5)`, and read back where they still come to its amount.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LineNote {
	pub description: String,
	pub quantity: Decimal,
	pub unit_price: Decimal,
}

impl LineNote {
	const ONE: Decimal = Decimal::from_millionths(1_000_000);

	/// The description to send, `amount` being what the line comes to.
	pub fn write(&self, amount: Decimal) -> String {
		if self.quantity == Self::ONE && self.unit_price == amount {
			return self.description.clone();
		}
		let note = format!("({} x {})", self.quantity, self.unit_price);
		match self.description.is_empty() {
			true => note,
			false => format!("{} {note}", self.description),
		}
	}

	pub fn read(
		description: String,
		amount: Decimal,
		currency: Currency,
	) -> Self {
		Self::split(&description, amount, currency).unwrap_or(Self {
			description,
			quantity: Self::ONE,
			unit_price: amount,
		})
	}

	fn split(
		description: &str,
		amount: Decimal,
		currency: Currency,
	) -> Option<Self> {
		let (text, note) = description.strip_suffix(')')?.rsplit_once('(')?;
		let (quantity, unit_price) = note.split_once(" x ")?;
		let note = Self {
			description: text.strip_suffix(' ').unwrap_or(text).into(),
			quantity: Decimal::parse(quantity).ok()?,
			unit_price: Decimal::parse(unit_price).ok()?,
		};
		let comes_to = UnitPrice {
			amount: note.unit_price,
			currency,
		}
		.times(note.quantity)
		.ok()?;
		(Decimal::from(comes_to) == amount).then_some(note)
	}
}

impl WirePayment {
	/// `None` where it pays no invoice, ie one void or one kept as credit.
	pub fn read(
		self,
		direction: InvoiceDirection,
		home: Currency,
	) -> Result<Option<LedgerPayment>> {
		let is_ended = self
			.status
			.as_ref()
			.is_some_and(|status| status == "Deleted" || status == "Voided");
		if is_ended {
			return None.xok();
		}
		let currency = match &self.currency_ref {
			Some(currency) => Currency::parse(&currency.value)?,
			None => home,
		};
		let applied = self
			.line
			.iter()
			.filter(|line| !line.amount.is_zero())
			.filter_map(|line| {
				let link = line
					.linked_txn
					.iter()
					.find(|link| link.txn_type == direction.entity())?;
				Some((line.amount, &link.txn_id))
			})
			.map(|(amount, id)| {
				AppliedPayment {
					invoice: InvoiceRef {
						direction,
						id: InvoiceId::parse(id)?,
					},
					amount: amount.0.to_money(currency)?,
				}
				.xok()
			})
			.collect::<Result<Vec<_>>>()?;
		if applied.is_empty() {
			return None.xok();
		}
		LedgerPayment {
			payment: LedgerPaymentRef {
				direction,
				id: LedgerPaymentId::parse(&self.id)?,
			},
			paid: self.txn_date,
			applied,
		}
		.xsome()
		.xok()
	}
}

impl WireContact {
	/// What a record that does not say is.
	fn active() -> bool { true }

	pub fn read(self, family: ContactFamily) -> Result<Contact> {
		let held = |text: Option<SmolStr>| text.filter(|text| !text.is_empty());
		Contact {
			id: family.contact(&self.id)?,
			details: ContactDetails {
				given_name: held(self.given_name),
				family_name: held(self.family_name),
				display_name: held(Some(self.display_name)),
				email: held(
					self.primary_email_addr.and_then(|email| email.address),
				),
				phone: held(
					self.primary_phone.and_then(|phone| phone.free_form_number),
				),
				company_name: held(self.company_name),
				custom_fields: default(),
			},
			archived: !self.active,
			updated: Some(self.meta_data.last_updated_time.0),
		}
		.xok()
	}
}

impl WireAccount {
	pub fn is_card(&self) -> bool {
		self.account_type
			.as_ref()
			.is_some_and(|kind| kind == "Credit Card")
	}

	pub fn read(self) -> Result<LedgerAccount> {
		LedgerAccount {
			id: LedgerAccountId::parse(&self.id)?,
			name: self.name,
			class: match self.classification.as_deref() {
				Some("Asset") => AccountClass::Asset,
				Some("Liability") => AccountClass::Liability,
				Some("Equity") => AccountClass::Equity,
				Some("Revenue") => AccountClass::Income,
				Some("Expense") => AccountClass::Expense,
				other => {
					AccountClass::Unknown(other.unwrap_or_default().into())
				}
			},
			active: self.active,
		}
		.xok()
	}
}

impl WireItem {
	/// Whether a line may name it, as none may a heading or a bundle.
	pub fn is_sold(&self) -> bool {
		!matches!(self.kind.as_deref(), Some("Category" | "Group"))
	}

	pub fn read(self) -> Result<LedgerItem> {
		LedgerItem {
			id: LedgerItemId::parse(&self.id)?,
			name: self.name,
		}
		.xok()
	}
}

impl WireTaxCode {
	pub fn read(self) -> Result<TaxCode> {
		TaxCode {
			id: TaxCodeId::parse(&self.id)?,
			name: self.name,
		}
		.xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::json;

	fn decimal(text: &str) -> Decimal { Decimal::parse(text).unwrap() }

	/// A price is kept to seven places, one more than is held here.
	#[beet::test]
	fn reads_a_seventh_place() {
		for (sent, held) in [
			(json!(37.375), "37.375"),
			(json!(37.3749999), "37.375"),
			(json!(1234567890123.45), "1234567890123.45"),
			(json!("12.5"), "12.5"),
		] {
			serde_json::from_value::<WireDecimal>(sent)
				.unwrap()
				.0
				.xpect_eq(decimal(held));
		}
		serde_json::from_value::<WireDecimal>(json!("some")).unwrap_err();
	}

	#[beet::test]
	fn notes_what_an_account_line_cannot_keep() {
		let currency = Currency::parse("USD").unwrap();
		let round = |description: &str, quantity: &str, price: &str| {
			let note = LineNote {
				description: description.into(),
				quantity: decimal(quantity),
				unit_price: decimal(price),
			};
			let amount = UnitPrice {
				amount: note.unit_price,
				currency,
			}
			.times(note.quantity)
			.unwrap();
			let sent = note.write(amount.into());
			LineNote::read(sent.clone(), amount.into(), currency)
				.xpect_eq(note);
			sent
		};
		round("Ribbon", "1", "25").xpect_eq("Ribbon");
		round("Ribbon", "2", "12.5").xpect_eq("Ribbon (2 x 12.5)");
		round("", "3", "4").xpect_eq("(3 x 4)");
		round("Ribbon (red)", "1", "0.125")
			.xpect_eq("Ribbon (red) (1 x 0.125)");
		// one whose amount was since changed is only text
		LineNote::read("Ribbon (2 x 12.5)".into(), decimal("30"), currency)
			.xpect_eq(LineNote {
				description: "Ribbon (2 x 12.5)".into(),
				quantity: decimal("1"),
				unit_price: decimal("30"),
			});
	}
}
