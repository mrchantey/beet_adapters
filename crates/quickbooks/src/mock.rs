//! [`MockQuickBooks`], a company at QuickBooks Online, and the suites run over
//! it.
//!
//! Written from Intuit's own guides, beneath
//! <https://developer.intuit.com/app/developer/qbo/docs>, each named below by
//! the end of its address, and the schemas of its
//! [Java SDK](https://github.com/intuit/QuickBooks-V3-Java-SDK/tree/develop/ipp-v3-java-data/src/main/xsd).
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

/// The company of the sample deliveries of `develop/webhooks/data-objects`.
const REALM: &str = "310687";
const SALES: &str = "79";
const COSTS: &str = "80";
const BANK: &str = "35";
const CARD: &str = "41";
const ITEM: &str = "11";
/// A code of one ten percent rate, for a sale and for a purchase.
const GST: &str = "7";
const CUSTOMER: &str = "1";
const SUPPLIER: &str = "301";
const INACTIVE: &str = "299";
const HOOK_TOKEN: &str = "mock-verifier-token";
/// How many of each make three pages of a hundred.
const MANY: usize = 205;

/// A clone is the same company.
#[derive(Clone)]
struct MockQuickBooks(Arc<Mutex<MockBooks>>);

/// What the company holds, each record as it is answered.
struct MockBooks {
	is_united_states: bool,
	records: HashMap<&'static str, Vec<Json>>,
	/// What a deleted record leaves for change data capture.
	deleted: Vec<(&'static str, Json)>,
	/// The invoice and the address of each email sent.
	emails: Vec<(String, String)>,
	/// Each request id, the request it came with and its answer.
	requests: HashMap<String, (String, MockAnswer)>,
	/// The last id made.
	made: usize,
}

type MockAnswer = (StatusCode, Json);

/// What a refused request answers.
struct Refused(StatusCode, Json);

type Answer<T = Json> = std::result::Result<T, Refused>;

impl Refused {
	/// The shape of `develop/troubleshooting/handling-common-errors`.
	fn new(status: StatusCode, kind: &str, code: &str, detail: &str) -> Self {
		Self(
			status,
			json!({
				"Fault": {
					"Error": [{
						"Message": "An error of the mock",
						"Detail": detail,
						"code": code,
						"element": "",
					}],
					"type": kind,
				},
				"time": wire_time(Timestamp::now()),
			}),
		)
	}

	/// One of the validation faults of `develop/troubleshooting/error-codes`.
	fn invalid(code: &str, detail: &str) -> Self {
		Self::new(StatusCode::BAD_REQUEST, "ValidationFault", code, detail)
	}

	fn not_found() -> Self {
		Self::invalid(
			"610",
			"Object Not Found : Something you're trying to use has been made inactive",
		)
	}
}

/// To the second, as every sample writes one.
fn wire_time(time: Timestamp) -> String { time.format_iso8601_secs() }

fn hours_ago(hours: usize) -> String {
	wire_time(Timestamp::now() - Duration::from_secs(hours as u64 * 60 * 60))
}

fn text(value: &Json) -> Option<String> { value.as_str().map(str::to_string) }

fn decimal(value: &Json) -> Option<Decimal> {
	serde_json::from_value(value.clone()).ok()
}

/// Zero where there is none.
fn amount(value: &Json) -> i128 {
	decimal(value).unwrap_or_default().millionths()
}

/// To the cent, half away from zero, `learn/rest-api-features` rounding half
/// up.
fn cents(millionths: i128) -> i128 {
	let cent = 10_000;
	(millionths + cent / 2 * millionths.signum()) / cent * cent
}

fn number(millionths: i128) -> Json {
	json!(Decimal::from_millionths(millionths))
}

impl MockBooks {
	/// The day the books are closed up to, which nothing may be dated on or
	/// before.
	fn closed() -> Date { Date::from_civil(2025, 6, 30).unwrap() }

	fn new(is_united_states: bool) -> Self {
		let mut this = Self {
			is_united_states,
			records: default(),
			deleted: default(),
			emails: default(),
			requests: default(),
			made: 5_000,
		};
		this.seed_lists();
		this.seed_contacts();
		this.seed_transactions();
		this
	}

	fn currency(&self) -> &'static str {
		match self.is_united_states {
			true => "USD",
			false => "AUD",
		}
	}

	fn seed(
		&mut self,
		entity: &'static str,
		mut record: Json,
		updated: String,
	) {
		record["domain"] = json!("QBO");
		record["sparse"] = json!(false);
		if record["SyncToken"].is_null() {
			record["SyncToken"] = json!("0");
		}
		record["MetaData"] = json!({
			"CreateTime": updated,
			"LastUpdatedTime": updated,
		});
		self.records.entry(entity).or_default().push(record);
	}

	fn seed_lists(&mut self) {
		let updated = hours_ago(1_000);
		let account = |id: &str, name: &str, class: &str, kind: &str| {
			json!({
				"Id": id,
				"Name": name,
				"FullyQualifiedName": name,
				"Active": true,
				"Classification": class,
				"AccountType": kind,
				"CurrencyRef": { "value": self.currency() },
			})
		};
		let accounts = [
			account(SALES, "Sales of Product Income", "Revenue", "Income"),
			account(COSTS, "Advertising", "Expense", "Expense"),
			account(BANK, "Checking", "Asset", "Bank"),
			account(CARD, "Mastercard", "Liability", "Credit Card"),
		];
		for record in accounts {
			self.seed("Account", record, updated.clone());
		}
		for (id, name, kind) in
			[(ITEM, "Pump", "Service"), ("12", "Fountains", "Category")]
		{
			let record = json!({
				"Id": id,
				"Name": name,
				"Active": true,
				"Type": kind,
				"IncomeAccountRef": { "value": SALES },
			});
			self.seed("Item", record, updated.clone());
		}
		// as `workflows/calculate-sales-tax/automated-sales-tax-for-non-us-locales`
		// shows a code and its rates
		let rate = |id: &str, name: &str, value: u32| {
			json!({
				"Id": id,
				"Name": name,
				"Active": true,
				"RateValue": value,
			})
		};
		let rates = [
			rate("14", "GST (sales)", 10),
			rate("15", "GST (purchases)", 10),
			rate("16", "Free", 0),
		];
		for record in rates {
			self.seed("TaxRate", record, updated.clone());
		}
		let list = |id: &str| {
			json!({ "TaxRateDetail": [{
				"TaxRateRef": { "value": id },
				"TaxTypeApplicable": "TaxOnAmount",
				"TaxOrder": 0,
			}] })
		};
		for (id, name, sales, purchases) in
			[(GST, "GST", "14", "15"), ("8", "GST free", "16", "16")]
		{
			let record = json!({
				"Id": id,
				"Name": name,
				"Active": true,
				"Taxable": true,
				"TaxGroup": true,
				"SalesTaxRateList": list(sales),
				"PurchaseTaxRateList": list(purchases),
			});
			self.seed("TaxCode", record, updated.clone());
		}
		let company = json!({
			"Id": "1",
			"CompanyName": "Larry's Bakery",
			"Country": match self.is_united_states {
				true => "US",
				false => "AU",
			},
		});
		self.seed("CompanyInfo", company, updated);
	}

