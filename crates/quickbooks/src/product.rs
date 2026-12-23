//! [`QuickBooks`], the books and contacts of one company.
use crate::company::*;
use crate::feed::*;
use crate::hook::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use std::sync::Arc;

/// The books and contacts of the company an account signed in to, ie
/// `<QuickBooks account=$entity:books verbs=["accounting"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<QuickBooks>)]
pub struct QuickBooks {
	/// The [`QuickBooksAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The company by name or id, checked against the one signed in to.
	#[reflect(default)]
	pub tenant: Option<SmolStr>,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `invoices` and `contacts`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, five minutes by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

/// One company's part of the accounting API, which [`QuickBooks`] lands for its
/// contracts.
#[derive(Debug, Clone)]
pub(crate) struct QuickBooksCompany {
	pub api: ApiClient,
	pub tenant: TenantRef,
	pub locale: CompanyLocaleRef,
	/// Held while a contact is written, additions and updates of a list being
	/// taken
	/// [one after another](https://developer.intuit.com/app/developer/qbo/docs/learn/explore-the-quickbooks-online-api)
	/// alone.
	pub listing: Arc<async_lock::Mutex<()>>,
}

impl QuickBooks {
	/// The
	/// [schema](https://developer.intuit.com/app/developer/qbo/docs/learn/explore-the-quickbooks-online-api/minor-versions)
	/// asked for, the oldest Intuit still answers.
	pub(crate) const MINOR_VERSION: &'static str = "75";
	/// What Intuit
	/// [publishes](https://developer.intuit.com/app/developer/qbo/docs/learn/limits-and-throttles)
	/// for one app in one company, ten a second and 500 a minute.
	const PACE: Pace = Pace {
		at_once: 10,
		per_second: 10,
		per_minute: 500,
	};
}

impl ProductTag for QuickBooks {
	const ID: &'static str = "quickbooks";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	fn tenant(&self) -> Option<&str> { self.tenant.as_deref() }

	fn scopes() -> Vec<ScopeNeed> {
		[
			"accounting/invoices",
			"accounting/invoice",
			"accounting/find-invoice",
			"accounting/invoice-pdf",
			"accounting/create-invoice",
			"accounting/email-invoice",
			"accounting/void-invoice",
			"accounting/delete-invoice",
			"accounting/payments",
			"accounting/record-payment",
			"accounting/remove-payment",
			"accounting/contacts",
			"accounting/accounts",
			"accounting/tax-codes",
			"accounting/items",
			"contacts/list",
			"contacts/updated",
			"contacts/get",
			"contacts/find",
			"contacts/create",
			"contacts/update",
			"watch/invoices",
			"watch/contacts",
		]
		.into_iter()
		.map(|used_by| ScopeNeed {
			used_by,
			any_of: vec![ScopeSet::parse(QuickBooksAccount::SCOPE)],
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		// 1. the one client everything here is asked through
		let account = mount.vendor::<QuickBooksAccount>()?;
		let (base, hook_secret) =
			(account.base()?, account.hook_secret.clone());
		let tenant = mount.tenant()?;
		let api = mount
			.api(base, Audience::Account, QuickBooksReader)?
			.with_header("accept", "application/json")
			.with_tenant(tenant.clone(), TenantPlacement::Path {
				before: "company".into(),
			});
		let company = QuickBooksCompany {
			api: mount.paced(api, Self::PACE)?,
			tenant,
			locale: default(),
			listing: default(),
		};

		// 2. its contracts
		mount.contract(AccountingClient::new(company.clone()))?;
		mount.contract(ContactBook::new(company.clone()))?;

		// 3. what brings its changes
		for resource in QuickBooksResource::ALL {
			mount.feed(QuickBooksFeed {
				company: company.clone(),
				resource,
			});
		}
		if let Some(name) = &hook_secret {
			let token = mount.secret(name);
			mount.hook(QuickBooksHook { company, token });
		}
		OK
	}
}

impl ProductProvider for QuickBooksCompany {
	fn id(&self) -> &'static str { QuickBooks::ID }
	fn describe(&self) -> String { format!("quickbooks {:?}", self.tenant) }
}

impl QuickBooksCompany {
	/// How long a request id is relied on. Intuit names no end to one.
	const KEPT: Duration = Duration::from_secs(60 * 60);

	/// An error of QuickBooks' own kind for what it answered with no error, ie
	/// an invoice it no longer has.
	pub fn failure(
		action: &str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: QuickBooks::ID.into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}

	/// Whether QuickBooks refused with one of these
	/// [codes](https://developer.intuit.com/app/developer/qbo/docs/develop/troubleshooting/error-codes).
	pub fn is_code(err: &BevyError, codes: &[&str]) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| codes.contains(&err.failure.code.as_str()))
	}

	/// Read `path`, `None` where there is nothing by that id.
	pub async fn find<T: DeserializeOwned>(
		&self,
		action: &'static str,
		path: String,
	) -> Result<Option<T>> {
		let request = Request::get(path)
			.with_param("minorversion", QuickBooks::MINOR_VERSION);
		match self.api.send(action, request, Resend::Safe).await {
			Ok(response) => response.json::<T>()?.xsome().xok(),
			Err(err)
				if err.downcast_ref::<ApiError>().is_some_and(|err| {
					err.failure.kind == ApiFailureKind::NotFound
				}) =>
			{
				None.xok()
			}
			Err(err) => Err(err),
		}
	}

	/// Send a write under `token` as its
	/// [request id](https://developer.intuit.com/app/developer/qbo/docs/learn/learn-basic-field-definitions),
	/// a repeat of which answers as the first did, so one whose reply is lost
	/// is asked again and happens once.
	pub async fn write(
		&self,
		action: &'static str,
		request: Request,
		body: &Json,
		token: &CallToken,
	) -> Result<ApiResponse> {
		let request = Self::keyed(request, token).with_json_body(body)?;
		self.send_keyed(action, request).await
	}

	/// `request` under `token` and at the schema read here.
	pub fn keyed(request: Request, token: &CallToken) -> Request {
		request
			.with_param("requestid", &token.vendor_key().to_string())
			.with_param("minorversion", QuickBooks::MINOR_VERSION)
	}

	pub async fn send_keyed(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<ApiResponse> {
		let until = Timestamp::now() + Self::KEPT;
		self.api
			.send(action, request, Resend::Keyed { until })
			.await
	}
}
