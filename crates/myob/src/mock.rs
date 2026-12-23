//! [`MockMyob`], a company file at MYOB, and the suites run over it.
//!
//! Written from MYOB's own
//! [documentation](https://developer.myob.com/apis/business/v2/): the tables of
//! fields of each endpoint, its examples, and the
//! [errors](https://developer.myob.com/apis/business/api-overview/error-messages/)
//! listed by what brings each on. What a write answers, which the documentation
//! leaves out, is by MYOB's own
//! [SDK](https://github.com/MYOB-Technology/AccountRight_Live_API_.Net_SDK).
//! Where a table and MYOB's
//! [recorded answers](https://accountrightapi.myob.cloud/) differ, ie on where
//! the preferences keep the terms of a sale and whether a bill says when it
//! changed, the answers are followed.
use crate::prelude::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

const FILE: &str = "770ed441-0abb-4832-bd2b-2032d035656e";
const BASE: &str = "/accountright";
const CLIENT: &str = "mock-key";
const CUSTOMER: &str = "c0000000-0000-4000-8000-000000000001";
/// One no longer in use.
const RETIRED: &str = "c0000000-0000-4000-8000-00000000ffff";
const SUPPLIER: &str = "d0000000-0000-4000-8000-000000000001";
/// Two accounts a line is booked to, the bank, and a heading over them.
const SALES: &str = "ebd06280-af70-4bed-97c6-7451a454ad85";
const COSTS: &str = "7d05a53d-613d-4eb2-a2fc-dcb6adb80b80";
const BANK: &str = "bd9e85e0-0478-433d-ae9f-0b3c4f04bfe4";
const HEADING: &str = "bd9e85e0-0478-433d-ae9f-0b3c4f04ffff";
const HOUR: &str = "3a1c6f0e-6cc4-4a0b-8b0a-7c1f3f1b2a55";
const GST: &str = "38a37ae8-565c-46f8-ad4a-2a87069607f8";
const NOT_REPORTED: &str = "f36deb71-db94-435a-ab13-4b9ff5f48f5d";
const DOLLAR: &str = "a524972e-97d0-41cb-9b27-6ba8eb25f55a";
/// How many of each make three pages of 400.
const MANY: usize = 805;

/// A clone is the same company file.
#[derive(Clone, Default)]
struct MockMyob(Arc<Mutex<MockFile>>);

/// What the file holds, each record as it is answered.
struct MockFile {
	invoices: Vec<MockDocument>,
	bills: Vec<MockDocument>,
	receipts: Vec<Json>,
	outlays: Vec<Json>,
	customers: Vec<Json>,
	suppliers: Vec<Json>,
	/// The invoice of each email sent, and what it was sent with.
	emails: Vec<(String, Json)>,
	/// The login of the file each request came with.
	logins: Vec<Option<String>>,
	/// A change made by another as the next contact is written.
	is_raced: usize,
	/// How many ids and versions have been made.
	made: usize,
}

/// An invoice or a bill and the layout it is kept under.
#[derive(Clone)]
struct MockDocument {
	layout: &'static str,
	/// When it was entered, which a bill alone does not say itself.
	posted: Timestamp,
	body: Json,
}

/// What a refused request answers.
struct Refused(StatusCode, Json);

type Answer = std::result::Result<Response, Refused>;

impl Refused {
	/// One of the errors listed.
	fn error(name: &str, message: &str, path: &str, code: &str) -> Self {
		Self(
			StatusCode::BAD_REQUEST,
			json!({
				"Name": name,
				"Message": message,
				"AdditionalDetails": path,
				"ErrorCode": code,
				"Severity": "Error",
			}),
		)
	}

	fn required(path: &str) -> Self {
		Self::error("Required", &format!("{path} is required"), path, "100")
	}

	fn unknown(path: &str) -> Self {
		Self::error("NotFound", &format!("{path} is not found"), path, "150")
	}

	/// The request itself could not be read.
	fn unread(message: &str) -> Self {
		Self::error("SerializationError", message, "", "50")
	}

	fn not_found() -> Self {
		Self(StatusCode::NOT_FOUND, json!({ "Message": "Not found" }))
	}
}

/// A time as every example writes one.
fn wire_time(time: Timestamp) -> String {
	time.format_iso8601().trim_end_matches('Z').to_string()
}

fn decimal(value: &Json) -> Option<Decimal> {
	serde_json::from_value(value.clone()).ok()
}

fn millionths(value: &Json) -> i128 {
	decimal(value).unwrap_or_default().millionths()
}

/// To the cent, half away from zero.
fn cents(millionths: i128) -> i128 {
	let cent = 10_000;
	(millionths + cent / 2 * millionths.signum()) / cent * cent
}

fn amount(millionths: i128) -> Json {
	json!(Decimal::from_millionths(millionths))
}

/// Refuse a field of `body` that no table of its endpoint has.
fn only(body: &Json, allowed: &[&str]) -> std::result::Result<(), Refused> {
	match body.as_object() {
		Some(fields) => match fields
			.keys()
			.find(|field| !allowed.contains(&field.as_str()))
		{
			Some(field) => {
				Err(Refused::unread(&format!("there is no `{field}`")))
			}
			None => Ok(()),
		},
		None => Err(Refused::unread("no object")),
	}
}

/// A filter, by
/// [retrieving data](https://developer.myob.com/apis/business/api-overview/retrieving-data/),
/// over a record as it is answered. One naming a field no record has is
/// refused.
struct MockFilter<'a> {
	rest: &'a str,
	record: &'a Json,
}

impl MockFilter<'_> {
	fn holds(
		filter: &str,
		record: &Json,
	) -> std::result::Result<bool, Refused> {
		let mut this = MockFilter {
			rest: filter,
			record,
		};
		let holds = this.any()?;
		match this.rest.trim().is_empty() {
			true => Ok(holds),
			false => Err(Refused::unread("the filter goes on")),
		}
	}

	/// Take `word` where it is next.
	fn take(&mut self, word: &str) -> bool {
		match self.rest.trim_start().strip_prefix(word) {
			Some(rest) => {
				self.rest = rest;
				true
			}
			None => false,
		}
	}

	fn any(&mut self) -> std::result::Result<bool, Refused> {
		let mut holds = self.all()?;
		while self.take("or ") {
			holds |= self.all()?;
		}
		Ok(holds)
	}

	fn all(&mut self) -> std::result::Result<bool, Refused> {
		let mut holds = self.one()?;
		while self.take("and ") {
			holds &= self.one()?;
		}
		Ok(holds)
	}

	fn one(&mut self) -> std::result::Result<bool, Refused> {
		if self.take("(") {
			let holds = self.any()?;
			return match self.take(")") {
				true => Ok(holds),
				false => Err(Refused::unread("the filter lacks a `)`")),
			};
		}
		let mut words = self.rest.trim_start().splitn(3, ' ');
		let (Some(path), Some(verb), Some(rest)) =
			(words.next(), words.next(), words.next())
		else {
			return Err(Refused::unread("the filter compares nothing"));
		};
		// a kind of value, and it in quotes
		let (kind, rest) = rest
			.split_once('\'')
			.ok_or_else(|| Refused::unread("the filter quotes nothing"))?;
		let mut value = String::new();
		let mut chars = rest.char_indices().peekable();
		let end = loop {
			match chars.next() {
				Some((_, '\''))
					if chars.peek().is_some_and(|(_, next)| *next == '\'') =>
				{
					chars.next();
					value.push('\'');
				}
				Some((index, '\'')) => break index + 1,
				Some((_, char)) => value.push(char),
				None => return Err(Refused::unread("a quote is not closed")),
			}
		};
		self.rest = &rest[end..];
		let is_kind = match path.rsplit('/').next().unwrap_or_default() {
			"UID" => kind == "guid",
			"Date" | "DatePosted" | "LastModified" => kind == "datetime",
			_ => kind.is_empty(),
		};
		if !is_kind {
			return Err(Refused::unread("a value is of another kind"));
		}
		let held = self
			.record
			.pointer(&format!("/{path}"))
			.ok_or_else(|| Refused::unread(&format!("there is no `{path}`")))?
			.as_str();
		match verb {
			"eq" => Ok(held == Some(value.as_str())),
			// both written alike, so in order as text
			"ge" => Ok(held.is_some_and(|held| held >= value.as_str())),
			_ => Err(Refused::unread("the filter has no such verb")),
		}
	}
}

