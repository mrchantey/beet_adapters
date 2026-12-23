//! [`MockXero`], an organization at Xero, and the suites run over it.
//!
//! Written from Xero's own
//! [accounting](https://raw.githubusercontent.com/XeroAPI/Xero-OpenAPI/master/xero_accounting.yaml),
//! [identity](https://raw.githubusercontent.com/XeroAPI/Xero-OpenAPI/master/xero-identity.yaml)
//! and
//! [webhooks](https://raw.githubusercontent.com/XeroAPI/Xero-OpenAPI/master/xero-webhooks.yaml)
//! schemas and the examples in them, named below as the schema, and from its
//! [documentation](https://developer.xero.com/documentation/api/accounting/requests-and-responses),
//! which is followed where the two differ. What both leave out says where else
//! it is from.
use crate::prelude::*;
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

const TENANT: &str = "70784a63-d24b-46a9-a4db-0e70a274b056";
/// Two accounts a line is booked to, and the bank.
const SALES: &str = "ebd06280-af70-4bed-97c6-7451a454ad85";
const COSTS: &str = "7d05a53d-613d-4eb2-a2fc-dcb6adb80b80";
const BANK: &str = "bd9e85e0-0478-433d-ae9f-0b3c4f04bfe4";
/// What a line names each of the first two by.
const SALES_CODE: &str = "200";
const COSTS_CODE: &str = "400";
const CUSTOMER: &str = "c0000000-0000-4000-8000-000000000001";
const SUPPLIER: &str = "c0000000-0000-4000-8000-000000000002";
const ARCHIVED: &str = "c0000000-0000-4000-8000-00000000ffff";
const HOOK_KEY: &str = "mock-webhook-key";
/// How many of each make three pages of a hundred.
const MANY: usize = 205;

/// A clone is the same organization.
#[derive(Clone, Default)]
struct MockXero(Arc<Mutex<MockBooks>>);

/// What the organization holds, its invoices and payments kept as what was sent
/// and written out as each is asked for.
struct MockBooks {
	invoices: Vec<MockInvoice>,
	payments: Vec<MockPayment>,
	/// As they are answered.
	contacts: Vec<Json>,
	/// The invoice of each email sent.
	emails: Vec<String>,
	/// Whether the day's invoice emails are all sent.
	emails_spent: bool,
	/// Each idempotency key, the request it came with and its answer.
	keys: HashMap<String, (String, MockAnswer)>,
	/// How many ids have been made.
	made: usize,
}

/// A status and a body, which a repeated key is answered again.
type MockAnswer = (StatusCode, Option<Json>);

#[derive(Clone)]
struct MockInvoice {
	id: String,
	kind: String,
	number: String,
	contact: String,
	date: Date,
	due: Date,
	status: String,
	line_amount_types: String,
	lines: Vec<MockLine>,
	updated: Timestamp,
}

#[derive(Clone)]
struct MockLine {
	id: String,
	description: String,
	quantity: Decimal,
	unit_amount: Decimal,
	account: Option<String>,
	item: Option<String>,
	tax_type: String,
}

#[derive(Clone)]
struct MockPayment {
	id: String,
	invoice: String,
	date: Date,
	amount: Decimal,
	status: &'static str,
	updated: Timestamp,
}

/// What a refused write answers.
struct Refused(StatusCode, Json);

type Answer = std::result::Result<MockAnswer, Refused>;

impl Refused {
	/// The schema's example of a 400.
	fn invalid(message: &str) -> Self {
		Self(
			StatusCode::BAD_REQUEST,
			json!({
				"ErrorNumber": 10,
				"Type": "ValidationException",
				"Message": "A validation exception occurred",
				"Elements": [{ "ValidationErrors": [{ "Message": message }] }],
			}),
		)
	}

	fn not_found() -> Self { Self(StatusCode::NOT_FOUND, json!(null)) }
}

/// A day or a time as the schema's examples write one.
fn wire_time(time: Timestamp) -> String {
	format!("/Date({}+0000)/", time.millis())
}
fn wire_day(day: Date) -> String { wire_time(day.timestamp()) }

fn text(value: &Json, key: &str) -> Option<String> {
	value[key].as_str().map(str::to_string)
}

fn decimal(value: &Json) -> Option<Decimal> {
	serde_json::from_value(value.clone()).ok()
}

/// To the cent, half away from zero.
fn cents(amount: Decimal) -> Decimal {
	let cent = 10_000;
	let millionths = amount.millionths();
	Decimal::from_millionths(
		(millionths + cent / 2 * millionths.signum()) / cent * cent,
	)
}

fn plus(left: Decimal, right: Decimal) -> Decimal {
	Decimal::from_millionths(left.millionths() + right.millionths())
}

fn minus(left: Decimal, right: Decimal) -> Decimal {
	Decimal::from_millionths(left.millionths() - right.millionths())
}

impl MockLine {
	fn amount(&self) -> Decimal {
		cents(Decimal::from_millionths(
			self.unit_amount.millionths() * self.quantity.millionths()
				/ 1_000_000,
		))
	}

	/// Ten percent where its code has a rate, within its amount or on top.
	fn tax(&self, line_amount_types: &str) -> Decimal {
		let amount = self.amount().millionths();
		match (line_amount_types, self.tax_type.as_str()) {
			("NoTax", _) | (_, "NONE") => Decimal::default(),
			("Inclusive", _) => cents(Decimal::from_millionths(amount / 11)),
			_ => cents(Decimal::from_millionths(amount / 10)),
		}
	}
}