	/// A customer, a vendor, and people enough for three pages.
	fn seed_contacts(&mut self) {
		for index in 1..=MANY {
			let name = match index {
				1 => "Ridgeway University".to_string(),
				_ => format!("Person {index}"),
			};
			let record = json!({
				"Id": index.to_string(),
				"DisplayName": name,
				"Active": true,
				"Balance": 0,
				"PrimaryEmailAddr": {
					"Address": format!("Person{index}@Example.com"),
				},
			});
			self.seed("Customer", record, hours_ago(index));
		}
		let record = json!({
			"Id": INACTIVE,
			"DisplayName": "Long Gone (deleted)",
			"Active": false,
		});
		self.seed("Customer", record, hours_ago(300));
		for (id, name) in
			[(SUPPLIER, "Gateway Motors"), ("302", "Norton Lumber")]
		{
			let record =
				json!({ "Id": id, "DisplayName": name, "Active": true });
			self.seed("Vendor", record, hours_ago(100));
		}
	}

	/// Receivables of which one is paid, one partly and one void, and a few
	/// bills with one of them paid.
	fn seed_transactions(&mut self) {
		for index in 1..=MANY + 5 {
			let is_bill = index > MANY;
			let entity = if is_bill { "Bill" } else { "Invoice" };
			let contact = match index {
				1 | 2 => CUSTOMER.to_string(),
				index if index == MANY + 1 || index == MANY + 2 => {
					SUPPLIER.to_string()
				}
				_ if is_bill => "302".into(),
				index => index.to_string(),
			};
			let mut record = json!({
				"Id": (1_000 + index).to_string(),
				"DocNumber": format!("{entity}-{index}"),
				"TxnDate": "2026-03-01",
				"DueDate": "2026-03-31",
				"CurrencyRef": {
					"value": self.currency(),
					"name": "Dollar",
				},
				"LinkedTxn": [],
				"Line": [Self::seed_line(is_bill)],
				"TotalAmt": 40,
				"Balance": 40,
				"TxnTaxDetail": { "TotalTax": 0 },
			});
			if !self.is_united_states {
				record["GlobalTaxCalculation"] = json!("NotApplicable");
			}
			let contact_entity = match is_bill {
				true => "Vendor",
				false => "Customer",
			};
			record[format!("{contact_entity}Ref")] = json!({
				"value": contact,
				"name": self
					.find(contact_entity, &contact)
					.ok()
					.expect("the seeds have a contact")["DisplayName"],
			});
			if index == 4 {
				Self::zero(&mut record);
			}
			self.seed(entity, record, hours_ago(index));
		}
		// what was paid, each through the same door as any payment
		for (id, contact, paid) in [("1002", CUSTOMER, 40), ("1006", "6", 10)] {
			let sent = json!({
				"CustomerRef": { "value": contact },
				"TotalAmt": paid,
				"TxnDate": "2026-03-20",
				"DepositToAccountRef": { "value": BANK },
				"Line": [{
					"Amount": paid,
					"LinkedTxn": [{ "TxnId": id, "TxnType": "Invoice" }],
				}],
			});
			let payment = self.pay("Payment", &sent).ok().unwrap();
			self.set_updated("Payment", &payment["Id"], hours_ago(400));
			self.set_updated("Invoice", &json!(id), hours_ago(400));
		}
		let sent = json!({
			"VendorRef": { "value": "302" },
			"PayType": "Check",
			"CheckPayment": { "BankAccountRef": { "value": BANK } },
			"TotalAmt": 40,
			"TxnDate": "2026-03-20",
			"Line": [{
				"Amount": 40,
				"LinkedTxn": [{
					"TxnId": (1_000 + MANY + 3).to_string(),
					"TxnType": "Bill",
				}],
			}],
		});
		let payment = self.pay("BillPayment", &sent).ok().unwrap();
		self.set_updated("BillPayment", &payment["Id"], hours_ago(400));
		let bill = &sent["Line"][0]["LinkedTxn"][0]["TxnId"];
		self.set_updated("Bill", bill, hours_ago(400));
	}

	fn seed_line(is_bill: bool) -> Json {
		match is_bill {
			true => json!({
				"Id": "1",
				"Description": "Consulting",
				"Amount": 40,
				"DetailType": "AccountBasedExpenseLineDetail",
				"AccountBasedExpenseLineDetail": {
					"AccountRef": { "value": COSTS, "name": "Advertising" },
					"BillableStatus": "NotBillable",
				},
			}),
			false => json!({
				"Id": "1",
				"Description": "Consulting",
				"Amount": 40,
				"DetailType": "SalesItemLineDetail",
				"SalesItemLineDetail": {
					"ItemRef": { "value": ITEM, "name": "Pump" },
					"UnitPrice": 40,
					"Qty": 1,
				},
			}),
		}
	}

	fn set_updated(&mut self, entity: &str, id: &Json, updated: String) {
		let record = self
			.records
			.get_mut(entity)
			.into_iter()
			.flatten()
			.find(|record| record["Id"] == *id)
			.expect("the mock holds what it seeded");
		record["MetaData"]["LastUpdatedTime"] = json!(updated);
	}

	fn id(&mut self) -> String {
		self.made += 1;
		self.made.to_string()
	}

	// ---- what is asked of it ----

	fn list(&self, entity: &str) -> &[Json] {
		self.records
			.get(entity)
			.map(Vec::as_slice)
			.unwrap_or_default()
	}

	fn find(&self, entity: &str, id: &str) -> Answer<&Json> {
		self.list(entity)
			.iter()
			.find(|record| record["Id"] == json!(id))
			.ok_or_else(Refused::not_found)
	}

	fn find_mut(&mut self, entity: &str, id: &str) -> Answer<&mut Json> {
		self.records
			.get_mut(entity)
			.into_iter()
			.flatten()
			.find(|record| record["Id"] == json!(id))
			.ok_or_else(Refused::not_found)
	}