impl Default for MockFile {
	fn default() -> Self {
		let hours = |hours: usize| {
			Timestamp::now() - Duration::from_secs(hours as u64 * 60 * 60)
		};
		let mut this = Self {
			invoices: default(),
			bills: default(),
			receipts: default(),
			outlays: default(),
			customers: default(),
			suppliers: default(),
			emails: default(),
			logins: default(),
			is_raced: 0,
			made: 0,
		};
		// 1. customers enough for three pages, every tenth a company, and one
		// no longer in use
		for index in 1..=MANY {
			let uid = format!("c0000000-0000-4000-8000-{index:012x}");
			let mut card = this.card(&uid, "Contact/Customer", hours(index));
			match index % 10 {
				0 => card["CompanyName"] = json!(format!("Gateway {index}")),
				_ => {
					card["IsIndividual"] = json!(true);
					card["FirstName"] = json!("Person");
					card["LastName"] = json!(format!("Number{index}"));
				}
			}
			card["Addresses"] = json!([
				{ "Location": 2, "Email": "elsewhere@example.com" },
				{
					"Location": 1,
					"Phone1": "02 5550 1234",
					"Email": format!("Person{index}@Example.com"),
				},
			]);
			this.customers.push(card);
		}
		let mut retired = this.card(RETIRED, "Contact/Customer", hours(900));
		retired["CompanyName"] = json!("Long Gone");
		retired["IsActive"] = json!(false);
		this.customers.push(retired);
		for (index, name) in
			["Ridgeway Paper", "Harbor Power"].iter().enumerate()
		{
			let uid = format!("d0000000-0000-4000-8000-{:012x}", index + 1);
			let mut card = this.card(&uid, "Contact/Supplier", hours(index));
			card["CompanyName"] = json!(name);
			this.suppliers.push(card);
		}
		// 2. invoices of every layout, the first page of one full and more
		for index in 1..=405 {
			let layout = match index {
				2 => "Item",
				3 => "Professional",
				4 => "TimeBilling",
				5 => "Miscellaneous",
				_ => "Service",
			};
			let contact = match index {
				1 | 2 => CUSTOMER.to_string(),
				index => format!("c0000000-0000-4000-8000-{index:012x}"),
			};
			let mut invoice = this.document(
				InvoiceDirection::Receivable,
				layout,
				json!({
					"Date": "2026-03-01T00:00:00",
					"Customer": { "UID": contact },
					"Terms": {
						"PaymentIsDue": "InAGivenNumberOfDays",
						"BalanceDueDate": 30,
					},
					"Lines": [Self::first_line(layout, SALES)],
				}),
			);
			invoice.body["LastModified"] = json!(wire_time(hours(index)));
			this.invoices.push(invoice);
		}
		// 3. bills, dated apart since nothing says when one changed
		for (index, layout) in ["Service", "Item", "Service", "Professional"]
			.into_iter()
			.enumerate()
		{
			let bill = this.document(
				InvoiceDirection::Payable,
				layout,
				json!({
					"Date": format!("2026-03-{:02}T12:00:00", 5 * (index + 1)),
					"SupplierInvoiceNumber": format!("BILL-{index}"),
					"Supplier": { "UID": match index {
						0 | 1 => SUPPLIER,
						_ => "d0000000-0000-4000-8000-000000000002",
					} },
					"Lines": [Self::first_line(layout, COSTS)],
				}),
			);
			this.bills.push(MockDocument {
				posted: hours(48),
				..bill
			});
		}
		// 4. a receivable paid in full and one in part, and a bill paid
		for (is_sale, index, amount) in
			[(true, 0, 44), (true, 5, 10), (false, 0, 44)]
		{
			let sent = this.first_payment(is_sale, index, amount);
			let paid = match is_sale {
				true => this.receive(sent),
				false => this.pay(sent),
			};
			paid.ok().unwrap();
		}
		this
	}
}

impl MockFile {
	/// The last day the books are closed on, a day before the documentation's
	/// `LockPeriodPriorTo`.
	fn closed() -> Date { Date::from_civil(2013, 6, 30).unwrap() }

	fn id(&mut self, letter: &str) -> String {
		self.made += 1;
		format!("{letter}0000000-0000-4000-8000-{:012x}", self.made)
	}

	fn version(&mut self) -> Json {
		self.made += 1;
		json!(format!("-{}", 2085166627472539648u64 + self.made as u64))
	}

	fn uri(path: &str, uid: &str) -> Json {
		json!(format!("https://api.myob.com{BASE}/{FILE}/{path}/{uid}"))
	}

	/// The documentation's example of a card, with nothing filled in.
	fn card(&mut self, uid: &str, path: &str, modified: Timestamp) -> Json {
		json!({
			"UID": uid,
			"CompanyName": null,
			"LastName": null,
			"FirstName": null,
			"IsIndividual": false,
			"DisplayID": "*None",
			"IsActive": true,
			"Addresses": null,
			"Notes": "",
			"CustomField1": null,
			"SellingDetails": {
				"SaleLayout": "NoDefault",
				"InvoiceDelivery": "Print",
				"TaxCode": { "UID": GST, "Code": "GST" },
				"FreightTaxCode": { "UID": GST, "Code": "GST" },
			},
			"ForeignCurrency": null,
			"LastModified": wire_time(modified),
			"URI": Self::uri(path, uid),
			"RowVersion": self.version(),
		})
	}

	/// Forty dollars before tax, as each layout has a line.
	fn first_line(layout: &str, account: &str) -> Json {
		let quantity = match account {
			COSTS => "BillQuantity",
			_ => "ShipQuantity",
		};
		let mut line = json!({
			"Type": "Transaction",
			"Description": "Consulting",
			"Total": 40,
			"TaxCode": { "UID": GST },
		});
		match layout {
			"Item" => {
				line["Item"] = json!({ "UID": HOUR });
				line[quantity] = json!(4);
				line["UnitPrice"] = json!(10);
			}
			"TimeBilling" => {
				line["Hours"] = json!(0.5);
				line["Rate"] = json!(80);
			}
			_ => line["Account"] = json!({ "UID": account }),
		}
		line
	}

	fn first_payment(&self, is_sale: bool, index: usize, amount: i64) -> Json {
		match is_sale {
			true => json!({
				"DepositTo": "Account",
				"Account": { "UID": BANK },
				"Customer": self.invoices[index].body["Customer"],
				"Date": "2026-03-20T00:00:00",
				"AmountReceived": amount,
				"Invoices": [{
					"UID": self.invoices[index].body["UID"],
					"Type": "Invoice",
					"AmountApplied": amount,
				}],
			}),
			false => json!({
				"PayFrom": "Account",
				"Account": { "UID": BANK },
				"Supplier": self.bills[index].body["Supplier"],
				"Date": "2026-03-20T00:00:00",
				"AmountPaid": amount,
				"Lines": [{
					"Purchase": { "UID": self.bills[index].body["UID"] },
					"Type": "Bill",
					"AmountApplied": amount,
				}],
			}),
		}
	}

	// ---- how each is written out ----