impl Default for MockBooks {
	fn default() -> Self {
		let hours = |hours: usize| {
			Timestamp::now() - Duration::from_secs(hours as u64 * 60 * 60)
		};
		let mut this = Self {
			invoices: default(),
			payments: default(),
			contacts: default(),
			emails: default(),
			emails_spent: false,
			keys: default(),
			made: 0,
		};
		// 1. a customer, a supplier, and people enough for three pages
		for index in 1..=MANY {
			let mut contact = MockBooks::contact(
				&format!("c0000000-0000-4000-8000-{index:012x}"),
				hours(index),
			);
			contact["Name"] = json!(match index {
				1 => "Ridgeway University".to_string(),
				2 => "Gateway Motors".to_string(),
				_ => format!("Person {index}"),
			});
			contact["EmailAddress"] =
				json!(format!("Person{index}@Example.com"));
			this.contacts.push(contact);
		}
		let mut archived = MockBooks::contact(ARCHIVED, hours(300));
		archived["Name"] = json!("Long Gone");
		archived["ContactStatus"] = json!("ARCHIVED");
		this.contacts.push(archived);
		// 2. receivables, one of them paid and one a draft, and a few bills
		let last = MANY + 5;
		for index in 1..=last {
			let is_bill = index > MANY;
			let id = this.id("a");
			this.invoices.push(MockInvoice {
				kind: match is_bill {
					true => "ACCPAY",
					false => "ACCREC",
				}
				.into(),
				number: match is_bill {
					true => format!("BILL-{index}"),
					false => format!("INV-{index:04}"),
				},
				// the customer and the supplier have the first two of theirs
				contact: match index {
					1 | 2 => CUSTOMER.into(),
					index if index == MANY + 1 || index == MANY + 2 => {
						SUPPLIER.into()
					}
					index => format!(
						"c0000000-0000-4000-8000-{:012x}",
						index % MANY + 1
					),
				},
				date: Date::from_civil(2026, 3, 1).unwrap(),
				due: Date::from_civil(2026, 3, 31).unwrap(),
				status: match index {
					3 => "DRAFT",
					4 => "VOIDED",
					index if index == MANY + 3 => "VOIDED",
					_ => "AUTHORISED",
				}
				.into(),
				line_amount_types: "Exclusive".into(),
				lines: vec![MockLine {
					id: format!("{id}-line"),
					description: "Consulting".into(),
					quantity: Decimal::parse("1").unwrap(),
					unit_amount: Decimal::parse("40").unwrap(),
					account: Some(match is_bill {
						true => COSTS.into(),
						false => SALES.into(),
					}),
					item: None,
					tax_type: match is_bill {
						true => "INPUT",
						false => "OUTPUT",
					}
					.into(),
				}],
				updated: hours(index),
				id,
			});
		}
		// 3. one receivable paid in full, and one in part
		for (index, amount) in [(1, "44"), (5, "10")] {
			let id = this.id("b");
			let invoice = this.invoices[index].id.clone();
			this.payments.push(MockPayment {
				id,
				invoice: invoice.clone(),
				date: Date::from_civil(2026, 3, 20).unwrap(),
				amount: Decimal::parse(amount).unwrap(),
				status: "AUTHORISED",
				updated: hours(index),
			});
			this.settle(&invoice);
		}
		this
	}
}

impl MockBooks {
	/// A new id, its first letter saying of what.
	fn id(&mut self, letter: &str) -> String {
		self.made += 1;
		format!("{letter}0000000-0000-4000-8000-{:012x}", self.made)
	}

	/// The schema's example of a contact, with nothing filled in.
	fn contact(id: &str, updated: Timestamp) -> Json {
		let phone = |kind: &str| {
			json!({
				"PhoneType": kind,
				"PhoneNumber": "",
				"PhoneAreaCode": "",
				"PhoneCountryCode": "",
			})
		};
		json!({
			"ContactID": id,
			"ContactStatus": "ACTIVE",
			"Name": "",
			"FirstName": "",
			"LastName": "",
			"EmailAddress": "",
			"BankAccountDetails": "",
			"Addresses": [],
			"Phones": [
				phone("DDI"),
				phone("DEFAULT"),
				phone("FAX"),
				phone("MOBILE"),
			],
			"UpdatedDateUTC": wire_time(updated),
			"ContactGroups": [],
			"ContactPersons": [],
			"HasAttachments": false,
			"HasValidationErrors": false,
		})
	}

	// ---- how each is written out, by the schema's examples ----

	/// What was paid of an invoice.
	fn paid(&self, invoice: &str) -> Decimal {
		self.payments
			.iter()
			.filter(|payment| {
				payment.invoice == invoice && payment.status == "AUTHORISED"
			})
			.fold(Decimal::default(), |sum, payment| plus(sum, payment.amount))
	}

	/// Its lines before tax, their tax, and both.
	fn totals(invoice: &MockInvoice) -> (Decimal, Decimal, Decimal) {
		let kind = &invoice.line_amount_types;
		let sum = |amount: &dyn Fn(&MockLine) -> Decimal| {
			invoice
				.lines
				.iter()
				.fold(Decimal::default(), |sum, line| plus(sum, amount(line)))
		};
		let lines = sum(&|line| line.amount());
		let tax = sum(&|line| line.tax(kind));
		match kind.as_str() {
			"Inclusive" => (minus(lines, tax), tax, lines),
			_ => (lines, tax, plus(lines, tax)),
		}
	}

	/// What is still owed of an invoice.
	fn due(&self, invoice: &MockInvoice) -> Decimal {
		match invoice.status.as_str() {
			"VOIDED" | "DELETED" => Decimal::default(),
			_ => minus(Self::totals(invoice).2, self.paid(&invoice.id)),
		}
	}

	fn invoice(&self, invoice: &MockInvoice) -> Json {
		let (sub_total, tax, total) = Self::totals(invoice);
		let name = self
			.contacts
			.iter()
			.find(|contact| contact["ContactID"] == json!(invoice.contact))
			.map_or(json!(null), |contact| contact["Name"].clone());
		let lines = invoice
			.lines
			.iter()
			.map(|line| {
				let mut body = json!({
					"Description": line.description,
					"UnitAmount": line.unit_amount,
					"TaxType": line.tax_type,
					"TaxAmount": line.tax(&invoice.line_amount_types),
					"LineAmount": line.amount(),
					"Tracking": [],
					"Quantity": line.quantity,
					"LineItemID": line.id,
					"ValidationErrors": [],
				});
				// an item brings an account of its own, and a draft's line may
				// have neither
				let account = match (&line.account, &line.item) {
					(Some(account), _) => Some(account.as_str()),
					(None, Some(_)) => Some(SALES),
					(None, None) => None,
				};
				if let Some(account) = account {
					body["AccountCode"] = json!(match account {
						COSTS => COSTS_CODE,
						_ => SALES_CODE,
					});
					// the documentation has the id beside the code, spelled so,
					// and some of the schema's examples the code alone
					if invoice.kind == "ACCREC" {
						body["AccountId"] = json!(account);
					}
				}
				if let Some(item) = &line.item {
					body["ItemCode"] = json!(item);
				}
				body
			})
			.collect::<Vec<_>>();
		json!({
			"Type": invoice.kind,
			"InvoiceID": invoice.id,
			"InvoiceNumber": invoice.number,
			"Reference": "",
			"Payments": [],
			"CreditNotes": [],
			"Prepayments": [],
			"Overpayments": [],
			"AmountDue": self.due(invoice),
			"AmountPaid": self.paid(&invoice.id),
			"AmountCredited": 0.00,
			"CurrencyRate": 1.000000,
			"IsDiscounted": false,
			"HasAttachments": false,
			"HasErrors": false,
			"Contact": {
				"ContactID": invoice.contact,
				"Name": name,
				"Addresses": [],
				"Phones": [],
				"HasValidationErrors": false,
			},
			"DateString": format!("{}T00:00:00", invoice.date),
			"Date": wire_day(invoice.date),
			"DueDateString": format!("{}T00:00:00", invoice.due),
			"DueDate": wire_day(invoice.due),
			"Status": invoice.status,
			"LineAmountTypes": invoice.line_amount_types,
			"LineItems": lines,
			"SubTotal": sub_total,
			"TotalTax": tax,
			"Total": total,
			"UpdatedDateUTC": wire_time(invoice.updated),
			"CurrencyCode": "AUD",
		})
	}