	/// By `learn/explore-the-quickbooks-online-api/data-queries`.
	fn query(&self, statement: &str) -> Answer {
		let refused = || Refused::invalid("4000", "QueryParserError");
		// 1. taken apart from its end
		let (rest, count) =
			statement.rsplit_once(" MAXRESULTS ").ok_or_else(refused)?;
		let (rest, position) =
			rest.rsplit_once(" STARTPOSITION ").ok_or_else(refused)?;
		let count = count.parse::<usize>().map_err(|_| refused())?;
		let position = position.parse::<usize>().map_err(|_| refused())?;
		if count > 1_000 || position == 0 {
			return Err(refused());
		}
		let rest = rest.strip_suffix(" ORDERBY Id").ok_or_else(refused)?;
		let rest = rest.strip_prefix("SELECT * FROM ").ok_or_else(refused)?;
		let (entity, clauses) = match rest.split_once(" WHERE ") {
			Some((entity, clauses)) => {
				(entity, clauses.split(" AND ").collect::<Vec<_>>())
			}
			None => (rest, Vec::new()),
		};
		if !self.records.contains_key(entity) {
			return Err(refused());
		}
		// 2. what is inactive is left out of a list unless asked for
		let has_inactive = clauses.contains(&"Active IN (true, false)");
		let mut held = Vec::new();
		for record in self.list(entity) {
			let mut is_held = has_inactive || record["Active"] != json!(false);
			for clause in &clauses {
				is_held &= *clause == "Active IN (true, false)"
					|| Self::matches(clause, record)?;
			}
			if is_held {
				held.push(record.clone());
			}
		}
		held.sort_by_key(|record| {
			text(&record["Id"]).and_then(|id| id.parse::<usize>().ok())
		});
		// 3. a page of them, none being no list at all
		let page = held
			.into_iter()
			.skip(position - 1)
			.take(count)
			.collect::<Vec<_>>();
		let response = match page.is_empty() {
			true => json!({}),
			false => json!({
				entity: page,
				"startPosition": position,
				"maxResults": page.len(),
			}),
		};
		Ok(json!({
			"QueryResponse": response,
			"time": wire_time(Timestamp::now()),
		}))
	}

	fn matches(clause: &str, record: &Json) -> Answer<bool> {
		let refused = || Refused::invalid("4001", "Invalid query");
		let mut words = clause.splitn(3, ' ');
		let (Some(field), Some(operator), Some(value)) =
			(words.next(), words.next(), words.next())
		else {
			return Err(refused());
		};
		let value = value
			.strip_prefix('\'')
			.and_then(|value| value.strip_suffix('\''))
			.ok_or_else(refused)?
			.replace("\\'", "'")
			.to_lowercase();
		// a time, a reference and an address are each beneath their field
		let held = match field {
			"MetaData.LastUpdatedTime" => {
				&record["MetaData"]["LastUpdatedTime"]
			}
			"PrimaryEmailAddr" => &record[field]["Address"],
			"CustomerRef" | "VendorRef" => &record[field]["value"],
			"DocNumber" | "DisplayName" | "Balance" => &record[field],
			_ => return Err(refused()),
		};
		let held = match held {
			Json::Null => return Ok(false),
			Json::String(text) => text.to_lowercase(),
			held => held.to_string(),
		};
		match operator {
			"=" => held == value,
			"LIKE" => held.contains(value.trim_matches('%')),
			">=" => {
				Timestamp::parse_rfc3339(&held.to_uppercase())
					>= Timestamp::parse_rfc3339(&value.to_uppercase())
			}
			">" => held.parse::<f64>().unwrap() > value.parse::<f64>().unwrap(),
			_ => return Err(refused()),
		}
		.xmap(Ok)
	}

	/// By `learn/explore-the-quickbooks-online-api/change-data-capture`.
	fn capture(&self, parts: &RequestParts) -> Answer {
		let since = parts
			.get_param("changedSince")
			.and_then(Timestamp::parse_rfc3339)
			.ok_or_else(|| Refused::invalid("2010", "changedSince"))?;
		let is_newer = |record: &&Json| {
			record["MetaData"]["LastUpdatedTime"]
				.as_str()
				.and_then(Timestamp::parse_rfc3339)
				.is_some_and(|updated| updated >= since)
		};
		let queries = parts
			.get_param("entities")
			.unwrap_or_default()
			.split(',')
			.map(|entity| {
				let deleted = self
					.deleted
					.iter()
					.filter(|(held, _)| *held == entity)
					.map(|(_, record)| record);
				let records = self
					.list(entity)
					.iter()
					.chain(deleted)
					.filter(is_newer)
					.collect::<Vec<_>>();
				match records.is_empty() {
					true => json!({}),
					false => json!({
						entity: records,
						"startPosition": 1,
						"maxResults": records.len(),
					}),
				}
			})
			.collect::<Vec<_>>();
		Ok(json!({
			"CDCResponse": [{ "QueryResponse": queries }],
			"time": wire_time(Timestamp::now()),
		}))
	}

	// ---- what is written to it ----

	fn open_day(value: &Json) -> Answer<Json> {
		let day = value
			.as_str()
			.and_then(|day| Date::parse(day).ok())
			.ok_or_else(|| Refused::invalid("2070", "Invalid Date"))?;
		match day > Self::closed() {
			true => Ok(value.clone()),
			false => Err(Refused::invalid(
				"6210",
				"The account period has closed and the account books cannot \
				 be updated through through the QBO Services API",
			)),
		}
	}

	/// Keep a record sent, answering with it.
	fn keep(&mut self, entity: &'static str, mut record: Json) -> Json {
		record["Id"] = json!(self.id());
		self.seed(entity, record, wire_time(Timestamp::now()));
		self.list(entity).last().cloned().unwrap()
	}

	/// The record a write is of, refused where it was since changed.
	fn current(&mut self, entity: &str, sent: &Json) -> Answer<&mut Json> {
		let id = text(&sent["Id"])
			.ok_or_else(|| Refused::invalid("2020", "Id is missing"))?;
		let held = self.find_mut(entity, &id)?;
		if held["SyncToken"] != sent["SyncToken"] {
			return Err(Refused::invalid(
				"5010",
				"Stale Object Error : You and another were working on this at \
				 the same time",
			));
		}
		Ok(held)
	}

	/// Count a change of `record`.
	fn touch(record: &mut Json) {
		let version = text(&record["SyncToken"])
			.and_then(|version| version.parse::<usize>().ok())
			.unwrap();
		record["SyncToken"] = json!((version + 1).to_string());
		record["MetaData"]["LastUpdatedTime"] =
			json!(wire_time(Timestamp::now()));
	}