	/// The document `sent` makes, its amounts worked out as MYOB does.
	fn document(
		&mut self,
		direction: InvoiceDirection,
		layout: &'static str,
		sent: Json,
	) -> MockDocument {
		let is_sale = direction == InvoiceDirection::Receivable;
		let (party, contacts, path) = match is_sale {
			true => ("Customer", &self.customers, "Sale/Invoice"),
			false => ("Supplier", &self.suppliers, "Purchase/Bill"),
		};
		let name = contacts
			.iter()
			.find(|card| card["UID"] == sent[party]["UID"])
			.map(|card| match card["IsIndividual"].as_bool() {
				Some(true) => json!(format!(
					"{} {}",
					card["FirstName"].as_str().unwrap_or_default(),
					card["LastName"].as_str().unwrap_or_default()
				)),
				_ => card["CompanyName"].clone(),
			});
		let uid = self.id("a");
		let is_inclusive = sent["IsTaxInclusive"] == json!(true);
		// 1. a tenth on top of each line, or within it, where its code has one
		let mut lines = sent["Lines"].as_array().cloned().unwrap_or_default();
		let (mut sum, mut tax) = (0, 0);
		for (index, line) in lines.iter_mut().enumerate() {
			let total = millionths(&line["Total"]);
			let is_taxed = line["TaxCode"]["UID"] == json!(GST);
			sum += total;
			tax += match (is_taxed, is_inclusive) {
				(false, _) => 0,
				(true, true) => cents(total / 11),
				(true, false) => cents(total / 10),
			};
			line["RowID"] = json!(index);
			line["RowVersion"] = self.version();
			line["TaxCode"]["Code"] = json!(match is_taxed {
				true => "GST",
				false => "N-T",
			});
			// the table of a service has both, whole where neither was sent
			if layout == "Service" && line.get("UnitCount").is_none() {
				line["UnitCount"] = json!(null);
				line["UnitPrice"] = json!(null);
			}
		}
		let total = match is_inclusive {
			true => sum,
			false => sum + tax,
		};
		// 2. when it falls due
		let date = sent["Date"].as_str().unwrap_or_default();
		let day = Date::parse(&date[..10]).unwrap();
		let mut terms = sent["Terms"].clone();
		if let Some(days) = terms["BalanceDueDate"].as_i64() {
			terms["DueDate"] =
				json!(format!("{}T00:00:00", day.add_days(days)));
		}
		let quoted = format!("{:08}", self.made);
		let mut body = json!({
			"UID": uid,
			"Number": sent["Number"].as_str().unwrap_or(&quoted),
			"Date": date,
			(party): {
				"UID": sent[party]["UID"],
				"Name": name,
				"DisplayID": "*None",
				"URI": null,
			},
			"Terms": terms,
			"IsTaxInclusive": is_inclusive,
			"Lines": lines,
			"Subtotal": amount(sum),
			"Freight": 0,
			"FreightForeign": null,
			"TotalTax": amount(tax),
			"TotalTaxForeign": null,
			"TotalAmount": amount(total),
			"TotalAmountForeign": null,
			"BalanceDueAmount": amount(total),
			"BalanceDueAmountForeign": null,
			"Status": "Open",
			"ForeignCurrency": null,
			"URI": Self::uri(&format!("{path}/{layout}"), &uid),
			"RowVersion": self.version(),
		});
		match is_sale {
			true => body["LastModified"] = json!(wire_time(Timestamp::now())),
			// the page of bills has no time of a change
			false => {
				body["SupplierInvoiceNumber"] =
					sent["SupplierInvoiceNumber"].clone();
				body["AppliedToDate"] = json!(0);
			}
		}
		MockDocument {
			layout,
			posted: Timestamp::now(),
			body,
		}
	}

	/// Those of a side in the list of `path`, each as that list has it.
	fn documents(
		documents: &[MockDocument],
		rest: &str,
		kind: &str,
	) -> Vec<Json> {
		documents
			.iter()
			.filter(|document| rest.is_empty() || document.layout == rest)
			.map(|document| {
				let mut body = document.body.clone();
				if rest.is_empty()
					&& let Some(fields) = body.as_object_mut()
				{
					fields.remove("Lines");
					body[kind] = json!(document.layout);
				}
				body
			})
			.collect()
	}

	fn preferences() -> Json {
		let code = json!({ "UID": GST, "Code": "GST" });
		json!({
			"System": {
				"CategoryTracking": "Off",
				"TransactionsCannotBeChangedMustBeReversed": false,
				"LockPeriodPriorTo": "2013-07-01T00:00:00",
			},
			"ReportsAndForms": {
				"EmailDefaults": { "Sales": { "Invoice": {
					"Subject": "Invoice",
					"Message": "Please find the invoice enclosed.",
					"IncludeNumberInSubject": true,
				} }, "CompanySendEmailProfile": {
					"OnlineEmailingEnabled": true,
					"FromName": "Gateway Motors",
					"ReplyToEmail": "accounts@example.com",
				} },
			},
			"Sales": { "Terms": {
				"PaymentIsDue": "DayOfMonthAfterEOM",
				"BalanceDueDate": 30,
				"TaxCode": code,
				"FreightTaxCode": code,
			} },
			"RowVersion": "-3991596644733812736",
		})
	}

	/// An entry for each document, and for each payment to a supplier.
	fn journal(&self) -> Vec<Json> {
		let entry = |journal: &str, kind: &str, uid: &Json, posted: String| {
			json!({
				"UID": uid,
				"DisplayID": "PJ000001",
				"JournalType": journal,
				"SourceTransaction": {
					"UID": uid,
					"TransactionType": kind,
					"URI": null,
				},
				"DateOccurred": "2026-03-01T00:00:00",
				"DatePosted": posted,
				"Lines": [],
			})
		};
		let side = |documents: &[MockDocument], journal: &str, kind: &str| {
			documents
				.iter()
				.map(|held| {
					let posted = wire_time(held.posted);
					entry(journal, kind, &held.body["UID"], posted)
				})
				.collect::<Vec<_>>()
		};
		let mut entries = side(&self.invoices, "Sale", "Invoice");
		entries.extend(side(&self.bills, "Purchase", "Bill"));
		entries.push(entry(
			"Purchase",
			"DebitSettlement",
			&json!(DOLLAR),
			wire_time(Timestamp::now()),
		));
		entries
	}

	fn accounts() -> Vec<Json> {
		[
			(HEADING, "Assets", "1-0000", "Asset", true),
			(BANK, "Business Bank Account", "1-1110", "Asset", false),
			(SALES, "Sales Income", "4-1100", "Income", false),
			(COSTS, "Purchases", "5-1100", "CostOfSales", false),
		]
		.map(|(uid, name, code, class, is_header)| {
			json!({
				"UID": uid,
				"Name": name,
				"DisplayID": code,
				"Classification": class,
				"IsActive": true,
				"IsHeader": is_header,
				"LastModified": "1753-01-01T00:00:00",
			})
		})
		.to_vec()
	}

	fn tax_codes() -> Vec<Json> {
		[
			(GST, "GST", "Goods & Services Tax", 10),
			(NOT_REPORTED, "N-T", "Not Reportable", 0),
		]
		.map(|(uid, code, description, rate)| {
			json!({
				"UID": uid,
				"Code": code,
				"Description": description,
				"Type": "GST_VAT",
				"Rate": rate,
			})
		})
		.to_vec()
	}

	fn items() -> Vec<Json> {
		vec![json!({
			"UID": HOUR,
			"Number": "HOUR",
			"Name": "An hour's work",
			"IsActive": true,
			"IsBought": true,
			"IsSold": true,
		})]
	}

	// ---- what is asked ----

	/// Every record of the list at `path`.
	fn list(&self, path: &str) -> Option<Vec<Json>> {
		let side = |prefix: &str| {
			path.strip_prefix(prefix)
				.map(|rest| rest.trim_start_matches('/').to_string())
		};
		if let Some(rest) = side("Sale/Invoice") {
			return Self::documents(&self.invoices, &rest, "InvoiceType")
				.xsome();
		}
		if let Some(rest) = side("Purchase/Bill") {
			return Self::documents(&self.bills, &rest, "BillType").xsome();
		}
		match path {
			"Sale/CustomerPayment" => self.receipts.clone(),
			"Purchase/SupplierPayment" => self.outlays.clone(),
			"Contact/Customer" => self.customers.clone(),
			"Contact/Supplier" => self.suppliers.clone(),
			"GeneralLedger/Account" => Self::accounts(),
			"GeneralLedger/TaxCode" => Self::tax_codes(),
			"GeneralLedger/JournalTransaction" => self.journal(),
			"Inventory/Item" => Self::items(),
			_ => return None,
		}
		.xsome()
	}