	fn payment(&self, payment: &MockPayment) -> Json {
		let invoice = self
			.invoices
			.iter()
			.find(|invoice| invoice.id == payment.invoice)
			.expect("a payment is of an invoice");
		json!({
			"PaymentID": payment.id,
			"Date": wire_day(payment.date),
			"BankAmount": payment.amount,
			"Amount": payment.amount,
			"Reference": "",
			"CurrencyRate": 1.000000,
			"PaymentType": format!("{}PAYMENT", invoice.kind),
			"Status": payment.status,
			"UpdatedDateUTC": wire_time(payment.updated),
			"HasAccount": true,
			"IsReconciled": false,
			"Account": { "AccountID": BANK, "Code": "090" },
			"Invoice": {
				"Type": invoice.kind,
				"InvoiceID": invoice.id,
				"InvoiceNumber": invoice.number,
				"Contact": {
					"ContactID": invoice.contact,
					"HasValidationErrors": false,
				},
				"LineItems": [],
				"CurrencyCode": "AUD",
			},
			"HasValidationErrors": false,
		})
	}

	/// The accounts of the schema's example, their `Class` with them.
	fn accounts() -> Json {
		let account = |id: &str, code: &str, name: &str, class: &str| {
			json!({
				"AccountID": id,
				"Code": code,
				"Name": name,
				"Status": "ACTIVE",
				"Type": class,
				"Class": class,
				"UpdatedDateUTC": "/Date(1476389616437+0000)/",
			})
		};
		let mut accounts = vec![
			account(SALES, SALES_CODE, "Sales", "REVENUE"),
			account(COSTS, COSTS_CODE, "Advertising", "EXPENSE"),
			account(BANK, "090", "Checking", "ASSET"),
		];
		// not every account has a code, by the schema's `Payment.Code`
		accounts[2].as_object_mut().unwrap().remove("Code");
		json!(accounts)
	}

	// ---- what is asked of it ----

	/// A list's records past its filters, a page of them where one is asked
	/// for, by the schema's `where`, `ifModifiedSince`, `page` and `pageSize`.
	fn list(
		plural: &str,
		records: impl IntoIterator<Item = Json>,
		parts: &RequestParts,
	) -> Answer {
		let since = match parts.headers.first_raw("if-modified-since") {
			None => None,
			Some(since) => Some(
				Timestamp::parse_rfc3339(since)
					.ok_or_else(|| Refused::invalid("no time"))?,
			),
		};
		let mut held = Vec::new();
		for record in records {
			let is_newer = since.is_none_or(|since| {
				Self::time(&record["UpdatedDateUTC"]) > since
			});
			if is_newer && Self::matches(parts.get_param("where"), &record)? {
				held.push(record);
			}
		}
		let Some(page) = parts.get_param("page") else {
			return Ok((StatusCode::OK, Some(json!({ plural: held }))));
		};
		let number = |text: &str| {
			text.parse::<usize>()
				.ok()
				.filter(|number| *number > 0)
				.ok_or_else(|| Refused::invalid("no page"))
		};
		let page = number(page)?;
		// a size out of range is brought within it, by the documentation's
		// requests and responses
		let size =
			number(parts.get_param("pageSize").unwrap_or("100"))?.min(1_000);
		let count = held.len();
		Ok((
			StatusCode::OK,
			Some(json!({
				"Id": "2f9b1d9c-1b5c-4d0e-8f7a-3a6f0b1f2f55",
				"Status": "OK",
				"pagination": {
					"page": page,
					"pageSize": size,
					"pageCount": count.div_ceil(size),
					"itemCount": count,
				},
				plural: held
					.into_iter()
					.skip((page - 1) * size)
					.take(size)
					.collect::<Vec<_>>(),
			})),
		))
	}

	fn time(value: &Json) -> Timestamp {
		value
			.as_str()
			.and_then(|text| text.strip_prefix("/Date("))
			.and_then(|text| text.split('+').next())
			.and_then(|millis| millis.parse::<i64>().ok())
			.map(Timestamp::from_millis)
			.expect("the mock writes every time")
	}

	/// Whether `record` passes a `where`, fields compared as the schema's
	/// examples do: `Status=="ACTIVE" AND Type=="BANK"`.
	fn matches(
		filter: Option<&str>,
		record: &Json,
	) -> std::result::Result<bool, Refused> {
		for clause in filter.iter().flat_map(|text| text.split(" AND ")) {
			let (field, value) = clause
				.split_once("==")
				.ok_or_else(|| Refused::invalid("no such operator"))?;
			let value = serde_json::from_str::<Json>(value)
				.map_err(|_| Refused::invalid("no such value"))?;
			if record[field] != value {
				return Ok(false);
			}
		}
		Ok(true)
	}

	/// The documents of a write, sent alone or as a list.
	fn sent(body: &Json, plural: &str) -> std::result::Result<Json, Refused> {
		body[plural]
			.as_array()
			.and_then(|sent| sent.first())
			.cloned()
			.ok_or_else(|| Refused::invalid("nothing was sent"))
	}

	/// The day the books are closed up to, which nothing may be dated on or
	/// before.
	fn closed() -> Date { Date::from_civil(2025, 6, 30).unwrap() }

	fn open_day(value: &Json) -> std::result::Result<Date, Refused> {
		let day = value
			.as_str()
			.and_then(|day| Date::parse(day).ok())
			.ok_or_else(|| Refused::invalid("no such day"))?;
		match day > Self::closed() {
			true => Ok(day),
			false => Err(Refused::invalid(
				"The document cannot be dated in a locked period",
			)),
		}
	}

	/// Take what is owed as paid once nothing is, and as owed once something
	/// is.
	fn settle(&mut self, id: &str) {
		let Some(at) = self.invoices.iter().position(|held| held.id == id)
		else {
			return;
		};
		let is_owed = self.due(&self.invoices[at]) != Decimal::default();
		self.invoices[at].status = match is_owed {
			true => "AUTHORISED",
			false => "PAID",
		}
		.into();
	}

