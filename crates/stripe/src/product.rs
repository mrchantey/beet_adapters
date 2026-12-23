//! [`Stripe`], the payments, catalog and customers of one account.
use crate::feed::*;
use crate::hook::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The payments, catalog and customers of one account, ie
/// `<Stripe account=$entity:shop verbs=["payments"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Stripe>)]
pub struct Stripe {
	/// The [`StripeAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `payments`, `catalog` and `contacts`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, an hour by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

/// One account's part of the API, which [`Stripe`] lands for its own verb. The
/// contracts are reached by their handles.
#[derive(Debug, Clone, Component)]
pub struct StripeClient {
	pub(crate) api: ApiClient,
}

impl Stripe {
	/// Beneath the 25 a second a sandbox allows, and the 100 of a live account,
	/// by [rate limits](https://docs.stripe.com/rate-limits).
	const PACE: Pace = Pace {
		at_once: 10,
		per_minute: 1_200,
		..Pace::UNLIMITED
	};
}

impl ProductTag for Stripe {
	const ID: &'static str = "stripe";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }

	/// By the
	/// [permissions reference](https://docs.stripe.com/keys/permissions-reference).
	fn scopes() -> Vec<ScopeNeed> {
		const PAYMENT: &str = "payment_intent_read charge_read";
		const REFUND: &str = "payment_intent_read charge_read charge_write";
		const CATALOG: &str = "product_read plan_read";
		[
			("payments/list", PAYMENT),
			("payments/get", PAYMENT),
			("payments/refund", REFUND),
			("payments/create-link", "payment_links_write"),
			("stripe/payment", PAYMENT),
			("catalog/list", CATALOG),
			("catalog/get", CATALOG),
			("contacts/list", "customer_read"),
			("contacts/get", "customer_read"),
			("contacts/find", "customer_read"),
			("contacts/create", "customer_write"),
			("contacts/update", "customer_write"),
			("watch/payments", "event_read payment_intent_read"),
			("watch/catalog", "event_read product_read"),
			("watch/contacts", "event_read customer_read"),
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
		let api = mount
			.api(
				Url::parse(StripeAccount::BASE)?,
				Audience::Account,
				StripeReader,
			)?
			.with_header("stripe-version", StripeAccount::VERSION);
		let client = StripeClient {
			api: mount.paced(api, Self::PACE)?,
		};

		// 2. its contracts, and what Stripe has beside them
		mount.contract(Payments::new(client.clone()))?;
		mount.contract(Catalog::new(client.clone()))?;
		mount.contract(ContactBook::new(client.clone()))?;
		mount.own(client.clone());
		mount.verb(Verb::read::<StripePayment>("stripe/payment/:payment"));

		// 3. what brings its changes
		let account = mount.account()?.clone();
		for resource in StripeResource::ALL {
			mount.feed(StripeFeed {
				client: client.clone(),
				account: account.clone(),
				resource,
			});
		}
		let declared = mount
			.vendor::<StripeAccount>()?
			.hook_secret
			.map(|name| mount.secret(&name));
		mount.hook(StripeHook { client, declared });
		OK
	}
}

impl ProductProvider for StripeClient {
	fn id(&self) -> &'static str { Stripe::ID }
	fn describe(&self) -> String { "stripe".into() }
}

impl StripeClient {
	/// How many a page holds, the most Stripe allows.
	pub(crate) const PAGE: &'static str = "100";

	/// Whether Stripe refused with this kind.
	pub(crate) fn is_failure(err: &BevyError, kind: ApiFailureKind) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.kind == kind)
	}

	/// A page of `path`, the newest first, after the item `page` names.
	pub(crate) fn listing(path: &str, page: Option<&PageCursor>) -> Request {
		let request = Request::get(path).with_param("limit", Self::PAGE);
		match page {
			Some(page) => request.with_param("starting_after", page.as_str()),
			None => request,
		}
	}

	pub(crate) async fn list<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<WireList<T>> {
		self.api
			.send(action, request, Resend::Safe)
			.await?
			.json::<WireList<T>>()
	}

	/// `None` where Stripe has no such item.
	pub(crate) async fn find<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<Option<T>> {
		match self.api.send(action, request, Resend::Safe).await {
			Ok(response) => response.json::<T>()?.xsome().xok(),
			Err(err) if Self::is_failure(&err, ApiFailureKind::NotFound) => {
				None.xok()
			}
			Err(err) => Err(err),
		}
	}

	/// Send a write under `token`, whose
	/// [result is kept](https://docs.stripe.com/api/idempotent_requests) for a
	/// day at least, so one whose reply is lost is asked again and happens
	/// once.
	pub(crate) async fn write<T: DeserializeOwned>(
		&self,
		action: &'static str,
		path: &str,
		form: StripeForm,
		token: &CallToken,
	) -> Result<T> {
		const KEPT: Duration = Duration::from_secs(24 * 60 * 60);
		let request = Request::post(path)
			.with_body(form.0.to_query())
			.with_content_type(MediaType::FormUrlEncoded)
			.with_header_raw(
				"idempotency-key",
				&token.vendor_key().to_string(),
			);
		let until = Timestamp::now() + KEPT;
		self.api
			.send(action, request, Resend::Keyed { until })
			.await?
			.json::<T>()
	}
}

/// The body of a write, its nested fields in brackets, ie
/// `metadata[reference]`.
#[derive(Default)]
pub(crate) struct StripeForm(RequestParams);

impl StripeForm {
	pub fn with(
		mut self,
		key: impl Into<SmolStr>,
		value: impl Into<SmolStr>,
	) -> Self {
		self.0.push_text(key, value);
		self
	}
}