	/// A page of `records`, by `$filter`, `$skip` and `$top`.
	fn page(records: Vec<Json>, parts: &RequestParts) -> Answer {
		let number = |key: &str, or: usize| {
			parts
				.get_param(key)
				.map_or(Some(or), |number| number.parse::<usize>().ok())
				.ok_or_else(|| Refused::unread(key))
		};
		let (top, skip) = (number("$top", 400)?, number("$skip", 0)?);
		if top == 0 || top > 1000 || skip % top != 0 {
			return Err(Refused::unread("no such page"));
		}
		let mut held = Vec::new();
		for record in records {
			let holds = match parts.get_param("$filter") {
				Some(filter) => MockFilter::holds(filter, &record)?,
				None => true,
			};
			if holds {
				held.push(record);
			}
		}
		let count = held.len();
		let next = (skip + top < count).then(|| {
			format!(
				"https://api.myob.com{}?$top={top}&$skip={}",
				parts.path_string(),
				skip + top
			)
		});
		Self::ok(json!({
			"Items": held.into_iter().skip(skip).take(top).collect::<Vec<_>>(),
			"NextPageLink": next,
			"Count": count,
		}))
	}

	fn ok(body: Json) -> Answer {
		Ok(Response::from_status_body(
			StatusCode::OK,
			body.to_string(),
			MediaType::Json,
		))
	}

	/// What a write answers: its body where it was asked for, else its address
	/// alone.
	fn written(
		status: StatusCode,
		record: Json,
		parts: &RequestParts,
	) -> Answer {
		match parts.get_param("returnBody") {
			Some("true") => Ok(Response::from_status_body(
				status,
				record.to_string(),
				MediaType::Json,
			)),
			_ => Ok(Response::from_status(status)
				.with_header("location", record["URI"].as_str().unwrap_or(""))),
		}
	}

	// ---- what is written ----

	/// Whether the day of `sent` may be written on.
	fn open_day(sent: &Json) -> std::result::Result<(), Refused> {
		let day = sent["Date"]
			.as_str()
			.and_then(|date| Date::parse(date.get(..10)?).ok())
			.ok_or_else(|| Refused::required("Date"))?;
		match day <= Self::closed() {
			true => Err(Refused::error(
				"DateInLockedPeriod",
				"The date is in a locked period",
				"Date",
				"25009",
			)),
			false => Ok(()),
		}
	}

	/// Refuse where `link` names none of `records`.
	fn linked(
		link: &Json,
		records: &[Json],
		path: &str,
	) -> std::result::Result<(), Refused> {
		if link["UID"].is_null() {
			return Err(Refused::required(&format!("{path}.UID")));
		}
		match records.iter().any(|record| record["UID"] == link["UID"]) {
			true => Ok(()),
			false => Err(Refused::unknown(&format!("{path}.UID"))),
		}
	}

	/// By the tables of
	/// [a service sale](https://developer.myob.com/apis/business/v2/sale/invoice/invoice-service/)
	/// and its three siblings. A bill names a tax code for its freight too, by
	/// [a service bill](https://developer.myob.com/apis/business/v2/purchase/bill/bill-service/)
	/// and
	/// [an item bill](https://developer.myob.com/apis/business/v2/purchase/bill/bill-item/).
	fn enter(
		&mut self,
		direction: InvoiceDirection,
		layout: &str,
		sent: Json,
	) -> std::result::Result<Json, Refused> {
		let is_sale = direction == InvoiceDirection::Receivable;
		let layout = match layout {
			"Service" => "Service",
			"Item" => "Item",
			_ => return Err(Refused::not_found()),
		};
		let (party, contacts, quantity, own) = match is_sale {
			true => ("Customer", &self.customers, "ShipQuantity", [
				"Number",
				"InvoiceDeliveryStatus",
			]),
			false => ("Supplier", &self.suppliers, "BillQuantity", [
				"SupplierInvoiceNumber",
				"BillDeliveryStatus",
			]),
		};
		// 1. the document
		let mut allowed =
			vec!["Date", party, "Terms", "IsTaxInclusive", "Lines"];
		allowed.extend(own);
		if !is_sale {
			allowed.push("FreightTaxCode");
		}
		only(&sent, &allowed)?;
		Self::open_day(&sent)?;
		Self::linked(&sent[party], contacts, party)?;
		if !is_sale {
			let freight = &sent["FreightTaxCode"];
			Self::linked(freight, &Self::tax_codes(), "FreightTaxCode")?;
		}
		only(&sent["Terms"], &["PaymentIsDue", "BalanceDueDate"])?;
		if sent["Number"]
			.as_str()
			.is_some_and(|number| number.len() > 13)
		{
			return Err(Refused::unread("Number is too long"));
		}
		// 2. each of its lines
		let lines = sent["Lines"].as_array().cloned().unwrap_or_default();
		for (index, line) in lines.iter().enumerate() {
			let at = |field: &str| format!("Lines[{index}].{field}");
			let (booked, records) = match layout {
				"Item" => ("Item", Self::items()),
				_ => ("Account", Self::accounts()),
			};
			let counted = match layout {
				"Item" => quantity,
				_ => "UnitCount",
			};
			only(line, &[
				"Type",
				"Description",
				"UnitPrice",
				"Total",
				"TaxCode",
				booked,
				counted,
			])?;
			Self::linked(&line[booked], &records, &at(booked))?;
			Self::linked(&line["TaxCode"], &Self::tax_codes(), &at("TaxCode"))?;
			for field in [counted, "UnitPrice", "Total"] {
				if decimal(&line[field]).is_none() {
					return Err(Refused::required(&at(field)));
				}
			}
			let price = millionths(&line["UnitPrice"]);
			let total = millionths(&line["Total"]);
			if price < 0 {
				return Err(Refused::error(
					"UnitPriceNotValid",
					"UnitPrice must be a positive number",
					&at("UnitPrice"),
					"12101",
				));
			}
			if total != cents(total) {
				return Err(Refused::error(
					"ValidationError",
					"CommonRules_DecimalPrecision",
					"Amount",
					"1024",
				));
			}
			if total != cents(price * millionths(&line[counted]) / 1_000_000) {
				return Err(Refused::error(
					"ValidationError",
					"SaleEventLine_ItemTotalAmountUnBalanced",
					"Amount",
					"4339",
				));
			}
		}
		if lines.is_empty() {
			return Err(Refused::required("Lines"));
		}
		// 3. entered
		let document = self.document(direction, layout, sent);
		let body = document.body.clone();
		match is_sale {
			true => self.invoices.push(document),
			false => self.bills.push(document),
		}
		Ok(body)
	}

	/// Take `paid` from what is owed of the document `uid`, or give it back.
	fn settle(documents: &mut [MockDocument], uid: &Json, paid: i128) {
		let Some(document) = documents
			.iter_mut()
			.find(|document| document.body["UID"] == *uid)
		else {
			return;
		};
		// a payment is no direct action on it, so its time stays as it was
		let body = &mut document.body;
		let balance = millionths(&body["BalanceDueAmount"]) - paid;
		body["BalanceDueAmount"] = amount(balance);
		if body.get("AppliedToDate").is_some() {
			body["AppliedToDate"] =
				amount(millionths(&body["TotalAmount"]) - balance);
		}
		body["Status"] = json!(match balance {
			0 => "Closed",
			_ => "Open",
		});
	}

	/// What both kinds of payment are held to, `applied` being the one document
	/// paid.
	fn payable(
		documents: &[MockDocument],
		party: &str,
		sent: &Json,
		uid: &Json,
		applied: &Json,
	) -> std::result::Result<(), Refused> {
		Self::open_day(sent)?;
		Self::linked(&sent["Account"], &Self::accounts(), "Account")?;
		let held = documents
			.iter()
			.find(|document| document.body["UID"] == *uid)
			.ok_or_else(|| Refused::unknown("UID"))?;
		if held.body[party]["UID"] != sent[party]["UID"] {
			return Err(Refused::error(
				&format!("{party}Mismatch"),
				"The contact is not the document's",
				party,
				"20008",
			));
		}
		if millionths(applied) <= 0 {
			return Err(Refused::required("AmountApplied"));
		}
		if millionths(applied) > millionths(&held.body["BalanceDueAmount"]) {
			return Err(Refused::error(
				"OverPayment",
				"Amount applied must be less than or equal to credit available",
				"AmountApplied",
				"20007",
			));
		}
		Ok(())
	}