	fn create_invoice(&mut self, sent: &Json) -> Answer {
		let word =
			|key: &str| text(sent, key).ok_or_else(|| Refused::invalid(key));
		let kind = word("Type")?;
		let status = word("Status")?;
		if !matches!(status.as_str(), "DRAFT" | "SUBMITTED" | "AUTHORISED") {
			return Err(Refused::invalid("Status is not valid"));
		}
		if text(sent, "CurrencyCode").is_some_and(|code| code != "AUD") {
			return Err(Refused::invalid(
				"Organisation is not subscribed to currency",
			));
		}
		// 1. whom it is for, who is a customer or a supplier from then on
		let contact = text(&sent["Contact"], "ContactID")
			.ok_or_else(|| Refused::invalid("Contact"))?;
		if !self
			.contacts
			.iter()
			.any(|held| held["ContactID"] == json!(contact))
		{
			return Err(Refused::invalid("The Contact does not exist"));
		}
		// 2. its lines, each booked to something there is
		let line_amount_types = word("LineAmountTypes")?;
		let mut lines = Vec::new();
		for line in sent["LineItems"].as_array().into_iter().flatten() {
			// by its code, the one name of an account among the elements of a
			// line the documentation takes, so an id is passed over
			let code = text(line, "AccountCode");
			let account = match code.as_deref() {
				Some(SALES_CODE) => Some(SALES.to_string()),
				Some(COSTS_CODE) => Some(COSTS.to_string()),
				_ => None,
			};
			let item = text(line, "ItemCode");
			let is_known = code.is_some() == account.is_some()
				&& item.as_deref().is_none_or(|item| item == "HOUR");
			// a draft may be incomplete, "e.g. missing account codes"
			let is_booked =
				account.is_some() || item.is_some() || status == "DRAFT";
			if !is_known || !is_booked {
				return Err(Refused::invalid("Account code must be valid"));
			}
			let tax_type = match line_amount_types.as_str() {
				"NoTax" => "NONE".into(),
				_ => text(line, "TaxType").unwrap_or("NONE".into()),
			};
			if !["OUTPUT", "INPUT", "NONE"].contains(&tax_type.as_str()) {
				return Err(Refused::invalid(
					"The TaxType code does not exist",
				));
			}
			lines.push(MockLine {
				id: self.id("d"),
				description: text(line, "Description")
					.ok_or_else(|| Refused::invalid("Description"))?,
				quantity: decimal(&line["Quantity"])
					.ok_or_else(|| Refused::invalid("Quantity"))?,
				unit_amount: decimal(&line["UnitAmount"])
					.ok_or_else(|| Refused::invalid("UnitAmount"))?,
				account,
				item,
				tax_type,
			});
		}
		let id = self.id("a");
		let invoice = MockInvoice {
			number: text(sent, "InvoiceNumber").unwrap_or_else(|| {
				match kind.as_str() {
					// a receivable takes the next number, a bill none
					"ACCREC" => format!("INV-{:04}", self.made),
					_ => String::new(),
				}
			}),
			id,
			kind,
			contact,
			date: Self::open_day(&sent["Date"])?,
			due: Self::open_day(&sent["DueDate"])?,
			status,
			line_amount_types,
			lines,
			updated: Timestamp::now(),
		};
		let body = json!({ "Invoices": [self.invoice(&invoice)] });
		self.invoices.push(invoice);
		Ok((StatusCode::OK, Some(body)))
	}

	/// Set an invoice's status, by its status codes: a draft is approved or
	/// deleted, one approved is voided, and none with a payment is.
	fn update_invoice(&mut self, id: &str, sent: &Json) -> Answer {
		let at = self
			.invoices
			.iter()
			.position(|held| held.id == id)
			.ok_or_else(Refused::not_found)?;
		let status = text(sent, "Status")
			.ok_or_else(|| Refused::invalid("nothing was changed"))?;
		let is_open =
			!matches!(self.invoices[at].status.as_str(), "DRAFT" | "SUBMITTED");
		let is_paid = self.paid(id) != Decimal::default();
		let is_allowed = match (is_open, status.as_str()) {
			(false, "AUTHORISED" | "DELETED") => true,
			(true, "VOIDED") => {
				!is_paid && self.invoices[at].status == "AUTHORISED"
			}
			_ => false,
		};
		if !is_allowed {
			return Err(Refused::invalid(
				"Invoice not of valid status for modification",
			));
		}
		self.invoices[at].status = status;
		self.invoices[at].updated = Timestamp::now();
		let body = self.invoice(&self.invoices[at]);
		Ok((StatusCode::OK, Some(json!({ "Invoices": [body] }))))
	}

	fn create_payment(&mut self, sent: &Json) -> Answer {
		let invoice = text(&sent["Invoice"], "InvoiceID")
			.and_then(|id| self.invoices.iter().find(|held| held.id == id))
			.ok_or_else(|| Refused::invalid("Invoice could not be found"))?;
		if text(&sent["Account"], "AccountID").as_deref() != Some(BANK) {
			return Err(Refused::invalid("Account does not take payments"));
		}
		let amount = decimal(&sent["Amount"])
			.ok_or_else(|| Refused::invalid("Amount"))?;
		let owed = self.due(invoice);
		if invoice.status != "AUTHORISED"
			|| amount.millionths() > owed.millionths()
		{
			// the schema's example of it, in a 200
			return Ok((
				StatusCode::OK,
				Some(json!({
					"Payments": [{
						"PaymentID": "00000000-0000-0000-0000-000000000000",
						"HasValidationErrors": true,
						"ValidationErrors": [{
							"Message": "Payment amount exceeds the amount \
								outstanding on this document",
						}],
					}]
				})),
			));
		}
		let payment = MockPayment {
			invoice: invoice.id.clone(),
			date: Self::open_day(&sent["Date"])?,
			amount,
			status: "AUTHORISED",
			updated: Timestamp::now(),
			id: self.id("b"),
		};
		self.payments.push(payment.clone());
		self.settle(&payment.invoice);
		let body = json!({ "Payments": [self.payment(&payment)] });
		Ok((StatusCode::OK, Some(body)))
	}

	/// The status alone, sent flat, by
	/// <https://developer.xero.com/documentation/api/accounting/payments#post-payments>.
	fn delete_payment(&mut self, id: &str, sent: &Json) -> Answer {
		if text(sent, "Status").as_deref() != Some("DELETED") {
			return Err(Refused::invalid("A payment is only deleted"));
		}
		let at = self
			.payments
			.iter()
			.position(|held| held.id == id)
			.ok_or_else(Refused::not_found)?;
		if self.payments[at].status == "DELETED" {
			return Err(Refused::invalid("The payment is already deleted"));
		}
		self.payments[at].status = "DELETED";
		self.payments[at].updated = Timestamp::now();
		let invoice = self.payments[at].invoice.clone();
		self.settle(&invoice);
		let body = json!({ "Payments": [self.payment(&self.payments[at])] });
		Ok((StatusCode::OK, Some(body)))
	}

