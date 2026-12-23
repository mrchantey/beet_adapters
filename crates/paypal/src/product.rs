//! [`PayPal`], the payments of one account.
use crate::feed::*;
use crate::hook::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The payments of one account, ie
/// `<PayPal account=$entity:shop verbs=["payments"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<PayPal>)]
pub struct PayPal {
	/// The [`PayPalAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `payments`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, an hour by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

/// One account's part of the API, which [`PayPal`] lands for its own verb. The
/// contract is reached by its handle.
#[derive(Debug, Clone, Component)]
pub struct PayPalClient {
	pub(crate) api: ApiClient,
	/// Whether its money is not real.
	pub(crate) is_sandbox: bool,
}

impl PayPal {
	/// A guess, PayPal
	/// [publishing no limit](https://developer.paypal.com/reference/guidelines/rate-limiting/).
	const PACE: Pace = Pace {
		at_once: 5,
		per_minute: 600,
		..Pace::UNLIMITED
	};
}

impl ProductTag for PayPal {
	const ID: &'static str = "paypal";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }

	/// By the `security` of each operation in PayPal's schemas, but for reading
	/// an order: its `payments/payment` is no scope the tokens
	/// [PayPal shows](https://developer.paypal.com/api/rest/authentication/)
	/// name.
	fn scopes() -> Vec<ScopeNeed> {
		const READ: &str =
			"https://uri.paypal.com/services/payments/payment/authcapture";
		const REFUND: &str = "https://uri.paypal.com/services/payments/payment/authcapture \
			 https://uri.paypal.com/services/payments/refund";
		const WATCH: &str = "https://uri.paypal.com/services/payments/payment/authcapture \
			 https://uri.paypal.com/services/applications/webhooks";
		const LINK: &str =
			"https://uri.paypal.com/services/checkout/payment-resources";
		const LINK_WRITE: &str = "https://uri.paypal.com/services/checkout/payment-resources/readwrite";
		const SEARCH: &str =
			"https://uri.paypal.com/services/reporting/search/read";
		[
			("payments/list", vec![READ]),
			("payments/get", vec![READ]),
			("payments/refund", vec![REFUND]),
			("payments/create-link", vec![LINK, LINK_WRITE]),
			("paypal/transactions", vec![SEARCH]),
			("watch/payments", vec![WATCH]),
		]
		.into_iter()
		.map(|(used_by, any_of)| ScopeNeed {
			used_by,
			any_of: any_of.into_iter().map(ScopeSet::parse).collect(),
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		// 1. the one client everything here is asked through
		let account = mount.vendor::<PayPalAccount>()?;
		let api =
			mount.api(account.base()?, Audience::Account, PayPalReader)?;
		let client = PayPalClient {
			api: mount.paced(api, Self::PACE)?,
			is_sandbox: account.is_sandbox,
		};

		// 2. its contract, and what PayPal has beside it
		mount.contract(Payments::new(client.clone()))?;
		mount.own(client.clone());
		mount.verb(Verb::read::<PayPalTransactions>("paypal/transactions"));

		// 3. what brings its changes
		mount.feed(PayPalFeed {
			client: client.clone(),
			// events are an app's own, so another app's begin afresh
			scope: FeedScope::Known(account.client_id),
		});
		mount.hook(PayPalHook {
			client,
			declared: account.webhook_id,
		});
		OK
	}
}

impl ProductProvider for PayPalClient {
	fn id(&self) -> &'static str { PayPal::ID }
	fn describe(&self) -> String { "paypal".into() }
}

impl PayPalClient {
	/// Whether PayPal refused with this kind.
	pub(crate) fn is_failure(err: &BevyError, kind: ApiFailureKind) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.kind == kind)
	}

	pub(crate) async fn read<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<T> {
		self.api
			.send(action, request, Resend::Safe)
			.await?
			.json::<T>()
	}

	/// `None` where PayPal has no such item.
	pub(crate) async fn find<T: DeserializeOwned>(
		&self,
		action: &'static str,
		path: String,
	) -> Result<Option<T>> {
		match self.read::<T>(action, Request::get(path)).await {
			Ok(found) => found.xsome().xok(),
			Err(err) if Self::is_failure(&err, ApiFailureKind::NotFound) => {
				None.xok()
			}
			Err(err) => Err(err),
		}
	}

	/// Send a write under `token`, so one whose reply is lost is
	/// [asked again](https://developer.paypal.com/reference/guidelines/idempotency/)
	/// and happens once.
	pub(crate) async fn write<T: DeserializeOwned>(
		&self,
		action: &'static str,
		path: &str,
		body: &serde_json::Value,
		token: &CallToken,
	) -> Result<T> {
		// a payment link's, the shortest any of these is kept
		const KEPT: Duration = Duration::from_secs(6 * 60 * 60);
		let request = Request::post(path)
			.with_json_body(body)?
			.with_header_raw(
				"paypal-request-id",
				&token.vendor_key().to_string(),
			)
			.with_header_raw("prefer", "return=representation");
		let until = Timestamp::now() + KEPT;
		self.api
			.send(action, request, Resend::Keyed { until })
			.await?
			.json::<T>()
	}
}