	/// By [customer payments](https://developer.myob.com/apis/business/v2/sale/customerpayment/).
	fn receive(&mut self, sent: Json) -> std::result::Result<Json, Refused> {
		only(&sent, &[
			"DepositTo",
			"Account",
			"Customer",
			"Date",
			"AmountReceived",
			"Invoices",
		])?;
		let applied = sent["Invoices"][0].clone();
		only(&applied, &["UID", "Type", "AmountApplied"])?;
		if applied["Type"] != json!("Invoice")
			|| sent["DepositTo"] != json!("Account")
		{
			return Err(Refused::required("Invoices.Type"));
		}
		let (uid, paid) = (&applied["UID"], &applied["AmountApplied"]);
		Self::payable(&self.invoices, "Customer", &sent, uid, paid)?;
		let own = self.id("b");
		let payment = json!({
			"UID": own,
			"DepositTo": "Account",
			"Account": sent["Account"],
			"Customer": sent["Customer"],
			"ReceiptNumber": "CR000001",
			"Date": sent["Date"],
			"AmountReceived": sent["AmountReceived"],
			"AmountReceivedForeign": null,
			"Invoices": [{
				"RowID": 0,
				"UID": uid,
				"AmountApplied": paid,
				"AmountAppliedForeign": null,
				"Type": "Invoice",
			}],
			"ForeignCurrency": null,
			"URI": Self::uri("Sale/CustomerPayment", &own),
			"RowVersion": self.version(),
		});
		Self::settle(&mut self.invoices, uid, millionths(paid));
		self.receipts.push(payment.clone());
		Ok(payment)
	}

	/// By [supplier payments](https://developer.myob.com/apis/business/v2/purchase/supplierpayment/).
	fn pay(&mut self, sent: Json) -> std::result::Result<Json, Refused> {
		only(&sent, &[
			"PayFrom",
			"Account",
			"Supplier",
			"Date",
			"AmountPaid",
			"Lines",
		])?;
		let applied = sent["Lines"][0].clone();
		only(&applied, &["Purchase", "Type", "AmountApplied"])?;
		if applied["Type"] != json!("Bill")
			|| sent["PayFrom"] != json!("Account")
		{
			return Err(Refused::required("Lines.Type"));
		}
		let (uid, paid) =
			(&applied["Purchase"]["UID"], &applied["AmountApplied"]);
		Self::payable(&self.bills, "Supplier", &sent, uid, paid)?;
		let own = self.id("b");
		let payment = json!({
			"UID": own,
			"PayFrom": "Account",
			"Account": sent["Account"],
			"Supplier": sent["Supplier"],
			"PaymentNumber": "1",
			"Date": sent["Date"],
			"AmountPaid": sent["AmountPaid"],
			"AmountPaidForeign": null,
			"Lines": [{
				"RowID": 0,
				"Type": "Bill",
				"Purchase": { "UID": uid, "Number": "1", "URI": null },
				"AmountApplied": paid,
				"AmountAppliedForeign": null,
			}],
			"ForeignCurrency": null,
			"URI": Self::uri("Purchase/SupplierPayment", &own),
			"RowVersion": self.version(),
		});
		Self::settle(&mut self.bills, uid, millionths(paid));
		self.outlays.push(payment.clone());
		Ok(payment)
	}

	/// By the table of
	/// [a customer](https://developer.myob.com/apis/business/v2/contact/customer/).
	fn check_card(sent: &Json) -> std::result::Result<(), Refused> {
		only(sent, &[
			"UID",
			"CompanyName",
			"LastName",
			"FirstName",
			"IsIndividual",
			"DisplayID",
			"IsActive",
			"Addresses",
			"Notes",
			"CustomField1",
			"SellingDetails",
			"ForeignCurrency",
			"LastModified",
			"URI",
			"RowVersion",
		])?;
		let names: &[&str] = match sent["IsIndividual"].as_bool() {
			Some(true) => &["FirstName", "LastName"],
			Some(false) => &["CompanyName"],
			None => return Err(Refused::required("IsIndividual")),
		};
		for name in names {
			if sent[name].as_str().unwrap_or_default().is_empty() {
				return Err(Refused::required(name));
			}
		}
		for address in sent["Addresses"].as_array().into_iter().flatten() {
			only(address, &["Location", "Phone1", "Email"])?;
		}
		let selling = &sent["SellingDetails"];
		for field in ["SaleLayout", "InvoiceDelivery"] {
			if selling[field].is_null() {
				return Err(Refused::required(field));
			}
		}
		for field in ["TaxCode", "FreightTaxCode"] {
			Self::linked(&selling[field], &Self::tax_codes(), field)?;
		}
		Ok(())
	}

	/// Write `sent` over the card `uid` where it is of its version.
	fn replace_card(
		&mut self,
		is_customer: bool,
		uid: &str,
		mut sent: Json,
	) -> std::result::Result<Json, Refused> {
		if self.is_raced > 0 {
			self.is_raced -= 1;
			let version = self.version();
			self.customers[0]["RowVersion"] = version;
		}
		let version = self.version();
		let cards = match is_customer {
			true => &mut self.customers,
			false => &mut self.suppliers,
		};
		let held = cards
			.iter_mut()
			.find(|card| card["UID"] == json!(uid))
			.ok_or_else(Refused::not_found)?;
		if sent["RowVersion"] != held["RowVersion"] {
			return Err(Refused(
				StatusCode::CONFLICT,
				json!({
					"Name": "IncorrectRowVersionSupplied",
					"Message": "An Update operation requires the latest \
						RowVersion for each of the existing entities being \
						modified",
					"AdditionalDetails": null,
					"ErrorCode": "111",
					"Severity": "Error",
				}),
			));
		}
		Self::check_card(&sent)?;
		sent["RowVersion"] = version;
		sent["LastModified"] = json!(wire_time(Timestamp::now()));
		*held = sent.clone();
		Ok(sent)
	}

	fn remove(&mut self, path: &str, uid: &str) -> Answer {
		let is_it = |record: &Json| record["UID"] == json!(uid);
		if path.starts_with("Sale/Invoice/")
			|| path.starts_with("Purchase/Bill/")
		{
			let is_sale = path.starts_with("Sale");
			let documents = match is_sale {
				true => &mut self.invoices,
				false => &mut self.bills,
			};
			let index = documents
				.iter()
				.position(|document| {
					is_it(&document.body) && path.ends_with(document.layout)
				})
				.ok_or_else(Refused::not_found)?;
			let body = &documents[index].body;
			// said of an invoice, and nothing of a bill
			if is_sale && body["BalanceDueAmount"] != body["TotalAmount"] {
				return Err(Refused::error(
					"InvoicePaid",
					"Cannot delete Invoice with payment(s) applied",
					"",
					"10001",
				));
			}
			Self::open_day(body)?;
			documents.remove(index);
			return Ok(Response::from_status(StatusCode::OK));
		}
		let is_sale = path == "Sale/CustomerPayment";
		let payments = match (is_sale, path) {
			(true, _) => &mut self.receipts,
			(false, "Purchase/SupplierPayment") => &mut self.outlays,
			_ => return Err(Refused::not_found()),
		};
		let index = payments
			.iter()
			.position(is_it)
			.ok_or_else(Refused::not_found)?;
		Self::open_day(&payments[index])?;
		let payment = payments.remove(index);
		let (documents, uid, paid) = match is_sale {
			true => {
				let applied = &payment["Invoices"][0];
				(&mut self.invoices, &applied["UID"], applied)
			}
			false => {
				let applied = &payment["Lines"][0];
				(&mut self.bills, &applied["Purchase"]["UID"], applied)
			}
		};
		Self::settle(documents, uid, -millionths(&paid["AmountApplied"]));
		Ok(Response::from_status(StatusCode::OK))
	}