	/// By `workflows/create-an-invoice`, and for its tax by
	/// `workflows/calculate-sales-tax`.
	fn enter(&mut self, entity: &'static str, sent: &Json) -> Answer {
		let is_bill = entity == "Bill";
		let mut record = sent.clone();
		// 1. whom it is with, in what and when
		let (contacts, key) = match is_bill {
			true => ("Vendor", "VendorRef"),
			false => ("Customer", "CustomerRef"),
		};
		let contact = text(&sent[key]["value"])
			.and_then(|id| self.find(contacts, &id).ok())
			.ok_or_else(|| Refused::invalid("2500", "Invalid Reference Id"))?;
		record[key]["name"] = contact["DisplayName"].clone();
		if sent["CurrencyRef"]["value"] != json!(self.currency()) {
			return Err(Refused::invalid(
				"6000",
				"Multi Currency should be enabled to perform this operation",
			));
		}
		Self::open_day(&sent["TxnDate"])?;
		if let Some(number) = text(&sent["DocNumber"]) {
			if number.len() > 21 {
				return Err(Refused::invalid("2050", "String is too long"));
			}
			let is_taken = self
				.list(entity)
				.iter()
				.any(|held| held["DocNumber"] == json!(number));
			if is_taken {
				return Err(Refused::invalid(
					"6140",
					"Duplicate Document Number Error",
				));
			}
		} else if !is_bill {
			record["DocNumber"] = json!((self.made + 1).to_string());
		}
		// 2. its lines and their tax
		let lines = self.enter_lines(is_bill, sent)?;
		let net = lines
			.iter()
			.map(|line| amount(&line["Amount"]))
			.sum::<i128>();
		let tax = self.tax(is_bill, sent, &lines)?;
		record["Line"] = json!(lines);
		if !is_bill {
			record["Line"].as_array_mut().unwrap().push(json!({
				"Amount": number(net),
				"DetailType": "SubTotalLineDetail",
				"SubTotalLineDetail": {},
			}));
		}
		record["TxnTaxDetail"]["TotalTax"] = number(tax);
		record["TotalAmt"] = number(net + tax);
		record["Balance"] = number(net + tax);
		record["LinkedTxn"] = json!([]);
		Ok(json!({ entity: self.keep(entity, record) }))
	}

	fn enter_lines(&self, is_bill: bool, sent: &Json) -> Answer<Vec<Json>> {
		let mut lines = Vec::new();
		for line in sent["Line"].as_array().into_iter().flatten() {
			let kind = text(&line["DetailType"]).unwrap_or_default();
			let detail = &line[kind.as_str()];
			let known = |key: &str, entity: &str| {
				text(&detail[key]["value"])
					.is_some_and(|id| self.find(entity, &id).is_ok())
			};
			let is_booked = match (is_bill, kind.as_str()) {
				(false, "SalesItemLineDetail")
				| (true, "ItemBasedExpenseLineDetail") => known("ItemRef", "Item"),
				(true, "AccountBasedExpenseLineDetail") => {
					known("AccountRef", "Account")
				}
				_ => false,
			};
			if !is_booked {
				return Err(Refused::invalid("2500", "Invalid Reference Id"));
			}
			// one with a price is checked against it
			if let Some(price) = decimal(&detail["UnitPrice"]) {
				let worked = cents(
					price.millionths() * amount(&detail["Qty"]) / 1_000_000,
				);
				if worked != amount(&line["Amount"]) {
					return Err(Refused::invalid(
						"6070",
						"Amount is not equal to UnitPrice * Qty",
					));
				}
			}
			let mut line = line.clone();
			line["Id"] = json!((lines.len() + 1).to_string());
			lines.push(line);
		}
		match lines.is_empty() {
			true => Err(Refused::invalid("2020", "Line is missing")),
			false => Ok(lines),
		}
	}

	/// The tax of `lines`, in millionths.
	fn tax(&self, is_bill: bool, sent: &Json, lines: &[Json]) -> Answer<i128> {
		let code = |line: &Json| {
			let kind = text(&line["DetailType"]).unwrap();
			text(&line[kind.as_str()]["TaxCodeRef"]["value"])
		};
		let kind = text(&sent["GlobalTaxCalculation"]);
		// 1. in the United States by whether each line is taxed, at 8%
		if self.is_united_states {
			let is_known = lines.iter().all(|line| {
				code(line).is_none_or(|code| code == "TAX" || code == "NON")
			});
			if kind.is_some()
				|| !is_known || (is_bill && !sent["TxnTaxDetail"].is_null())
			{
				return Err(Refused::invalid("6100", "Invalid TaxCode"));
			}
			let taxed = lines
				.iter()
				// an item is taxed unless its line says otherwise
				.filter(|line| {
					!is_bill && code(line).is_none_or(|code| code == "TAX")
				})
				.map(|line| amount(&line["Amount"]))
				.sum::<i128>();
			return Ok(cents(taxed * 8 / 100));
		}
		// 2. elsewhere each line says its code
		let is_coded = lines.iter().all(|line| {
			code(line).is_some_and(|code| self.find("TaxCode", &code).is_ok())
		});
		let taxed = lines
			.iter()
			.filter(|line| code(line).as_deref() == Some(GST))
			.map(|line| amount(&line["Amount"]))
			.sum::<i128>();
		match kind.as_deref() {
			Some("NotApplicable") if sent["TxnTaxDetail"].is_null() => Ok(0),
			Some("NotApplicable") => {
				Err(Refused::invalid("6170", "Invalid tax model"))
			}
			_ if !is_coded => Err(Refused::invalid(
				"6000",
				"Make sure all your transactions have a GST rate before you \
				 save.",
			)),
			Some("TaxInclusive") => {
				// what each rate comes to, by the rate its list has
				let detail = &sent["TxnTaxDetail"];
				let mut sum = 0;
				for line in detail["TaxLine"].as_array().into_iter().flatten() {
					let rate =
						text(&line["TaxLineDetail"]["TaxRateRef"]["value"])
							.and_then(|id| self.find("TaxRate", &id).ok())
							.ok_or_else(|| {
								Refused::invalid("2500", "TaxRateRef")
							})?;
					let is_of_kind =
						rate["Id"] != json!(if is_bill { "14" } else { "15" });
					if !is_of_kind {
						return Err(Refused::invalid("6000", "TaxRateRef"));
					}
					sum += amount(&line["Amount"]);
				}
				match sum == amount(&detail["TotalTax"]) {
					true => Ok(sum),
					false => Err(Refused::invalid("6000", "TotalTax")),
				}
			}
			_ => Ok(cents(taxed / 10)),
		}
	}

