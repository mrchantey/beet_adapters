//! [`Xero`], the books and contacts of one organization.
use crate::feed::*;
use crate::hook::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// The books and contacts of one organization an account reaches, ie
/// `<Xero account=$entity:books verbs=["accounting"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Xero>)]
pub struct Xero {
	/// The [`XeroAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The organization by name or id, needed where the account reaches
	/// several.
	#[reflect(default)]
	pub tenant: Option<SmolStr>,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `invoices` and `contacts`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, half an hour by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

/// One organization's part of the accounting API, which [`Xero`] lands for its
/// own verbs. The contracts are reached by their handles.
#[derive(Debug, Clone, Component)]
pub struct XeroOrganization {
	pub(crate) api: ApiClient,
	pub(crate) tenant: TenantRef,
}

impl Xero {
	/// What Xero publishes for one app in one organization, its day's 1,000
	/// or 5,000 being beyond a pace.
	const PACE: Pace = Pace {
		at_once: 5,
		per_minute: 60,
		..Pace::UNLIMITED
	};
}

impl ProductTag for Xero {
	const ID: &'static str = "xero";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	fn tenant(&self) -> Option<&str> { self.tenant.as_deref() }

	fn scopes() -> Vec<ScopeNeed> {
		let read = |area: &str| {
			vec![
				ScopeSet::parse(&format!("accounting.{area}.read")),
				ScopeSet::parse(&format!("accounting.{area}")),
			]
		};
		let write =
			|area: &str| vec![ScopeSet::parse(&format!("accounting.{area}"))];
		// a line is written by its account's code and may be read back by it
		// alone, the id beside it being among the settings
		let lines_of = |invoices: &[&str]| {
			invoices
				.iter()
				.flat_map(|invoices| {
					["settings.read", "settings"].map(|settings| {
						ScopeSet::parse(&format!(
							"accounting.{invoices} accounting.{settings}"
						))
					})
				})
				.collect::<Vec<_>>()
		};
		let read_lines = || lines_of(&["invoices.read", "invoices"]);
		[
			("accounting/invoices", read_lines()),
			("accounting/invoice", read_lines()),
			("accounting/find-invoice", read_lines()),
			("accounting/invoice-pdf", read("invoices")),
			("accounting/create-invoice", lines_of(&["invoices"])),
			("accounting/email-invoice", write("invoices")),
			("accounting/void-invoice", write("invoices")),
			("xero/draft-invoice", lines_of(&["invoices"])),
			("xero/approve-invoice", lines_of(&["invoices"])),
			("watch/invoices", read("invoices")),
			("accounting/payments", read("payments")),
			// the invoice is read for its currency
			("accounting/record-payment", vec![
				ScopeSet::parse("accounting.payments accounting.invoices.read"),
				ScopeSet::parse("accounting.payments accounting.invoices"),
			]),
			("accounting/remove-payment", write("payments")),
			("accounting/accounts", read("settings")),
			("accounting/tax-codes", read("settings")),
			("accounting/items", read("settings")),
			("accounting/contacts", read("contacts")),
			("contacts/list", read("contacts")),
			("contacts/updated", read("contacts")),
			("contacts/get", read("contacts")),
			("contacts/find", read("contacts")),
			("contacts/create", write("contacts")),
			("contacts/update", write("contacts")),
			("watch/contacts", read("contacts")),
		]
		.into_iter()
		.map(|(used_by, any_of)| ScopeNeed { used_by, any_of })
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		// 1. the one client everything here is asked through
		let tenant = mount.tenant()?;
		let api = mount
			.api(
				Url::parse(format!("{}/api.xro/2.0", XeroAccount::BASE))?,
				Audience::Account,
				XeroReader,
			)?
			.with_header("accept", "application/json")
			.with_tenant(
				tenant.clone(),
				TenantPlacement::Header("xero-tenant-id".into()),
			);
		let organization = XeroOrganization {
			api: mount.paced(api, Self::PACE)?,
			tenant,
		};

		// 2. its contracts, and what Xero has beside them
		mount.contract(AccountingClient::new(organization.clone()))?;
		mount.contract(ContactBook::new(organization.clone()))?;
		mount.own(organization.clone());
		mount.verb(Verb::write::<XeroDraftInvoice>("xero/draft-invoice"));
		mount.verb(Verb::write::<XeroApproveInvoice>(
			"xero/approve-invoice/:invoice",
		));

		// 3. what brings its changes
		for resource in XeroResource::ALL {
			mount.feed(organization.feed(resource));
		}
		if let Some(name) = &mount.vendor::<XeroAccount>()?.hook_secret {
			let key = mount.secret(name);
			mount.hook(XeroHook { organization, key });
		}
		OK
	}
}

impl ProductProvider for XeroOrganization {
	fn id(&self) -> &'static str { Xero::ID }
	fn describe(&self) -> String { format!("xero {:?}", self.tenant) }
}

impl XeroOrganization {
	/// An error of Xero's own kind for what it answered with no error, ie an
	/// invoice of the other direction.
	pub(crate) fn failure(
		action: &str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: Xero::ID.into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}

	/// Whether Xero refused with this kind.
	pub(crate) fn is_failure(err: &BevyError, kind: ApiFailureKind) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.kind == kind)
	}

	/// Send a write under `token`, which Xero keeps for six minutes, so one
	/// whose reply is lost is asked again and happens once.
	pub(crate) fn write(
		&self,
		action: &'static str,
		request: Request,
		body: &impl Serialize,
		token: &CallToken,
	) -> Reply<ApiResponse> {
		const KEPT: Duration = Duration::from_secs(6 * 60);
		let request = request.with_json_body(body).map(|request| {
			request.with_header_raw(
				"idempotency-key",
				&token.vendor_key().to_string(),
			)
		});
		let api = self.api.clone();
		Box::pin(async move {
			let until = Timestamp::now() + KEPT;
			api.send(action, request?, Resend::Keyed { until }).await
		})
	}

	/// Shared with a feed, which answers as its product does.
	pub(crate) fn shared(&self) -> Arc<dyn ProductProvider> {
		Arc::new(self.clone())
	}
}
