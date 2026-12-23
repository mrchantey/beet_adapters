//! [`Myob`], the books and contacts of one company file.
use crate::account::*;
use crate::feed::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// The books and contacts of the company file an account reaches, ie
/// `<Myob account=$entity:books currency="AUD" verbs=["accounting"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Myob>)]
pub struct Myob {
	/// The [`MyobAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The currency the file is kept in, `AUD` or `NZD`, which MYOB names in no
	/// answer.
	pub currency: SmolStr,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `invoices` and `contacts`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, a quarter of an hour by default.
	#[reflect(default)]
	pub every: Option<Duration>,
	/// The code of the tax code an untaxed line is written with,
	/// [`UNTAXED`](Self::UNTAXED) by default.
	#[reflect(default)]
	pub untaxed_code: Option<SmolStr>,
	/// The form an invoice is printed and emailed on, ie `Pre-Printed Invoice`,
	/// without which none is emailed.
	#[reflect(default)]
	pub form_template: Option<SmolStr>,
}

/// One company file, which [`Myob`] lands as its contracts. They are reached by
/// their handles.
#[derive(Debug, Clone)]
pub(crate) struct MyobCompanyFile {
	pub api: ApiClient,
	pub tenant: TenantRef,
	pub currency: Currency,
	pub untaxed_code: SmolStr,
	pub form_template: Option<SmolStr>,
}

/// A list of a company file, and which of it is asked for, by
/// [retrieving data](https://developer.myob.com/apis/business/api-overview/retrieving-data/).
#[derive(Debug, Clone)]
pub(crate) struct MyobList<'a> {
	pub path: &'a str,
	pub filter: Option<String>,
}

impl<'a> MyobList<'a> {
	/// The whole of the list at `path`.
	pub fn new(path: &'a str) -> Self { Self { path, filter: None } }
	pub fn with_filter(mut self, filter: impl Into<String>) -> Self {
		self.filter = Some(filter.into());
		self
	}
}

impl Myob {
	/// The code of a line with no tax to report.
	pub const UNTAXED: &'static str = "N-T";
	/// MYOB limits a key by the second and by the day and publishes neither
	/// number, so this is only a slow start: a refusal for pace is waited out.
	const PACE: Pace = Pace {
		at_once: 4,
		per_minute: 240,
		..Pace::UNLIMITED
	};
}

impl ProductTag for Myob {
	const ID: &'static str = "myob";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }

	/// By [granular data scopes](https://developer.myob.com/apis/business/api-overview/granular-data-scopes/),
	/// none of which reads alone. A verb of either direction needs both sides.
	fn scopes() -> Vec<ScopeNeed> {
		const BOTH_SIDES: &str = "sme-sales sme-purchases";
		const CUSTOMERS: &str = "sme-contacts-customer";
		[
			("accounting/invoices", BOTH_SIDES),
			("accounting/invoice", BOTH_SIDES),
			("accounting/find-invoice", BOTH_SIDES),
			("accounting/invoice-pdf", "sme-sales"),
			// the ledger holds the tax code of an untaxed line
			(
				"accounting/create-invoice",
				"sme-sales sme-purchases sme-general-ledger",
			),
			// the settings hold whom it is from and what it says
			("accounting/email-invoice", "sme-sales sme-company-settings"),
			("accounting/delete-invoice", BOTH_SIDES),
			// the journal says when a bill was entered
			(
				"watch/invoices",
				"sme-sales sme-purchases sme-general-ledger",
			),
			("accounting/payments", BOTH_SIDES),
			("accounting/record-payment", BOTH_SIDES),
			("accounting/remove-payment", BOTH_SIDES),
			("accounting/accounts", "sme-general-ledger"),
			("accounting/tax-codes", "sme-general-ledger"),
			("accounting/items", "sme-inventory"),
			(
				"accounting/contacts",
				"sme-contacts-customer sme-contacts-supplier",
			),
			("contacts/list", CUSTOMERS),
			("contacts/updated", CUSTOMERS),
			("contacts/get", CUSTOMERS),
			("contacts/find", CUSTOMERS),
			// the settings hold the tax codes a new customer must have
			(
				"contacts/create",
				"sme-contacts-customer sme-company-settings",
			),
			("contacts/update", CUSTOMERS),
			("watch/contacts", CUSTOMERS),
		]
		.into_iter()
		.map(|(used_by, scopes)| ScopeNeed {
			used_by,
			any_of: vec![ScopeSet::parse(scopes)],
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		// 1. the one client everything here is asked through
		let account = mount.vendor::<MyobAccount>()?;
		let auth = mount.account()?.auth(Audience::Account);
		let auth: Arc<dyn RequestAuth> = match &account.file_login {
			Some(name) => Arc::new(FileLogin {
				account: auth,
				login: mount.secret(name),
			}),
			None => auth,
		};
		let tenant = mount.tenant()?;
		let api = mount
			.transported(account.client(auth)?)?
			.with_tenant(tenant.clone(), TenantPlacement::Base);
		let file = MyobCompanyFile {
			api: mount.paced(api, Self::PACE)?,
			tenant,
			currency: Currency::parse(&self.currency)?,
			untaxed_code: self
				.untaxed_code
				.clone()
				.unwrap_or(Self::UNTAXED.into()),
			form_template: self.form_template.clone(),
		};

		// 2. its contracts, and what brings its changes
		mount.contract(AccountingClient::new(file.clone()))?;
		mount.contract(ContactBook::new(file.clone()))?;
		for resource in MyobResource::ALL {
			mount.feed(file.feed(resource));
		}
		OK
	}
}

impl ProductProvider for MyobCompanyFile {
	fn id(&self) -> &'static str { Myob::ID }
	fn describe(&self) -> String { format!("myob {:?}", self.tenant) }
}

impl MyobCompanyFile {
	/// How many a page holds, MYOB's own default.
	pub const PAGE: usize = 400;

	/// An error of MYOB's own kind for what it answered with no error, ie a
	/// list holding none.
	pub fn failure(
		action: &str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: Myob::ID.into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}

	/// Whether MYOB refused with this kind.
	pub fn is_failure(err: &BevyError, kind: ApiFailureKind) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.kind == kind)
	}