	/// By `workflows/manage-linked-transactions`.
	fn pay(&mut self, entity: &'static str, sent: &Json) -> Answer {
		let is_bill = entity == "BillPayment";
		let (target, key, link) = match is_bill {
			true => ("Bill", "VendorRef", "BillPaymentCheck"),
			false => ("Invoice", "CustomerRef", "Payment"),
		};
		Self::open_day(&sent["TxnDate"])?;
		// 1. what it is paid from or into
		let account = match (is_bill, sent["PayType"].as_str()) {
			(false, _) => &sent["DepositToAccountRef"],
			(true, Some("CreditCard")) => {
				&sent["CreditCardPayment"]["CCAccountRef"]
			}
			(true, _) => &sent["CheckPayment"]["BankAccountRef"],
		};
		let kind = text(&account["value"])
			.and_then(|id| self.find("Account", &id).ok())
			.and_then(|account| text(&account["AccountType"]));
		let is_kind = match sent["PayType"].as_str() {
			Some("CreditCard") => kind.as_deref() == Some("Credit Card"),
			_ => kind.as_deref() == Some("Bank"),
		};
		if !is_kind {
			return Err(Refused::invalid("2500", "Invalid Reference Id"));
		}
		// 2. what it pays
		let lines = sent["Line"].as_array().cloned().unwrap_or_default();
		for line in &lines {
			let id = text(&line["LinkedTxn"][0]["TxnId"])
				.ok_or_else(|| Refused::invalid("2020", "TxnId"))?;
			let held = self.find(target, &id)?;
			if held[key]["value"] != sent[key]["value"]
				|| line["LinkedTxn"][0]["TxnType"] != json!(target)
				|| amount(&held["Balance"]) < amount(&line["Amount"])
			{
				return Err(Refused::invalid(
					"6000",
					"A business validation error has occurred while processing \
					 your request",
				));
			}
		}
		// 3. kept, and no longer owed
		let mut record = sent.clone();
		record["CurrencyRef"] = json!({ "value": self.currency() });
		let record = self.keep(entity, record);
		for line in &lines {
			let id = text(&line["LinkedTxn"][0]["TxnId"]).unwrap();
			let held = self.find_mut(target, &id)?;
			held["Balance"] =
				number(amount(&held["Balance"]) - amount(&line["Amount"]));
			held["LinkedTxn"]
				.as_array_mut()
				.unwrap()
				.push(json!({ "TxnId": record["Id"], "TxnType": link }));
			Self::touch(held);
		}
		Ok(record)
	}

	/// Every amount and quantity none and every link cleared, by what
	/// `workflows/manage-linked-transactions` says a void does. The note is
	/// named by no guide.
	fn zero(record: &mut Json) {
		for line in record["Line"].as_array_mut().unwrap() {
			line["Amount"] = json!(0);
			let detail = &mut line["SalesItemLineDetail"];
			if detail.is_object() {
				detail["UnitPrice"] = json!(0);
				detail["Qty"] = json!(0);
			}
		}
		record["TotalAmt"] = json!(0);
		record["Balance"] = json!(0);
		record["TxnTaxDetail"]["TotalTax"] = json!(0);
		record["LinkedTxn"] = json!([]);
		record["PrivateNote"] = json!("Voided");
	}

	/// Take a record away, leaving what `capture` tells of one.
	fn remove(&mut self, entity: &'static str, id: &str) -> Json {
		let records = self.records.get_mut(entity).unwrap();
		let index = records
			.iter()
			.position(|record| record["Id"] == json!(id))
			.unwrap();
		let record = records.remove(index);
		// a payment's amounts are owed again
		let target = match entity {
			"Payment" => "Invoice",
			_ => "Bill",
		};
		if entity.ends_with("Payment") {
			for line in record["Line"].as_array().into_iter().flatten() {
				let owed = text(&line["LinkedTxn"][0]["TxnId"]).unwrap();
				if let Ok(held) = self.find_mut(target, &owed) {
					held["Balance"] = number(
						amount(&held["Balance"]) + amount(&line["Amount"]),
					);
					held["LinkedTxn"]
						.as_array_mut()
						.unwrap()
						.retain(|link| link["TxnId"] != json!(id));
					Self::touch(held);
				}
			}
		}
		let left = json!({
			"domain": "QBO",
			"status": "Deleted",
			"Id": id,
			"MetaData": { "LastUpdatedTime": wire_time(Timestamp::now()) },
		});
		self.deleted.push((entity, left));
		json!({ entity: { "status": "Deleted", "domain": "QBO", "Id": id } })
	}

	/// A name is one contact's among customers and vendors, by the error 6240.
	fn check_name(&self, id: &Json, name: &str) -> Answer<()> {
		let is_taken = ["Customer", "Vendor"]
			.iter()
			.flat_map(|entity| self.list(entity))
			.any(|held| {
				held["Id"] != *id
					&& held["DisplayName"].as_str().is_some_and(|held| {
						held.to_lowercase() == name.to_lowercase()
					})
			});
		match is_taken {
			true => Err(Refused::invalid(
				"6240",
				"The name supplied already exists.",
			)),
			false => Ok(()),
		}
	}

	fn write_contact(&mut self, entity: &'static str, sent: &Json) -> Answer {
		let mut record = sent.clone();
		if let Some(id) = text(&sent["Id"]) {
			let held = self.current(entity, sent)?;
			if sent["sparse"] == json!(true) {
				record = held.clone();
				for (key, value) in sent.as_object().unwrap() {
					record[key] = value.clone();
				}
			}
			// what is read only is as it was
			record["MetaData"] = held["MetaData"].clone();
			record["sparse"] = json!(false);
			let name = text(&record["DisplayName"]).unwrap_or_default();
			if name.is_empty() {
				return Err(Self::nameless());
			}
			self.check_name(&json!(id), &name)?;
			Self::touch(&mut record);
			*self.find_mut(entity, &id)? = record.clone();
			return Ok(json!({ entity: record }));
		}
		let name = text(&sent["DisplayName"]).unwrap_or_else(|| {
			["GivenName", "FamilyName"]
				.iter()
				.filter_map(|key| sent[*key].as_str())
				.collect::<Vec<_>>()
				.join(" ")
		});
		if name.is_empty() {
			return Err(Self::nameless());
		}
		self.check_name(&json!(null), &name)?;
		record["DisplayName"] = json!(name);
		record["Active"] = json!(true);
		Ok(json!({ entity: self.keep(entity, record) }))
	}

	fn nameless() -> Refused {
		Refused::invalid(
			"6080",
			"At least one of Title, GivenName, MiddleName, FamilyName, \
			 DisplayName, or Suffix is required",
		)
	}