	/// Write each field sent over `contact`, a phone by its type.
	fn write_contact(
		&self,
		contact: &mut Json,
		sent: &Json,
	) -> std::result::Result<(), Refused> {
		if let Some(name) = text(sent, "Name") {
			// a name is one contact's, by the documentation of contacts
			let is_taken = self.contacts.iter().any(|held| {
				held["ContactID"] != contact["ContactID"]
					&& held["ContactStatus"] == json!("ACTIVE")
					&& held["Name"].as_str().is_some_and(|held| {
						held.to_lowercase() == name.to_lowercase()
					})
			});
			if is_taken {
				return Err(Refused::invalid(
					"The contact name is already assigned to another contact",
				));
			}
		}
		for key in ["Name", "FirstName", "LastName", "EmailAddress"] {
			if let Some(text) = text(sent, key) {
				contact[key] = json!(text);
			}
		}
		for phone in sent["Phones"].as_array().into_iter().flatten() {
			for held in contact["Phones"].as_array_mut().into_iter().flatten() {
				if held["PhoneType"] == phone["PhoneType"] {
					*held = phone.clone();
				}
			}
		}
		contact["UpdatedDateUTC"] = json!(wire_time(Timestamp::now()));
		Ok(())
	}

	fn create_contact(&mut self, sent: &Json) -> Answer {
		if text(sent, "Name").is_none_or(|name| name.is_empty()) {
			return Err(Refused::invalid("The Contact Name must be specified"));
		}
		let id = self.id("e");
		let mut contact = Self::contact(&id, Timestamp::now());
		self.write_contact(&mut contact, sent)?;
		let body = json!({ "Contacts": [contact] });
		self.contacts.push(contact);
		Ok((StatusCode::OK, Some(body)))
	}

	fn update_contact(&mut self, id: &str, sent: &Json) -> Answer {
		let at = self
			.contacts
			.iter()
			.position(|held| held["ContactID"] == json!(id))
			.ok_or_else(Refused::not_found)?;
		let mut contact = self.contacts[at].clone();
		self.write_contact(&mut contact, sent)?;
		let body = json!({ "Contacts": [contact] });
		self.contacts[at] = contact;
		Ok((StatusCode::OK, Some(body)))
	}

	/// The contacts, `IsCustomer` and `IsSupplier` set by their invoices, by the
	/// schema's `Contact`.
	fn list_contacts(&self, parts: &RequestParts) -> Answer {
		let has_archived = parts.get_param("includeArchived") == Some("true");
		let term = parts.get_param("searchTerm").map(str::to_lowercase);
		let contacts = self
			.contacts
			.iter()
			.filter(|contact| {
				has_archived || contact["ContactStatus"] == json!("ACTIVE")
			})
			.filter(|contact| {
				term.as_ref().is_none_or(|term| {
					["Name", "FirstName", "LastName", "EmailAddress"]
						.iter()
						.filter_map(|key| contact[*key].as_str())
						.any(|held| held.to_lowercase().contains(term))
				})
			})
			.map(|contact| {
				let has = |kind: &str| {
					self.invoices.iter().any(|invoice| {
						invoice.kind == kind
							&& contact["ContactID"] == json!(invoice.contact)
					})
				};
				let mut contact = contact.clone();
				contact["IsCustomer"] = json!(has("ACCREC"));
				contact["IsSupplier"] = json!(has("ACCPAY"));
				contact
			});
		Self::list("Contacts", contacts, parts)
	}

	/// The invoices, each list a parameter names by comma.
	fn list_invoices(&self, parts: &RequestParts) -> Answer {
		let named = |key: &str, held: &str| {
			parts
				.get_param(key)
				.is_none_or(|names| names.split(',').any(|name| name == held))
		};
		let term = parts.get_param("searchTerm").map(str::to_lowercase);
		let invoices = self
			.invoices
			.iter()
			.filter(|invoice| {
				named("InvoiceNumbers", &invoice.number)
					&& named("ContactIDs", &invoice.contact)
					&& named("Statuses", &invoice.status)
					&& term.as_ref().is_none_or(|term| {
						invoice.number.to_lowercase().contains(term)
					})
			})
			.map(|invoice| {
				let mut body = self.invoice(invoice);
				if parts.get_param("summaryOnly") == Some("true") {
					let body = body.as_object_mut().unwrap();
					for key in ["LineItems", "Payments", "CreditNotes"] {
						body.remove(key);
					}
				}
				body
			});
		Self::list("Invoices", invoices, parts)
	}

	fn answer(&mut self, parts: &RequestParts, sent: &Json) -> Answer {
		let found = |plural: &str, record: Option<Json>| match record {
			Some(record) => {
				Ok((StatusCode::OK, Some(json!({ plural: [record] }))))
			}
			None => Err(Refused::not_found()),
		};
		let whole = |body: Json| Ok((StatusCode::OK, Some(body)));
		// 1. the organization every request names
		let path = parts.path().iter().map(SmolStr::as_str).collect::<Vec<_>>();
		if path == ["Connections"] {
			return whole(json!([{
				"id": "e1eede29-f875-4a5d-8470-17f6a29a88b1",
				"authEventId": "d99ecdfe-391d-43d2-b834-17636ba90e8d",
				"tenantId": TENANT,
				"tenantType": "ORGANISATION",
				"tenantName": "Maple Florists Ltd",
				"createdDateUtc": "2019-07-09T23:40:30.1833130",
				"updatedDateUtc": "2020-05-15T01:35:13.8491980",
			}]));
		}
		let ["api.xro", "2.0", path @ ..] = path.as_slice() else {
			return Err(Refused::not_found());
		};
		if parts.headers.first_raw("xero-tenant-id") != Some(TENANT) {
			return Err(Refused(StatusCode::FORBIDDEN, json!(null)));
		}
		// 2. the operation
		match (parts.method().as_str(), path) {
			("GET", ["Organisation"]) => whole(json!({
				"Organisations": [{
					"OrganisationID": TENANT,
					"Name": "Maple Florists Ltd",
					"BaseCurrency": "AUD",
					"PeriodLockDate": wire_day(Self::closed()),
				}]
			})),
			("GET", ["Accounts"]) => {
				whole(json!({ "Accounts": Self::accounts() }))
			}
			("GET", ["TaxRates"]) => {
				let rate = |code: &str, name: &str, rate: u32| {
					json!({
						"Name": name,
						"TaxType": code,
						"Status": "ACTIVE",
						"EffectiveRate": rate,
					})
				};
				whole(json!({ "TaxRates": [
					rate("OUTPUT", "GST on Income", 10),
					rate("INPUT", "GST on Expenses", 10),
					rate("NONE", "BAS Excluded", 0),
				] }))
			}
			("GET", ["Items"]) => whole(json!({ "Items": [{
				"ItemID": "a4544d51-48f6-441f-a623-99ecbced6ab7",
				"Code": "HOUR",
				"Name": "An hour's work",
				"IsSold": true,
				"IsPurchased": true,
			}] })),
			("GET", ["Invoices"]) => self.list_invoices(parts),
			("PUT", ["Invoices"]) => {
				self.create_invoice(&Self::sent(sent, "Invoices")?)
			}
			("GET", ["Invoices", id]) => {
				let held = self.invoices.iter().find(|held| held.id == *id);
				found("Invoices", held.map(|held| self.invoice(held)))
			}
			("POST", ["Invoices", id]) => {
				self.update_invoice(id, &Self::sent(sent, "Invoices")?)
			}
			("POST", ["Invoices", id, "Email"]) => {
				match self.invoices.iter().any(|held| held.id == *id) {
					true => self.emails.push(id.to_string()),
					false => return Err(Refused::not_found()),
				}
				Ok((StatusCode::NO_CONTENT, None))
			}
			("GET", ["Payments"]) => {
				let payments =
					self.payments.iter().map(|held| self.payment(held));
				Self::list("Payments", payments, parts)
			}
			("PUT", ["Payments"]) => {
				self.create_payment(&Self::sent(sent, "Payments")?)
			}
			("GET", ["Payments", id]) => {
				let held = self.payments.iter().find(|held| held.id == *id);
				found("Payments", held.map(|held| self.payment(held)))
			}
			("POST", ["Payments", id]) => {
				self.delete_payment(id, sent)
			}
			("GET", ["Contacts"]) => self.list_contacts(parts),
			("PUT", ["Contacts"]) => {
				self.create_contact(&Self::sent(sent, "Contacts")?)
			}
			("GET", ["Contacts", id]) => {
				let held = self
					.contacts
					.iter()
					.find(|held| held["ContactID"] == json!(id));
				found("Contacts", held.cloned())
			}
			("POST", ["Contacts", id]) => {
				self.update_contact(id, &Self::sent(sent, "Contacts")?)
			}
			_ => Err(Refused::not_found()),
		}
	}
}