	/// Whether MYOB refused with one of these codes of its own.
	pub fn is_code(err: &BevyError, codes: &[&str]) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| codes.contains(&err.failure.code.as_str()))
	}

	/// The page `page` names of `lists`, one after another as if they were one,
	/// and which of them it is of.
	pub async fn page<T: DeserializeOwned>(
		&self,
		action: &'static str,
		lists: &[MyobList<'_>],
		page: Option<PageCursor>,
	) -> Result<(Paged<T>, usize)> {
		// 1. which list, and how far into it
		let (index, skip) = match &page {
			None => (0, 0),
			Some(page) => page
				.as_str()
				.split_once(':')
				.and_then(|(index, skip)| {
					Some((index.parse::<usize>().ok()?, skip.parse().ok()?))
				})
				.filter(|(index, _)| *index < lists.len())
				.ok_or_else(|| {
					bevyhow!("`{}` is no page of this list", page.as_str())
				})?,
		};
		// 2. ask
		let list = &lists[index];
		let mut request = Request::get(list.path)
			.with_param("$top", &Self::PAGE.to_string())
			.with_param("$skip", &skip.to_string());
		if let Some(filter) = &list.filter {
			request = request.with_param("$filter", filter);
		}
		let answer = self
			.api
			.send(action, request, Resend::Safe)
			.await?
			.json::<WireList<T>>()?;
		// 3. on through this one, then the next
		let next = match (answer.next_page_link, index + 1 < lists.len()) {
			(Some(_), _) => Some(format!("{index}:{}", skip + Self::PAGE)),
			(None, true) => Some(format!("{}:0", index + 1)),
			(None, false) => None,
		};
		let paged = Paged {
			items: answer.items,
			next: next.map(PageCursor::new),
		};
		(paged, index).xok()
	}

	/// Every record of `list`.
	pub async fn all<T: DeserializeOwned>(
		&self,
		action: &'static str,
		list: MyobList<'_>,
	) -> Result<Vec<T>> {
		let lists = [list];
		let mut found = Vec::new();
		let mut page = None;
		loop {
			let (answer, _) = self.page::<T>(action, &lists, page).await?;
			found.extend(answer.items);
			match answer.next {
				Some(next) => page = Some(next),
				None => return found.xok(),
			}
		}
	}

	/// The record at `path`, `None` where there is none.
	pub async fn one<T: DeserializeOwned>(
		&self,
		action: &'static str,
		path: String,
	) -> Result<Option<T>> {
		let request = Request::get(path);
		match self.api.send(action, request, Resend::Safe).await {
			Ok(response) => response.json::<T>()?.xsome().xok(),
			Err(err) if Self::is_failure(&err, ApiFailureKind::NotFound) => {
				None.xok()
			}
			Err(err) => Err(err),
		}
	}

	/// Create a record at `path`, answered whole, `look` saying where one whose
	/// reply was lost would show.
	pub async fn create<T: DeserializeOwned>(
		&self,
		action: &'static str,
		path: &str,
		body: &impl Serialize,
		look: &'static str,
	) -> Result<T> {
		let request = Request::post(path)
			.with_param(Self::WHOLE.0, Self::WHOLE.1)
			.with_json_body(body)?;
		self.api
			.send(action, request, Resend::Once { look })
			.await?
			.json()
	}

	/// What has a write answer the record it made, by MYOB's own
	/// [SDK](https://github.com/MYOB-Technology/AccountRight_Live_API_.Net_SDK).
	/// Without it the answer is only an address.
	pub const WHOLE: (&'static str, &'static str) = ("returnBody", "true");

	/// Remove the record at `path`. One already gone is as asked.
	pub async fn delete(&self, action: &'static str, path: String) -> Result {
		let request = Request::delete(path);
		match self.api.send(action, request, Resend::Safe).await {
			Ok(_) => OK,
			Err(err) if Self::is_failure(&err, ApiFailureKind::NotFound) => OK,
			Err(err) => Err(err),
		}
	}

	/// The preferences of the file.
	pub async fn preferences(
		&self,
		action: &'static str,
	) -> Result<WirePreferences> {
		self.api
			.send(action, Request::get("Company/Preferences"), Resend::Safe)
			.await?
			.json()
	}

	/// A text of a filter, a quote in it doubled.
	pub fn quote(text: &str) -> String {
		format!("'{}'", text.replace('\'', "''"))
	}

	/// A filter of those whose `field`, a time, is `since` or after.
	pub fn since(field: &str, since: Timestamp) -> String {
		let since = since.format_iso8601_secs();
		format!("{field} ge datetime'{}'", since.trim_end_matches('Z'))
	}

	/// Shared with a feed, which answers as its product does.
	pub fn shared(&self) -> Arc<dyn ProductProvider> { Arc::new(self.clone()) }
}