	/// The entity a path names.
	fn entity(path: &str) -> Answer<&'static str> {
		[
			"Customer",
			"Vendor",
			"Invoice",
			"Bill",
			"Payment",
			"BillPayment",
			"Account",
			"Item",
			"TaxCode",
			"TaxRate",
		]
		.into_iter()
		.find(|entity| entity.to_lowercase() == path)
		.ok_or_else(Refused::not_found)
	}

	fn answer(&mut self, parts: &RequestParts, sent: &Json) -> Answer {
		let path = parts.path().iter().map(SmolStr::as_str).collect::<Vec<_>>();
		// 1. who signed in, by
		// `develop/authentication-and-authorization/openid-connect`
		if path == ["v1", "openid_connect", "userinfo"] {
			return Ok(
				json!({ "sub": "cf4c5e2b-4a4f-4d4a-9d1a-3b1f6f3d7f5a" }),
			);
		}
		// 2. the company every other request names
		let ["v3", "company", REALM, path @ ..] = path.as_slice() else {
			return Err(Refused::new(
				StatusCode::FORBIDDEN,
				"AuthorizationFault",
				"3100",
				"ApplicationAuthorizationFailed",
			));
		};
		if parts.get_param("minorversion") != Some("75") {
			return Err(Refused::invalid("2010", "minorversion"));
		}
		// 3. the operation
		match (parts.method().as_str(), path) {
			("GET", ["query"]) => {
				self.query(parts.get_param("query").unwrap_or_default())
			}
			("GET", ["cdc"]) => self.capture(parts),
			("GET", ["companyinfo", REALM]) => {
				Ok(json!({ "CompanyInfo": self.list("CompanyInfo")[0] }))
			}
			("GET", ["preferences"]) => Ok(json!({
				"Preferences": {
					"AccountingInfoPrefs": {
						"BookCloseDate": Self::closed().to_string(),
					},
					"CurrencyPrefs": {
						"MultiCurrencyEnabled": false,
						"HomeCurrency": { "value": self.currency() },
					},
				},
				"time": wire_time(Timestamp::now()),
			})),
			("GET", [entity, id]) => {
				let entity = Self::entity(entity)?;
				Ok(json!({ entity: self.find(entity, id)? }))
			}
			("POST", ["invoice", id, "send"]) => {
				let is_typed = parts.headers.first_raw("content-type")
					== Some("application/octet-stream");
				let address = parts
					.get_param("sendTo")
					.filter(|_| is_typed)
					.ok_or_else(|| Refused::invalid("2020", "sendTo"))?;
				let mut held = self.find("Invoice", id)?.clone();
				self.emails.push((id.to_string(), address.into()));
				held["EmailStatus"] = json!("EmailSent");
				Ok(json!({ "Invoice": held }))
			}
			("POST", [entity]) => {
				let entity = Self::entity(entity)?;
				self.write(entity, parts.get_param("operation"), sent)
			}
			_ => Err(Refused::not_found()),
		}
	}

	fn write(
		&mut self,
		entity: &'static str,
		operation: Option<&str>,
		sent: &Json,
	) -> Answer {
		let id = text(&sent["Id"]).unwrap_or_default();
		match (operation, entity) {
			(Some("void"), "Invoice") => {
				let held = self.current(entity, sent)?;
				Self::open_day(&held["TxnDate"])?;
				Self::zero(held);
				Self::touch(held);
				Ok(json!({ entity: held.clone() }))
			}
			(
				Some("delete"),
				"Invoice" | "Bill" | "Payment" | "BillPayment",
			) => {
				let held = self.current(entity, sent)?;
				Self::open_day(&held["TxnDate"])?;
				Ok(self.remove(entity, &id))
			}
			(None, "Invoice" | "Bill") => self.enter(entity, sent),
			(None, "Payment" | "BillPayment") => {
				Ok(json!({ entity: self.pay(entity, sent)? }))
			}
			(None, "Customer" | "Vendor") => self.write_contact(entity, sent),
			_ => Err(Refused::invalid("500", "Unsupported Operation")),
		}
	}
}

impl MockQuickBooks {
	fn new(is_united_states: bool) -> Self {
		Self(Arc::new(Mutex::new(MockBooks::new(is_united_states))))
	}

	fn books(&self) -> MutexGuard<'_, MockBooks> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	fn answer(&self, parts: RequestParts, body: Bytes) -> Result<Response> {
		let path = parts.path().join("/");
		if path.ends_with("/pdf") {
			let id = &parts.path()[parts.path().len() - 2];
			let is_held = self.books().find("Invoice", id).is_ok();
			let is_asked =
				parts.headers.first_raw("accept") == Some("application/pdf");
			return match is_held && is_asked {
				true => {
					Response::ok_body("%PDF-1.4 an invoice", MediaType::Pdf)
				}
				false => {
					let Refused(status, body) = Refused::not_found();
					Response::from_status_body(
						status,
						body.to_string(),
						MediaType::Json,
					)
				}
			}
			.xok();
		}
		let sent = serde_json::from_slice::<Json>(&body).unwrap_or_default();
		// a request id seen answers as it did, by
		// `learn/learn-basic-field-definitions`, and with another request is the
		// error 600
		let id = parts.get_param("requestid").map(str::to_string);
		let asked = format!("{} {path} {sent}", parts.method().as_str());
		let mut books = self.books();
		if parts.method().as_str() == "POST"
			&& id.as_ref().is_none_or(|id| id.len() > 50)
		{
			bevybail!("a write needs a request id of 50 letters at most");
		}
		let held = id.as_ref().and_then(|id| books.requests.get(id)).cloned();
		let (status, body) = match held {
			Some((same, answer)) if same == asked => answer,
			Some(_) => {
				let Refused(status, body) =
					Refused::invalid("600", "Duplicate request id");
				(status, body)
			}
			None => {
				let answer = match books.answer(&parts, &sent) {
					Ok(body) => (StatusCode::OK, body),
					Err(Refused(status, body)) => (status, body),
				};
				if let Some(id) = id {
					books.requests.insert(id, (asked, answer.clone()));
				}
				answer
			}
		};
		Response::from_status_body(status, body.to_string(), MediaType::Json)
			.xok()
	}

	/// A delivery of one change in `company`, by the CloudEvents of
	/// `develop/webhooks/data-objects`.
	fn delivery(company: &str, kind: &str) -> Request {
		let body = json!([{
			"specversion": "1.0",
			"id": "88cd52aa-33b6-4351-9aa4-47572edbd068",
			"source": "intuit.dsnBgbseACLLRZNxo2dfc4evmEJdxde58xeeYcZliOU=",
			"type": kind,
			"datacontenttype": "application/json",
			"time": "2025-09-10T21:31:25.179550Z",
			"intuitentityid": "1234",
			"intuitaccountid": company,
			"data": {},
		}])
		.to_string();
		let signature = BASE64_STANDARD
			.encode(HmacSha256::sign(HOOK_TOKEN.as_bytes(), body.as_bytes()));
		Request::post("changes/hook/quickbooks")
			.with_header_raw("intuit-signature", &signature)
			.with_header_raw("content-type", "application/json")
			.with_body(body)
	}
}