impl MockXero {
	fn books(&self) -> MutexGuard<'_, MockBooks> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	fn answer(&self, parts: RequestParts, body: Bytes) -> Result<Response> {
		let path = parts.path().join("/");
		// a pdf is asked for by its type, by the schema's `getInvoiceAsPdf`
		if path.ends_with("/pdf") {
			let id = &parts.path()[parts.path().len() - 2];
			let is_held =
				self.books().invoices.iter().any(|held| held.id == *id);
			let is_asked =
				parts.headers.first_raw("accept") == Some("application/pdf");
			return match (is_held, is_asked) {
				(true, true) => {
					Response::ok_body("%PDF-1.4 a receivable", MediaType::Pdf)
				}
				(true, false) => {
					Response::from_status(StatusCode::NOT_ACCEPTABLE)
				}
				(false, _) => Response::from_status(StatusCode::NOT_FOUND),
			}
			.xok();
		}
		// a limit is met before a key is looked at, and this one says no wait, by
		// <https://developer.xero.com/documentation/api/accounting/invoices#emailing-an-invoice>
		if path.ends_with("/Email") && self.books().emails_spent {
			return Response::from_status(StatusCode::TOO_MANY_REQUESTS)
				.with_header("x-rate-limit-problem", "invoice-email")
				.xok();
		}
		let sent = serde_json::from_slice::<Json>(&body).unwrap_or_default();
		// a key seen answers as it did, a refusal too, and with another request
		// is refused, by
		// <https://developer.xero.com/documentation/guides/idempotent-requests/idempotency/>
		let key = parts
			.headers
			.first_raw("idempotency-key")
			.map(str::to_string);
		let asked = format!("{} {path} {sent}", parts.method().as_str());
		let mut books = self.books();
		let held = key.as_ref().and_then(|key| books.keys.get(key)).cloned();
		let (status, body) = match (held, key) {
			(Some((same, answer)), _) if same == asked => answer,
			(Some(_), Some(key)) => {
				let Refused(status, body) = Refused::invalid(&format!(
					"Idempotency Key: {key} is used with a different request."
				));
				(status, Some(body))
			}
			(_, key) => {
				let answer = match books.answer(&parts, &sent) {
					Ok(answer) => answer,
					Err(Refused(status, body)) => (status, Some(body)),
				};
				if let Some(key) = key {
					books.keys.insert(key, (asked, answer.clone()));
				}
				answer
			}
		};
		match body {
			Some(body) => Response::from_status_body(
				status,
				body.to_string(),
				MediaType::Json,
			),
			None => Response::from_status(status),
		}
		.xok()
	}

	/// A delivery of `events`, signed as the schema says to check one.
	fn delivery(events: Json) -> Request {
		let body = json!({
			"events": events,
			"firstEventSequence": 1,
			"lastEventSequence": 1,
			"entropy": "S0m3r4Nd0mt3xt",
		})
		.to_string();
		let signature = BASE64_STANDARD
			.encode(HmacSha256::sign(HOOK_KEY.as_bytes(), body.as_bytes()));
		Request::post("changes/hook/xero")
			.with_header_raw("x-xero-signature", &signature)
			.with_header_raw("content-type", "application/json")
			.with_body(body)
	}

	/// An invoice of `tenant` changed, by the schema's example of an event.
	fn event(tenant: &str) -> Json {
		json!([{
			"resourceUrl": "https://api.xero.com/api.xro/2.0/Invoices/a1",
			"resourceId": "a0000000-0000-4000-8000-000000000001",
			"tenantId": tenant,
			"tenantType": "ORGANISATION",
			"eventCategory": "INVOICE",
			"eventType": "UPDATE",
			"eventDateUtc": "2020-05-15T01:35:13.849",
		}])
	}
}