	/// By [emailing an invoice](https://developer.myob.com/apis/business/v2/sale/invoice/).
	fn email(&mut self, uid: &str, sent: Json) -> Answer {
		only(&sent, &["FormTemplate", "From", "Subject", "Message", "To"])?;
		for field in ["FormTemplate", "Subject", "Message"] {
			if sent[field].as_str().unwrap_or_default().is_empty() {
				return Err(Refused::required(field));
			}
		}
		for field in ["Email", "Name"] {
			if sent["From"][field].as_str().unwrap_or_default().is_empty() {
				return Err(Refused::required(field));
			}
		}
		self.emails.push((uid.into(), sent));
		Ok(Response::from_status(StatusCode::OK))
	}

	/// The answer to a request of the path `path` under the company file.
	fn answer(
		&mut self,
		path: &str,
		parts: &RequestParts,
		body: &[u8],
	) -> Answer {
		let sent = || {
			serde_json::from_slice::<Json>(body)
				.map_err(|_| Refused::unread("the body is no json"))
		};
		// a record is named after its list
		let (list, uid) = match path.rsplit_once('/') {
			Some((list, uid)) if uid.len() == 36 => (list, Some(uid)),
			_ => (path, None),
		};
		match (parts.method().as_str(), uid) {
			("GET", None) if path == "Company/Preferences" => {
				Self::ok(Self::preferences())
			}
			("GET", None) => Self::page(
				self.list(path).ok_or_else(Refused::not_found)?,
				parts,
			),
			("GET", Some(uid)) => {
				// an id alone names no layout
				if ["Sale/Invoice", "Purchase/Bill"].contains(&list) {
					return Err(Refused::not_found());
				}
				let held = self
					.list(list)
					.and_then(|records| {
						records
							.into_iter()
							.find(|record| record["UID"] == json!(uid))
					})
					.ok_or_else(Refused::not_found)?;
				match parts.get_param("format") {
					Some("pdf") if list.starts_with("Sale/Invoice/") => {
						Ok(Response::ok_body(
							Bytes::from_static(b"%PDF-1.4 mock"),
							MediaType::Pdf,
						))
					}
					_ => Self::ok(held),
				}
			}
			("POST", None) => {
				if let Some(rest) = path.strip_suffix("/Email") {
					let uid = rest.rsplit('/').next().unwrap_or_default();
					return self.email(uid, sent()?);
				}
				let record = match path.rsplit_once('/') {
					Some(("Sale/Invoice", layout)) => self.enter(
						InvoiceDirection::Receivable,
						layout,
						sent()?,
					)?,
					Some(("Purchase/Bill", layout)) => {
						self.enter(InvoiceDirection::Payable, layout, sent()?)?
					}
					Some(("Sale", "CustomerPayment")) => {
						self.receive(sent()?)?
					}
					Some(("Purchase", "SupplierPayment")) => {
						self.pay(sent()?)?
					}
					Some(("Contact", "Customer")) => {
						let sent = sent()?;
						Self::check_card(&sent)?;
						let uid = self.id("e");
						let now = Timestamp::now();
						let mut card = self.card(&uid, path, now);
						for (field, held) in
							sent.as_object().into_iter().flatten()
						{
							card[field] = held.clone();
						}
						self.customers.push(card.clone());
						card
					}
					_ => return Err(Refused::not_found()),
				};
				Self::written(StatusCode::CREATED, record, parts)
			}
			("PUT", Some(uid)) => {
				let is_customer = match list {
					"Contact/Customer" => true,
					"Contact/Supplier" => false,
					_ => return Err(Refused::not_found()),
				};
				let record = self.replace_card(is_customer, uid, sent()?)?;
				Self::written(StatusCode::OK, record, parts)
			}
			("DELETE", Some(uid)) => self.remove(list, uid),
			_ => Err(Refused::not_found()),
		}
	}
}

impl MockMyob {
	fn file(&self) -> MutexGuard<'_, MockFile> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	fn respond(&self, parts: RequestParts, body: Bytes) -> Response {
		let header = |name: &str| parts.headers.first_raw(name);
		let path = parts.path_string();
		let path = path.trim_start_matches('/');
		let answer = match path.strip_prefix(BASE.trim_start_matches('/')) {
			// the documentation asks both of every call
			_ if header("x-myobapi-key") != Some(CLIENT)
				|| header("x-myobapi-version") != Some("v2") =>
			{
				Err(Refused::unread("a header is missing"))
			}
			Some("/Info") => MockFile::ok(json!({
				"Build": "2025.5.0.1",
				"Resources": [],
			})),
			Some(rest) => {
				let mut file = self.file();
				file.logins
					.push(header("x-myobapi-cftoken").map(str::to_string));
				match rest.strip_prefix(&format!("/{FILE}/")) {
					Some(rest) => {
						file.answer(rest.trim_end_matches('/'), &parts, &body)
					}
					None => Err(Refused::not_found()),
				}
			}
			None => Err(Refused::not_found()),
		};
		answer.unwrap_or_else(|Refused(status, body)| {
			Response::from_status_body(
				status,
				body.to_string(),
				MediaType::Json,
			)
		})
	}
}

impl VendorMock for MockMyob {
	fn install(&self, app: &mut App) { app.add_plugins(MyobPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			this.respond(parts, body).xok()
		})
	}

	fn refuse(
		&self,
		request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		let refused = |status: StatusCode, body: Json| {
			Response::from_status_body(
				status,
				body.to_string(),
				MediaType::Json,
			)
		};
		let limited = |which: &str| {
			refused(
				StatusCode::FORBIDDEN,
				json!({
					"Name": "RateLimitError",
					"Message": format!(
						"API key has exceeded the {which} rate limit"
					),
					"AdditionalDetails": "Header: x-myobapi-key",
					"ErrorCode": null,
					"Severity": "Error",
				}),
			)
		};
		match refusal {
			// its body is documented nowhere
			MockRefusal::LapsedToken => {
				Response::from_status(StatusCode::UNAUTHORIZED)
			}
			MockRefusal::RefusedScope | MockRefusal::Forbidden => refused(
				StatusCode::FORBIDDEN,
				json!({
					"Message": "You are not authorised to access this resource",
					"ErrorCode": "AccessDenied",
				}),
			),
			// how long to wait is not said
			MockRefusal::Throttled { .. } => limited("per-second"),
			MockRefusal::QuotaSpent => limited("daily"),
			// a list is always there
			MockRefusal::NotFound
				if request
					.path_string()
					.rsplit('/')
					.next()
					.is_none_or(|last| last.len() != 36) =>
			{
				return None;
			}
			MockRefusal::NotFound => refused(
				StatusCode::NOT_FOUND,
				json!({ "Message": "Not found" }),
			),
			// a page is a number, which never lapses
			MockRefusal::CursorExpired => return None,
			MockRefusal::Unavailable => {
				Response::from_status(StatusCode::SERVICE_UNAVAILABLE)
			}
		}
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut file = self.file();
		let now = Timestamp::now();
		match event {
			MockEvent::Arrives { resource } if resource == "contacts" => {
				let uid = file.id("e");
				let mut card = file.card(&uid, "Contact/Customer", now);
				card["CompanyName"] = json!(format!("Newcomer {uid}"));
				file.customers.push(card);
			}
			MockEvent::Arrives { .. } => {
				let mut invoice = file.invoices[0].clone();
				invoice.body["UID"] = json!(file.id("a"));
				invoice.body["LastModified"] = json!(wire_time(now));
				file.invoices.push(invoice);
			}
			MockEvent::Changes { resource } if resource == "contacts" => {
				file.customers[0]["LastModified"] = json!(wire_time(now));
			}
			MockEvent::Changes { .. } => {
				file.invoices[0].body["LastModified"] = json!(wire_time(now));
			}
			MockEvent::Vanishes { resource } if resource == "contacts" => {
				file.customers.remove(2);
			}
			MockEvent::Vanishes { .. } => {
				file.invoices.remove(0);
			}
		}
	}
}

mod test {
	use super::*;

	/// An account of the file, and what `product` says of it.
	fn scene(product: &str) -> String { scene_of("", product) }