impl VendorMock for MockQuickBooks {
	fn install(&self, app: &mut App) { app.add_plugins(QuickBooksPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			MockQuickBooks::answer(&this, parts, body)
		})
	}

	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		let fault = |status: StatusCode, kind: &str, code: &str, text: &str| {
			let Refused(status, body) = Refused::new(status, kind, code, text);
			Response::from_status_body(
				status,
				body.to_string(),
				MediaType::Json,
			)
		};
		match refusal {
			MockRefusal::LapsedToken => fault(
				StatusCode::UNAUTHORIZED,
				"AuthenticationFault",
				"3200",
				"Token expired",
			),
			MockRefusal::RefusedScope => fault(
				StatusCode::FORBIDDEN,
				"AuthorizationFault",
				"3100",
				"ApplicationAuthorizationFailed",
			),
			MockRefusal::Forbidden => fault(
				StatusCode::FORBIDDEN,
				"AuthorizationFault",
				"5020",
				"Permission Denied Error",
			),
			// `learn/limits-and-throttles` names no header, and says a minute
			MockRefusal::Throttled { wait } => {
				Response::from_status(StatusCode::TOO_MANY_REQUESTS)
					.with_header(
						"retry-after",
						&wait.as_secs_f64().ceil().to_string(),
					)
			}
			MockRefusal::NotFound => {
				let Refused(status, body) = Refused::not_found();
				Response::from_status_body(
					status,
					body.to_string(),
					MediaType::Json,
				)
			}
			// the month's calls spent say nothing documented, and a page is a
			// number, which never lapses
			MockRefusal::QuotaSpent | MockRefusal::CursorExpired => {
				return None;
			}
			MockRefusal::Unavailable => fault(
				StatusCode::SERVICE_UNAVAILABLE,
				"SystemFault",
				"150",
				"Company is under maintenance",
			),
		}
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut books = self.books();
		let entity = |resource: &SmolStr| match resource.as_str() {
			"contacts" => "Customer",
			_ => "Invoice",
		};
		match event {
			MockEvent::Arrives { resource } => {
				let entity = entity(&resource);
				let mut record = books.list(entity)[0].clone();
				record["SyncToken"] = json!("0");
				if entity == "Customer" {
					record["DisplayName"] =
						json!(format!("Newcomer {}", books.made));
				}
				books.keep(entity, record);
			}
			MockEvent::Changes { resource } => {
				let records = books.records.get_mut(entity(&resource));
				MockBooks::touch(&mut records.unwrap()[0]);
			}
			// deleted, or for a customer merged into another
			MockEvent::Vanishes { resource } => {
				let entity = entity(&resource);
				let id = text(&books.list(entity)[0]["Id"]).unwrap();
				books.remove(entity, &id);
			}
		}
	}
}

mod test {
	use super::*;

	/// An account of the company, and what `product` says of it.
	fn scene(product: &str) -> String {
		format!(
			r#"<QuickBooksAccount bx:ref="books" name="books" client_id="mock"
				client_secret="quickbooks-app" secret="quickbooks"
				hook_secret="quickbooks-hook"/>
			<QuickBooks account=$entity:books {product}/>"#
		)
	}

	fn transport(mock: &MockQuickBooks) -> MockTransport {
		MockTransport::new(mock.clone())
			.with_secret("quickbooks-hook", HOOK_TOKEN)
			.with_fact("realmId", REALM)
	}