impl VendorMock for MockXero {
	fn install(&self, app: &mut App) { app.add_plugins(XeroPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			MockXero::answer(&this, parts, body)
		})
	}

	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		let limited = |limit: &str, wait: Duration| {
			let wait = wait.as_secs_f64().ceil().to_string();
			Response::from_status(StatusCode::TOO_MANY_REQUESTS)
				.with_header("retry-after", &wait)
				.with_header("x-rate-limit-problem", limit)
		};
		match refusal {
			// both kinds of 401, by the FAQ on granular scopes, which spells it
			// so
			MockRefusal::LapsedToken => {
				Response::from_status(StatusCode::UNAUTHORIZED)
			}
			MockRefusal::RefusedScope => {
				Response::from_status(StatusCode::UNAUTHORIZED)
					.with_header("www-authenticate", "insufficent_scope")
			}
			MockRefusal::Forbidden => {
				Response::from_status(StatusCode::FORBIDDEN)
			}
			// by the FAQ on limits, and what names the limit by
			// https://github.com/XeroAPI/xero-node/issues/634
			MockRefusal::Throttled { wait } => limited("minute", wait),
			MockRefusal::QuotaSpent => {
				limited("day", Duration::from_secs(60 * 60))
			}
			MockRefusal::NotFound => {
				Response::from_status(StatusCode::NOT_FOUND)
			}
			// a page is a number, which never lapses
			MockRefusal::CursorExpired => return None,
			// in plain text, by
			// https://developer.xero.com/documentation/api/accounting/responsecodes
			MockRefusal::Unavailable => Response::from_status_body(
				StatusCode::SERVICE_UNAVAILABLE,
				"The Organisation is offline",
				MediaType::Text,
			),
		}
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut books = self.books();
		let now = Timestamp::now();
		match event {
			MockEvent::Arrives { resource } if resource == "contacts" => {
				let id = books.id("e");
				let mut contact = MockBooks::contact(&id, now);
				contact["Name"] = json!(format!("Newcomer {id}"));
				books.contacts.push(contact);
			}
			MockEvent::Arrives { .. } => {
				let id = books.id("a");
				let invoice = MockInvoice {
					number: format!("INV-{id}"),
					id,
					updated: now,
					..books.invoices[0].clone()
				};
				books.invoices.push(invoice);
			}
			MockEvent::Changes { resource } if resource == "contacts" => {
				books.contacts[0]["UpdatedDateUTC"] = json!(wire_time(now));
			}
			MockEvent::Changes { .. } => books.invoices[0].updated = now,
			// nothing in the books is ever gone
			MockEvent::Vanishes { resource } if resource == "contacts" => {
				books.contacts[2]["ContactStatus"] = json!("ARCHIVED");
				books.contacts[2]["UpdatedDateUTC"] = json!(wire_time(now));
			}
			MockEvent::Vanishes { .. } => {
				books.invoices[0].status = "VOIDED".into();
				books.invoices[0].updated = now;
			}
		}
	}
}

mod test {
	use super::*;

	/// An account of the organization, and what `product` says of it.
	fn scene(product: &str) -> String {
		format!(
			r#"<XeroAccount bx:ref="books" name="books" client_id="mock"
				secret="xero" hook_secret="xero-hook"/>
			<Xero account=$entity:books {product}/>"#
		)
	}

	fn transport(mock: &MockXero) -> MockTransport {
		MockTransport::new(mock.clone()).with_secret("xero-hook", HOOK_KEY)
	}