	fn scene_of(account: &str, product: &str) -> String {
		format!(
			r#"<MyobAccount bx:ref="books" name="books" client_id="{CLIENT}"
				secret="myob" client_secret="myob-app" {account}/>
			<Myob account=$entity:books currency="AUD" {product}/>"#
		)
	}

	fn transport(mock: &MockMyob) -> MockTransport {
		MockTransport::new(mock.clone())
			.with_secret("myob-app", "mock-client-secret")
			.with_fact("businessId", FILE)
	}

	/// The ids of what the mock starts with.
	fn accounting_ids(mock: &MockMyob) -> AccountingMockIds {
		let file = mock.file();
		let side = |direction, documents: &[MockDocument], ids: [&str; 2]| {
			let [contact, account] = ids;
			AccountingMockSide {
				invoices: documents
					.iter()
					.map(|document| InvoiceRef {
						direction,
						id: InvoiceId::parse(
							document.body["UID"].as_str().unwrap(),
						)
						.unwrap(),
					})
					.collect(),
				contact: ContactId::parse(contact).unwrap(),
				account: LedgerAccountId::parse(account).unwrap(),
				item: LedgerItemId::parse(HOUR).unwrap(),
				tax_code: TaxCodeId::parse(GST).unwrap(),
			}
		};
		let emailed = mock.clone();
		AccountingMockIds {
			receivable: side(InvoiceDirection::Receivable, &file.invoices, [
				&format!("customer:{CUSTOMER}"),
				SALES,
			]),
			payable: side(InvoiceDirection::Payable, &file.bills, [
				&format!("supplier:{SUPPLIER}"),
				COSTS,
			]),
			payments: file
				.receipts
				.iter()
				.map(|payment| LedgerPaymentRef {
					direction: InvoiceDirection::Receivable,
					id: LedgerPaymentId::parse(
						payment["UID"].as_str().unwrap(),
					)
					.unwrap(),
				})
				.collect(),
			bank: LedgerAccountId::parse(BANK).unwrap(),
			currency: Currency::parse("AUD").unwrap(),
			closed: Some(MockFile::closed()),
			emailed: Arc::new(move |invoice| {
				emailed
					.file()
					.emails
					.iter()
					.filter(|(uid, _)| uid == invoice.id.as_str())
					.count()
			}),
		}
	}