	/// The ids of what the mock starts with.
	fn accounting_ids(mock: &MockQuickBooks) -> AccountingMockIds {
		let books = mock.books();
		let refs = |entity: &str, direction: InvoiceDirection| {
			books
				.list(entity)
				.iter()
				.map(|record| InvoiceRef {
					direction,
					id: InvoiceId::parse(record["Id"].as_str().unwrap())
						.unwrap(),
				})
				.collect::<Vec<_>>()
		};
		let side =
			|invoices: Vec<InvoiceRef>, contact: String, account: &str| {
				AccountingMockSide {
					invoices,
					contact: ContactId::parse(&contact).unwrap(),
					account: LedgerAccountId::parse(account).unwrap(),
					item: LedgerItemId::parse(ITEM).unwrap(),
					tax_code: TaxCodeId::parse(GST).unwrap(),
				}
			};
		let emailed = mock.clone();
		AccountingMockIds {
			receivable: side(
				refs("Invoice", InvoiceDirection::Receivable),
				format!("customer:{CUSTOMER}"),
				SALES,
			),
			payable: side(
				refs("Bill", InvoiceDirection::Payable),
				format!("vendor:{SUPPLIER}"),
				COSTS,
			),
			payments: books
				.list("Payment")
				.iter()
				.map(|payment| LedgerPaymentRef {
					direction: InvoiceDirection::Receivable,
					id: LedgerPaymentId::parse(payment["Id"].as_str().unwrap())
						.unwrap(),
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
					.filter(|(id, _)| id == invoice.id.as_str())
					.count()
			}),
		}
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_accounting() {
		let mock = MockQuickBooks::new(false);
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
		let contact =
			|id: &str| ContactId::parse(&format!("customer:{id}")).unwrap();
		let ids = ContactMockIds {
			contacts: (1..=MANY)
				.map(|index| contact(&index.to_string()))
				.collect(),
			archived: Some(contact(INACTIVE)),
			contact: contact(CUSTOMER),
			email: "Person1@Example.com".into(),
			details: ContactDetails {
				given_name: Some("Given".into()),
				family_name: Some("Family".into()),
				display_name: Some("Given Family".into()),
				email: Some("given@example.com".into()),
				phone: Some("+61 2 5550 1234".into()),
				company_name: Some("Family Florists".into()),
				custom_fields: default(),
			},
		};
		transport(&MockQuickBooks::new(false))
			.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
				let contacts = scene.handle::<ContactBook>().await?;
				ContactBook::run(contacts, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn feeds_its_changes() {
		transport(&MockQuickBooks::new(false))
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

	#[beet::test]
	async fn takes_a_delivery() {
		transport(&MockQuickBooks::new(false))
			.run(&scene(r#"watch=["invoices"]"#), async move |scene| {
				let hook = scene.hook().await?;
				let updated = "qbo.invoice.updated.v1";
				ChangeChecks::new(&scene.mock)
					.hook(&hook, MockDeliveries {
						good: MockQuickBooks::delivery(REALM, updated),
						// QuickBooks signs no time
						old: None,
					})
					.await?;
				// another company's, or of what is not watched, is no news
				for (company, kind) in
					[("310688", updated), (REALM, "qbo.estimate.updated.v1")]
				{
					let (parts, body) =
						MockQuickBooks::delivery(company, kind).into_parts();
					let body = body.into_bytes().await?;
					matches!(
						hook.hook.read(parts, body).await?,
						HookDelivery::Changes(changes) if changes.is_empty()
					)
					.xpect_true();
				}
				// subscribed by hand
				hook.hook
					.register(
						Url::parse(
							"https://example.com/changes/hook/quickbooks",
						)?,
						hook.minted.clone(),
					)
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains("developer.intuit.com");
				OK
			})
			.await
			.unwrap();
	}

	fn decimal(text: &str) -> Decimal { Decimal::parse(text).unwrap() }

	/// One line of an item, in the currency of the United States.
	fn new_invoice(
		direction: InvoiceDirection,
		price_tax: PriceTax,
		tax_code: Option<&str>,
	) -> NewInvoice {
		NewInvoice {
			direction,
			number: None,
			contact: ContactId::parse(match direction {
				InvoiceDirection::Receivable => "customer:1",
				InvoiceDirection::Payable => "vendor:301",
			})
			.unwrap(),
			dated: Date::from_civil(2026, 7, 1).unwrap(),
			due: Date::from_civil(2026, 7, 15).unwrap(),
			price_tax,
			lines: vec![NewInvoiceLine {
				description: "Consulting".into(),
				quantity: decimal("2"),
				unit_price: UnitPrice {
					amount: decimal("12.5"),
					currency: Currency::parse("USD").unwrap(),
				},
				booking: LineBooking::Item(LedgerItemId::parse(ITEM).unwrap()),
				tax_code: tax_code.map(|code| TaxCodeId::parse(code).unwrap()),
			}],
		}
	}

	/// The United States says only whether a line is taxed.
	#[beet::test]
	async fn keeps_the_books_of_the_united_states() {
		use InvoiceDirection::*;
		transport(&MockQuickBooks::new(true))
			.run(&scene(r#"verbs=["accounting"]"#), async move |scene| {
				let books = scene.handle::<AccountingClient>().await?;
				let enter = async |invoice: NewInvoice| {
					let sent = books
						.create_invoice(invoice, CallToken::mint())
						.await?;
					books
						.invoice(sent.invoice.clone())
						.await?
						.xpect_eq(Some(sent.clone()));
					sent.xok::<BevyError>()
				};
				// 1. taxed and not, each by its code
				let codes = books.tax_codes().await?;
				codes
					.iter()
					.map(|code| code.id.as_str())
					.collect::<Vec<_>>()
					.xpect_eq(vec!["TAX", "NON"]);
				let taxed = enter(new_invoice(
					Receivable,
					PriceTax::Excluded,
					Some("TAX"),
				))
				.await?;
				taxed.price_tax.xpect_eq(PriceTax::Excluded);
				taxed.total.to_string().xpect_eq("27.00 USD");
				let untaxed =
					enter(new_invoice(Receivable, PriceTax::Untaxed, None))
						.await?;
				untaxed.price_tax.xpect_eq(PriceTax::Untaxed);
				untaxed.total.to_string().xpect_eq("25.00 USD");
				enter(new_invoice(Payable, PriceTax::Untaxed, None))
					.await?
					.total
					.to_string()
					.xpect_eq("25.00 USD");

				// 2. what it has no place for is never sent
				let sent = scene.mock.calls().len();
				books
					.create_invoice(
						new_invoice(
							Receivable,
							PriceTax::Included,
							Some("TAX"),
						),
						CallToken::mint(),
					)
					.await
					.unwrap_err()
					.downcast_ref::<Unsupported>()
					.xpect_some();
				books
					.create_invoice(
						new_invoice(Payable, PriceTax::Excluded, Some("TAX")),
						CallToken::mint(),
					)
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains("no tax on a bill");
				scene.mock.calls().len().xpect_eq(sent);
				books
					.supports(AccountingAbility::TaxInclusivePrices)
					.xpect_false();
				OK
			})
			.await
			.unwrap();
	}

	/// What QuickBooks could not keep is refused before it is sent, and a bill
	/// is paid by card where its account is one.
	#[beet::test]
	async fn refuses_what_is_not_kept() {
		use InvoiceDirection::*;
		transport(&MockQuickBooks::new(true))
			.run(&scene(r#"verbs=["accounting"]"#), async move |scene| {
				let books = scene.handle::<AccountingClient>().await?;
				let mut long = new_invoice(Receivable, PriceTax::Untaxed, None);
				long.number = Some("a-number-of-23-letters!".into());
				let mut stranger =
					new_invoice(Receivable, PriceTax::Untaxed, None);
				stranger.contact = ContactId::parse("vendor:301")?;
				for (invoice, message) in
					[(long, "longer than"), (stranger, "`customer:`")]
				{
					books
						.create_invoice(invoice, CallToken::mint())
						.await
						.unwrap_err()
						.to_string()
						.xpect_contains(message);
				}
				let bill = books
					.create_invoice(
						new_invoice(Payable, PriceTax::Untaxed, None),
						CallToken::mint(),
					)
					.await?;
				books
					.record_payment(
						NewLedgerPayment {
							invoice: bill.invoice.clone(),
							account: LedgerAccountId::parse(CARD)?,
							amount: bill.total,
							paid: bill.dated,
						},
						CallToken::mint(),
					)
					.await?;
				books
					.invoice(bill.invoice)
					.await?
					.unwrap()
					.status
					.xpect_eq(InvoiceStatus::Paid);
				OK
			})
			.await
			.unwrap();
	}

	/// A name is shared by customers and vendors, and a contact of either list
	/// is updated in it.
	#[beet::test]
	async fn updates_a_vendor() {
		transport(&MockQuickBooks::new(false))
			.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
				let contacts = scene.handle::<ContactBook>().await?;
				let id = ContactId::parse("vendor:302")?;
				let set = |name: &str| ContactUpdate {
					display_name: FieldUpdate::Set(name.into()),
					..default()
				};
				contacts
					.update(id.clone(), set("Norton Timber"))
					.await?
					.details
					.display_name
					.xpect_eq(Some("Norton Timber".into()));
				contacts
					.update(id, set("Ridgeway University"))
					.await
					.unwrap_err()
					.downcast_ref::<ContactError>()
					.cloned()
					.xpect_eq(Some(ContactError::Taken {
						field: "display_name".into(),
					}));
				// an id that names neither list is nobody's
				contacts.get(ContactId::parse("302")?).await?.xpect_none();
				OK
			})
			.await
			.unwrap();
	}

	/// Production signs in through a hosted address, whose landing is pasted.
	#[beet::test]
	fn redirects_to_a_hosted_address() {
		let account = |redirect: Option<&str>| QuickBooksAccount {
			name: "books".into(),
			client_id: "mock".into(),
			client_secret: "app".into(),
			secret: "session".into(),
			hook_secret: None,
			redirect: redirect.map(SmolStr::new),
			sandbox: false,
		};
		// `learn/scopes`: `openid` with one of `profile`, `email`, `phone` and
		// `address`
		let sign_in = account(None)
			.sign_in(&SecretStore::new(MemorySecretStore::default()))
			.unwrap();
		match sign_in {
			VendorSignIn::Person { scopes, .. } => {
				scopes.xpect_eq(ScopeSet::parse("openid profile"));
			}
			_ => panic!("a person signs in"),
		}
		let read = |redirect: Option<&str>| {
			let sign_in = account(redirect)
				.sign_in(&SecretStore::new(MemorySecretStore::default()))?;
			match sign_in {
				VendorSignIn::Person {
					client, methods, ..
				} => {
					let port = client
						.redirect
						.port
						.unwrap_or(RedirectShape::PASTED_PORT);
					(client.redirect.uri(port), methods).xok()
				}
				_ => bevybail!("a person signs in"),
			}
		};
		for address in [
			"https://books.example.org/callback",
			"https://books.example.org:8443/a/b",
			"https://books.example.org",
		] {
			let (uri, methods) = read(Some(address)).unwrap();
			uri.xpect_eq(address);
			methods.xpect_eq(vec![SignInMethod::PastedRedirect]);
		}
		read(None)
			.unwrap()
			.0
			.xpect_eq("http://localhost:8742/callback");
		read(Some("http://books.example.org")).unwrap_err();
	}
}