	/// The ids of what the mock starts with.
	fn accounting_ids(mock: &MockXero) -> AccountingMockIds {
		let books = mock.books();
		let refs = |kind: &str, direction: InvoiceDirection| {
			books
				.invoices
				.iter()
				.filter(|invoice| invoice.kind == kind)
				.map(|invoice| InvoiceRef {
					direction,
					id: InvoiceId::parse(&invoice.id).unwrap(),
				})
				.collect::<Vec<_>>()
		};
		let side = |invoices: Vec<InvoiceRef>, ids: [&str; 3]| {
			let [contact, account, tax_code] = ids;
			AccountingMockSide {
				invoices,
				contact: ContactId::parse(contact).unwrap(),
				account: LedgerAccountId::parse(account).unwrap(),
				item: LedgerItemId::parse("HOUR").unwrap(),
				tax_code: TaxCodeId::parse(tax_code).unwrap(),
			}
		};
		let emailed = mock.clone();
		AccountingMockIds {
			receivable: side(refs("ACCREC", InvoiceDirection::Receivable), [
				CUSTOMER, SALES, "OUTPUT",
			]),
			payable: side(refs("ACCPAY", InvoiceDirection::Payable), [
				SUPPLIER, COSTS, "INPUT",
			]),
			payments: books
				.payments
				.iter()
				.map(|payment| LedgerPaymentRef {
					direction: InvoiceDirection::Receivable,
					id: LedgerPaymentId::parse(&payment.id).unwrap(),
				})
				.collect(),
			bank: LedgerAccountId::parse(BANK).unwrap(),
			currency: Currency::parse("AUD").unwrap(),
			closed: Some(MockBooks::closed()),
			emailed: Arc::new(move |invoice| {
				emailed
					.books()
					.emails
					.iter()
					.filter(|id| *id == invoice.id.as_str())
					.count()
			}),
		}
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_accounting() {
		let mock = MockXero::default();
		let ids = accounting_ids(&mock);
		transport(&mock)
			.run(&scene(r#"verbs=["accounting"]"#), async move |scene| {
				let books = scene.handle::<AccountingClient>().await?;
				AccountingClient::run(books, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_contacts() {
		let mock = MockXero::default();
		let contact = |id: String| ContactId::parse(&id).unwrap();
		let ids = ContactMockIds {
			contacts: (1..=MANY)
				.map(|index| {
					contact(format!("c0000000-0000-4000-8000-{index:012x}"))
				})
				.collect(),
			archived: Some(contact(ARCHIVED.into())),
			contact: contact(CUSTOMER.into()),
			email: "Person1@Example.com".into(),
			details: ContactDetails {
				given_name: Some("Given".into()),
				family_name: Some("Family".into()),
				display_name: Some("Given Family".into()),
				email: Some("given@example.com".into()),
				phone: Some("+61 2 5550 1234".into()),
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
		transport(&MockXero::default())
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

	/// Ask the scene's router, as its owner does.
	async fn ask(scene: &MockScene, request: Request) -> Result<Json> {
		let router = scene
			.world()
			.with_state::<Query<Entity, With<Router>>, _>(|routers| {
				routers.iter().next()
			})
			.await
			.ok_or_else(|| bevyhow!("the scene has no router"))?;
		scene
			.world()
			.entity(router)
			.exchange(request)
			.await
			.into_result()
			.await?
			.json()
			.await
	}

	/// A receivable of one line, for the mock's customer.
	fn new_invoice(price: &str) -> NewInvoice {
		NewInvoice {
			direction: InvoiceDirection::Receivable,
			number: None,
			contact: ContactId::parse(CUSTOMER).unwrap(),
			dated: Date::from_civil(2026, 7, 1).unwrap(),
			due: Date::from_civil(2026, 7, 15).unwrap(),
			price_tax: PriceTax::Untaxed,
			lines: vec![NewInvoiceLine {
				description: "Consulting".into(),
				quantity: Decimal::parse("1").unwrap(),
				unit_price: UnitPrice {
					amount: Decimal::parse(price).unwrap(),
					currency: Currency::parse("AUD").unwrap(),
				},
				booking: LineBooking::Account(
					LedgerAccountId::parse(SALES).unwrap(),
				),
				tax_code: None,
			}],
		}
	}

	/// A draft is owed by nobody until it is approved, each once.
	#[beet::test]
	async fn drafts_then_approves() {
		let scene = format!(
			"<Router>{}</Router>",
			scene(
				r#"verbs=["xero/draft-invoice", "xero/approve-invoice", "accounting"]"#
			)
		);
		transport(&MockXero::default())
			.run(&scene, async move |scene| {
				// 1. drafted, the first reply lost
				scene.mock.fail_next(MockFault::LoseReply);
				let draft = || {
					Request::post("xero/draft-invoice")
						.with_json_body(&XeroDraftInvoiceInput {
							invoice: new_invoice("7777"),
							token: Some("one draft".into()),
						})
						.unwrap()
				};
				let drafted = ask(&scene, draft()).await?;
				drafted["status"].xpect_eq(json!("Unposted"));
				drafted["lines"][0]["booking"].xpect_eq(json!(
					LineBooking::Account(LedgerAccountId::parse(SALES)?)
				));
				// 2. the same token is the same draft
				ask(&scene, draft()).await?.xpect_eq(drafted.clone());
				// 3. approved, and approved again
				let invoice = InvoiceRef {
					direction: InvoiceDirection::Receivable,
					id: InvoiceId::parse(
						drafted["invoice"]["id"].as_str().unwrap(),
					)?,
				};
				for _ in 0..2 {
					let path = format!("xero/approve-invoice/{invoice}");
					ask(&scene, Request::post(path)).await?["status"]
						.xpect_eq(json!("Open"));
				}
				OK
			})
			.await
			.unwrap();
	}

	#[beet::test]
	async fn voids_a_draft() {
		transport(&MockXero::default())
			.run(
				&scene(r#"verbs=["accounting", "xero/draft-invoice"]"#),
				async move |scene| {
					let organization = scene
						.world()
						.with_state::<Query<&XeroOrganization>, _>(|query| {
							query.iter().next().cloned()
						})
						.await
						.unwrap();
					let draft = organization
						.draft_invoice(new_invoice("10"), CallToken::mint())
						.await?
						.invoice;
					let books = scene.handle::<AccountingClient>().await?;
					// asked twice, the second finding it done
					books.void_invoice(draft.clone()).await?;
					books.void_invoice(draft.clone()).await?;
					books
						.invoice(draft)
						.await?
						.unwrap()
						.status
						.xpect_eq(InvoiceStatus::Voided);
					OK
				},
			)
			.await
			.unwrap();
	}

	/// What Xero could not keep, or refuses within a `200`, is an error.
	#[beet::test]
	async fn refuses_what_is_not_kept() {
		let mock = MockXero::default();
		let paid = accounting_ids(&mock).receivable.invoices[1].clone();
		transport(&mock)
			.run(&scene(r#"verbs=["accounting"]"#), async move |scene| {
				let books = scene.handle::<AccountingClient>().await?;
				// 1. a fifth place, before anything is sent
				books
					.create_invoice(new_invoice("0.00005"), CallToken::mint())
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains("four places");
				scene.mock.calls().len().xpect_eq(0);
				// 2. more than is owed
				let err = books
					.record_payment(
						NewLedgerPayment {
							invoice: paid,
							amount: Money::parse_decimal(
								"1",
								Currency::parse("AUD")?,
							)?,
							paid: Date::from_civil(2026, 7, 1)?,
							account: LedgerAccountId::parse(BANK)?,
						},
						CallToken::mint(),
					)
					.await
					.unwrap_err();
				err.downcast_ref::<ApiError>()
					.unwrap()
					.failure
					.kind
					.xpect_eq(ApiFailureKind::Invalid);
				err.to_string().xpect_contains("exceeds the amount");
				OK
			})
			.await
			.unwrap();
	}

	#[beet::test]
	async fn says_the_days_emails_are_spent() {
		let mock = MockXero::default();
		let invoice = accounting_ids(&mock).receivable.invoices[1].clone();
		mock.books().emails_spent = true;
		transport(&mock)
			.run(&scene(r#"verbs=["accounting"]"#), async move |scene| {
				let books = scene.handle::<AccountingClient>().await?;
				let err = books
					.email_invoice(invoice, CallToken::mint())
					.await
					.unwrap_err();
				err.downcast_ref::<ApiError>()
					.unwrap()
					.failure
					.kind
					.xpect_eq(ApiFailureKind::QuotaSpent);
				OK
			})
			.await
			.unwrap();
	}

	#[beet::test]
	async fn says_whose_name_is_taken() {
		transport(&MockXero::default())
			.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
				let contacts = scene.handle::<ContactBook>().await?;
				let is_taken = |answer: Result<Contact>| {
					answer
						.unwrap_err()
						.downcast_ref::<ContactError>()
						.cloned()
						.xpect_eq(Some(ContactError::Taken {
							field: "display_name".into(),
						}));
				};
				let named = |name: &str| ContactDetails {
					display_name: Some(name.into()),
					..default()
				};
				// 1. by another, in either case
				is_taken(
					contacts
						.create(named("ridgeway university"), CallToken::mint())
						.await,
				);
				is_taken(
					contacts
						.update(ContactId::parse(SUPPLIER)?, ContactUpdate {
							display_name: FieldUpdate::Set(
								"Ridgeway University".into(),
							),
							..default()
						})
						.await,
				);
				// 2. by none, and by its own holder
				contacts
					.create(named("Ridgeway"), CallToken::mint())
					.await?;
				contacts
					.update(ContactId::parse(CUSTOMER)?, ContactUpdate {
						display_name: FieldUpdate::Set(
							"RIDGEWAY UNIVERSITY".into(),
						),
						..default()
					})
					.await?;
				OK
			})
			.await
			.unwrap();
	}

	/// A delivery wakes the feeds of its own organization alone.
	#[beet::test]
	async fn takes_its_deliveries() {
		transport(&MockXero::default())
			.run(
				&scene(r#"watch=["invoices", "contacts"]"#),
				async move |scene| {
					let hook = scene.hook().await?;
					ChangeChecks::new(&scene.mock)
						.hook(&hook, MockDeliveries {
							good: MockXero::delivery(MockXero::event(TENANT)),
							old: None,
						})
						.await?;
					let read = async |events: Json| {
						let (parts, body) =
							MockXero::delivery(events).into_parts();
						let body = body.into_bytes().await?;
						hook.hook.read(parts, body).await
					};
					let is_nothing = |delivery: HookDelivery| {
						matches!(
							delivery,
							HookDelivery::Changes(changes) if changes.is_empty()
						)
					};
					matches!(
						read(MockXero::event(TENANT)).await?,
						HookDelivery::Wake
					)
					.xpect_true();
					// another organization's, and the one proving an address
					is_nothing(read(MockXero::event("another")).await?)
						.xpect_true();
					is_nothing(read(json!([])).await?).xpect_true();
					// subscribed by hand
					hook.hook
						.register(
							Url::parse(
								"https://example.com/changes/hook/xero",
							)?,
							hook.minted.clone(),
						)
						.await
						.unwrap_err()
						.to_string()
						.xpect_contains("developer.xero.com/app/manage");
					OK
				},
			)
			.await
			.unwrap();
	}
}