	/// The suite, with and without a form to email on.
	async fn accounting(product: &str) {
		let mock = MockMyob::default();
		let ids = accounting_ids(&mock);
		transport(&mock)
			.run(&scene(product), async move |scene| {
				let books = scene.handle::<AccountingClient>().await?;
				AccountingClient::run(books, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_accounting() { accounting(r#"verbs=["accounting"]"#).await; }

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_accounting_with_a_form() {
		accounting(
			r#"verbs=["accounting"] form_template="Pre-Printed Invoice""#,
		)
		.await;
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_contacts() {
		let mock = MockMyob::default();
		let contact =
			|uid: &str| ContactId::parse(&format!("customer:{uid}")).unwrap();
		let ids = ContactMockIds {
			contacts: (1..=MANY)
				.map(|index| {
					contact(&format!("c0000000-0000-4000-8000-{index:012x}"))
				})
				.collect(),
			archived: Some(contact(RETIRED)),
			contact: contact(CUSTOMER),
			email: "Person1@Example.com".into(),
			details: ContactDetails {
				given_name: Some("Given".into()),
				family_name: Some("Family".into()),
				email: Some("given@example.com".into()),
				phone: Some("02 5550 1234".into()),
				..default()
			},
		};
		transport(&mock)
			.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
				let contacts = scene.handle::<ContactBook>().await?;
				ContactBook::run(contacts, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn feeds_its_changes() {
		transport(&MockMyob::default())
			.run(
				&scene(r#"watch=["invoices", "contacts"]"#),
				async move |scene| {
					let checks = ChangeChecks::new(&scene.mock);
					for resource in ["invoices", "contacts"] {
						let feed = scene.feed(resource).await?;
						checks.feed(&feed).await?;
					}
					OK
				},
			)
			.await
			.unwrap();
	}

	/// A bill has no time of a change, so one is told once, as the journal has
	/// it entered, whatever day it is dated.
	#[beet::test]
	async fn feeds_a_bill() {
		let mock = MockMyob::default();
		let file = mock.clone();
		transport(&mock)
			.run(&scene(r#"watch=["invoices"]"#), async move |scene| {
				let feed = scene.feed("invoices").await?;
				feed.pass().await?.landed.xpect_eq(0);
				let enter = |uid: &str| {
					let mut file = file.file();
					let mut bill = file.bills[0].clone();
					bill.body["UID"] = json!(uid);
					bill.posted = Timestamp::now();
					file.bills.push(bill);
				};
				enter(HOUR);
				for _ in 0..2 {
					feed.pass().await?.landed.xpect_eq(1);
				}
				enter(BANK);
				feed.pass().await?.landed.xpect_eq(2);
				OK
			})
			.await
			.unwrap();
	}

	/// The two kinds of card, each with its own names.
	#[beet::test]
	async fn keeps_a_company() {
		transport(&MockMyob::default())
			.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
				let contacts = scene.handle::<ContactBook>().await?;
				let is_unsupported = |answer: Result<Contact>| {
					answer.unwrap_err().is::<Unsupported>().xpect_true();
				};
				let details = ContactDetails {
					company_name: Some("Gateway Motors".into()),
					email: Some("gateway@example.com".into()),
					..default()
				};
				// 1. made, renamed, and refused a person's name
				let made =
					contacts.create(details.clone(), CallToken::mint()).await?;
				made.details.xpect_eq(details);
				let renamed = contacts
					.update(made.id.clone(), ContactUpdate {
						company_name: FieldUpdate::Set("Gateway".into()),
						given_name: FieldUpdate::Clear,
						..default()
					})
					.await?;
				renamed
					.details
					.company_name
					.xpect_eq(Some("Gateway".into()));
				is_unsupported(
					contacts
						.update(made.id.clone(), ContactUpdate {
							given_name: FieldUpdate::Set("Given".into()),
							..default()
						})
						.await,
				);
				// 2. its one name is never emptied
				contacts
					.update(made.id, ContactUpdate {
						company_name: FieldUpdate::Clear,
						..default()
					})
					.await
					.unwrap_err()
					.downcast_ref::<ContactError>()
					.cloned()
					.xpect_eq(Some(ContactError::Missing {
						field: "company_name".into(),
					}));
				// 3. a supplier of the books is found under the same id
				let supplier =
					ContactId::parse(&format!("supplier:{SUPPLIER}"))?;
				contacts
					.get(supplier)
					.await?
					.unwrap()
					.details
					.company_name
					.xpect_eq(Some("Ridgeway Paper".into()));
				contacts.get(ContactId::parse(SUPPLIER)?).await.xpect_err();
				OK
			})
			.await
			.unwrap();
	}

	/// One changed by another as it is written is read again, once.
	#[beet::test]
	async fn meets_a_changed_card() {
		let mock = MockMyob::default();
		let raced = mock.clone();
		transport(&mock)
			.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
				let contacts = scene.handle::<ContactBook>().await?;
				let id = ContactId::parse(&format!("customer:{CUSTOMER}"))?;
				let update = || {
					contacts.update(id.clone(), ContactUpdate {
						phone: FieldUpdate::Set("02 5550 9999".into()),
						..default()
					})
				};
				raced.file().is_raced = 1;
				update()
					.await?
					.details
					.phone
					.xpect_eq(Some("02 5550 9999".into()));
				raced.file().is_raced = 2;
				update()
					.await
					.unwrap_err()
					.downcast_ref::<ContactError>()
					.cloned()
					.xpect_eq(Some(ContactError::Conflict { id: id.clone() }));
				// its other addresses are left as they were
				raced.file().customers[0]["Addresses"][0]["Email"]
					.xpect_eq(json!("elsewhere@example.com"));
				OK
			})
			.await
			.unwrap();
	}

	/// The login of the file goes with every call beside the token, and only
	/// where there is one.
	#[beet::test]
	async fn signs_in_to_the_file() {
		for (login, expected) in [
			(r#"file_login="myob-file""#, Some("QWRtaW46bW9jaw==".into())),
			("", None),
		] {
			let mock = MockMyob::default();
			transport(&mock)
				.with_secret("myob-file", "Admin:mock")
				.run(
					&scene_of(login, r#"verbs=["accounting"]"#),
					async move |scene| {
						scene
							.handle::<AccountingClient>()
							.await?
							.accounts()
							.await?;
						OK
					},
				)
				.await
				.unwrap();
			let logins = mock.file().logins.clone();
			logins.xpect_eq(vec![expected]);
		}
	}

	/// What the books hold beside what the suite asks of every product.
	#[beet::test]
	async fn reads_the_whole_books() {
		let mock = MockMyob::default();
		let file = mock.clone();
		transport(&mock)
			.run(&scene(r#"verbs=["accounting"]"#), async move |scene| {
				let books = scene.handle::<AccountingClient>().await?;
				let receivable = |uid: &str| InvoiceRef {
					direction: InvoiceDirection::Receivable,
					id: InvoiceId::parse(uid).unwrap(),
				};
				// 1. a heading is no account
				let accounts = books.accounts().await?;
				accounts.len().xpect_eq(3);
				accounts[2].class.clone().xpect_eq(AccountClass::Expense);
				// 2. none of an id that is none, one of a uid among them
				for uid in ["1", HOUR] {
					books.invoice(receivable(uid)).await?.xpect_none();
					books.invoice_pdf(receivable(uid)).await.xpect_err();
				}
				// 3. one brought from an older file has no layout to be read by
				let uid = {
					let mut held = file.file();
					held.invoices[6].layout = "PreConversion";
					held.invoices[6].body["UID"].as_str().unwrap().to_string()
				};
				let old = books.invoice(receivable(&uid)).await?.unwrap();
				old.lines.len().xpect_eq(0);
				old.total.to_string().xpect_eq("44.00 AUD");
				books.delete_invoice(receivable(&uid)).await.xpect_err();
				// 4. a payment of either kind, by its date
				for direction in
					[InvoiceDirection::Receivable, InvoiceDirection::Payable]
				{
					for (year, is_listed) in [(2000, true), (2100, false)] {
						let since = Date::from_civil(year, 1, 1).unwrap();
						let since = since.timestamp().xsome();
						let filter = LedgerPaymentFilter { direction, since };
						let listed = books.payments(filter, None).await?;
						(!listed.items.is_empty()).xpect_eq(is_listed);
					}
				}
				OK
			})
			.await
			.unwrap();
	}

	/// A receivable of one line, for the mock's customer.
	fn new_invoice(currency: &str, price: &str) -> NewInvoice {
		NewInvoice {
			direction: InvoiceDirection::Receivable,
			number: None,
			contact: ContactId::parse(&format!("customer:{CUSTOMER}")).unwrap(),
			dated: Date::from_civil(2026, 7, 1).unwrap(),
			due: Date::from_civil(2026, 7, 15).unwrap(),
			price_tax: PriceTax::Untaxed,
			lines: vec![NewInvoiceLine {
				description: "Consulting".into(),
				quantity: Decimal::parse("3").unwrap(),
				unit_price: UnitPrice {
					amount: Decimal::parse(price).unwrap(),
					currency: Currency::parse(currency).unwrap(),
				},
				booking: LineBooking::Account(
					LedgerAccountId::parse(SALES).unwrap(),
				),
				tax_code: None,
			}],
		}
	}

	/// What could not be written as asked is refused with nothing written.
	#[beet::test]
	async fn refuses_what_is_not_kept() {
		let mock = MockMyob::default();
		let file = mock.clone();
		transport(&mock)
			.run(
				&scene(r#"verbs=["accounting"] untaxed_code="ZRO""#),
				async move |scene| {
					let books = scene.handle::<AccountingClient>().await?;
					let create = async |invoice: NewInvoice| {
						books
							.create_invoice(invoice, CallToken::mint())
							.await
							.unwrap_err()
							.to_string()
					};
					// 1. another currency, whose contact alone would say so
					create(new_invoice("USD", "10"))
						.await
						.xpect_contains("card of its contact");
					// 2. a supplier made out an invoice
					create(NewInvoice {
						contact: ContactId::parse(&format!(
							"supplier:{SUPPLIER}"
						))?,
						price_tax: PriceTax::Excluded,
						lines: vec![NewInvoiceLine {
							tax_code: Some(TaxCodeId::parse(GST)?),
							..new_invoice("AUD", "10").lines.remove(0)
						}],
						..new_invoice("AUD", "10")
					})
					.await
					.xpect_contains("is no customer");
					// 3. a code the file has none of
					create(new_invoice("AUD", "10"))
						.await
						.xpect_contains("no tax code `ZRO`");
					file.file().invoices.len().xpect_eq(405);
					OK
				},
			)
			.await
			.unwrap();
	}

	/// The total of a line is worked out to the cent, as MYOB holds it to.
	#[beet::test]
	async fn rounds_a_line() {
		let mock = MockMyob::default();
		transport(&mock)
			.run(&scene(r#"verbs=["accounting"]"#), async move |scene| {
				let books = scene.handle::<AccountingClient>().await?;
				let made = books
					.create_invoice(
						new_invoice("AUD", "0.111111"),
						CallToken::mint(),
					)
					.await?;
				made.total.to_string().xpect_eq("0.33 AUD");
				made.lines[0]
					.unit_price
					.amount
					.to_string()
					.xpect_eq("0.111111");
				OK
			})
			.await
			.unwrap();
	}

	/// An invoice in another currency is paid in it, by the fields for one.
	#[beet::test]
	async fn reads_what_is_owed_in_another_currency() {
		let mock = MockMyob::default();
		let uid = {
			let mut file = mock.file();
			let body = &mut file.invoices[9].body;
			body["ForeignCurrency"] = json!({ "UID": DOLLAR, "Code": "USD" });
			body["TotalAmountForeign"] = json!(30);
			body["BalanceDueAmountForeign"] = json!(30);
			body["TotalTaxForeign"] = json!(0);
			body["UID"].as_str().unwrap().to_string()
		};
		transport(&mock)
			.run(&scene(r#"verbs=["accounting"]"#), async move |scene| {
				let books = scene.handle::<AccountingClient>().await?;
				let invoice = InvoiceRef {
					direction: InvoiceDirection::Receivable,
					id: InvoiceId::parse(&uid)?,
				};
				books
					.invoice(invoice.clone())
					.await?
					.unwrap()
					.amount_due
					.to_string()
					.xpect_eq("30.00 USD");
				books
					.record_payment(
						NewLedgerPayment {
							invoice,
							amount: Money::parse_decimal(
								"30",
								Currency::parse("AUD")?,
							)?,
							paid: Date::from_civil(2026, 7, 1)?,
							account: LedgerAccountId::parse(BANK)?,
						},
						CallToken::mint(),
					)
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains("is in USD");
				OK
			})
			.await
			.unwrap();
	}

	/// Said as the file's own preferences have it.
	#[beet::test]
	async fn emails_as_the_file_is_set_up() {
		let mock = MockMyob::default();
		let file = mock.clone();
		transport(&mock)
			.run(
				&scene(r#"verbs=["accounting"] form_template="Plain""#),
				async move |scene| {
					let books = scene.handle::<AccountingClient>().await?;
					let held = {
						let file = file.file();
						file.invoices[0].body.clone()
					};
					let invoice = InvoiceRef {
						direction: InvoiceDirection::Receivable,
						id: InvoiceId::parse(held["UID"].as_str().unwrap())?,
					};
					books.email_invoice(invoice, CallToken::mint()).await?;
					let (_, sent) = file.file().emails[0].clone();
					sent.xpect_eq(json!({
						"FormTemplate": "Plain",
						"From": {
							"Email": "accounts@example.com",
							"Name": "Gateway Motors",
						},
						"Subject": format!(
							"Invoice {}",
							held["Number"].as_str().unwrap()
						),
						"Message": "Please find the invoice enclosed.",
					}));
					OK
				},
			)
			.await
			.unwrap();
	}
}
