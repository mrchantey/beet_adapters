//! Newsletters: who agreed to be mailed, and what was sent them.
//!
//! Sending a campaign is one call nobody can undo, so it is a verb of each
//! vendor's own and not here, and nobody is resubscribed but by themself.
use crate::prelude::*;
use beet::prelude::*;

vendor_ids! {
	pub struct AudienceId;
	pub struct CampaignId;
}

/// The audiences and campaigns of one account.
pub trait NewsletterProvider: ProductProvider {
	/// What was tried for an ability the product has not got.
	fn lacks(&self, ability: NewsletterAbility) -> Option<&'static str>;

	fn audiences(&self) -> Reply<Vec<NewsletterAudience>>;
	/// `NotSubscribed` for an address never seen.
	fn subscription(
		&self,
		audience: AudienceId,
		email: SmolStr,
	) -> Reply<Subscription>;
	/// Called only by [`NewsletterClient::subscribe`]. A shop makes the
	/// customer its consent hangs on, found again by email so a repeat makes
	/// one, and the least consent the vendor offers is claimed.
	fn add_subscriber(
		&self,
		audience: AudienceId,
		email: SmolStr,
		evidence: ConsentEvidence,
	) -> Reply;
	fn unsubscribe(&self, audience: AudienceId, email: SmolStr) -> Reply;

	// by ability

	/// In every state, not only the subscribed. Needs
	/// [`NewsletterAbility::ListSubscriptions`].
	fn subscriptions(
		&self,
		audience: AudienceId,
		page: Option<PageCursor>,
	) -> Reply<Paged<Subscription>> {
		let _ = (audience, page);
		Unsupported::reply(self, NewsletterAbility::ListSubscriptions)
	}
	/// Newest first. Needs [`NewsletterAbility::Campaigns`].
	fn campaigns(&self, page: Option<PageCursor>) -> Reply<Paged<Campaign>> {
		let _ = page;
		Unsupported::reply(self, NewsletterAbility::Campaigns)
	}
	/// Needs [`NewsletterAbility::CampaignReports`].
	fn campaign_report(&self, campaign: CampaignId) -> Reply<CampaignReport> {
		let _ = campaign;
		Unsupported::reply(self, NewsletterAbility::CampaignReports)
	}
}

#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Reflect,
)]
pub enum NewsletterAbility {
	ListSubscriptions,
	Campaigns,
	CampaignReports,
}

/// A list, a HubSpot subscription type, or the one audience of a shop.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct NewsletterAudience {
	pub id: AudienceId,
	pub name: SmolStr,
	/// Whether a new subscriber is asked to confirm, `None` where the vendor
	/// does not say.
	pub double_opt_in: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct Subscription {
	pub email: SmolStr,
	pub state: SubscriptionState,
	pub changed: Option<Timestamp>,
}

/// Only `Subscribed` may be mailed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum SubscriptionState {
	NotSubscribed,
	/// Asked to confirm, and has not yet.
	Pending,
	Subscribed,
	Unsubscribed,
	Undeliverable,
	/// Blocked by a complaint, or by the business.
	Suppressed,
	/// Taken out by the business.
	Removed,
	/// Treated as a refusal.
	Unknown(SmolStr),
}

/// A subscription that changed, as a feed of `subscriptions` tells it: named by
/// its audience and a digest of its address, which its body alone holds, as the
/// arguments of `newsletter/subscription`.
#[derive(Debug, Clone, PartialEq)]
pub struct ChangedSubscription {
	pub audience: AudienceId,
	pub email: SmolStr,
	pub changed: Timestamp,
}

/// How a person agreed, ie `ticked "news" at checkout`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ConsentEvidence {
	pub source: SmolStr,
	pub agreed: Timestamp,
}

/// Who agreed to what and when, a row of the package's tables, since few
/// vendors keep how.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ConsentRecord {
	pub product: SmolStr,
	pub audience: AudienceId,
	pub email: SmolStr,
	pub evidence: ConsentEvidence,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum SubscribeOutcome {
	/// Nothing was asked of the vendor, the address being subscribed or
	/// waiting to confirm.
	Already(SubscriptionState),
	Accepted,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct Campaign {
	pub id: CampaignId,
	pub name: SmolStr,
	pub state: CampaignState,
}

/// `Draft` is one the vendor keeps and has not sent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum CampaignState {
	Draft,
	Scheduled,
	Sending,
	Sent,
	Canceled,
	Unknown(SmolStr),
}

/// `unique_opens` counts people, inflated by mail apps that load every image.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct CampaignReport {
	pub recipients: u64,
	pub unique_opens: u64,
	pub clicks: u64,
	pub unsubscribed: u64,
	pub bounced: u64,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum NewsletterError {
	/// Only its owner can subscribe this address again.
	#[error("this address is {state:?}, so only its owner can subscribe it")]
	Withheld { state: SubscriptionState },
	#[error("there is no audience `{audience}`")]
	NoAudience { audience: AudienceId },
}

contract_handle! {
	/// The audiences of the product it was landed by.
	pub struct NewsletterClient(NewsletterProvider, NewsletterAbility);
	fn audiences() -> Vec<NewsletterAudience>;
	fn subscription(audience: AudienceId, email: SmolStr) -> Subscription;
	fn unsubscribe(audience: AudienceId, email: SmolStr) -> ();
	fn subscriptions(audience: AudienceId, page: Option<PageCursor>) -> Paged<Subscription>, needs ListSubscriptions;
	fn campaigns(page: Option<PageCursor>) -> Paged<Campaign>, needs Campaigns;
	fn campaign_report(campaign: CampaignId) -> CampaignReport, needs CampaignReports;
}

impl NewsletterClient {
	/// Subscribe somebody who agreed, from `NotSubscribed` alone, the evidence
	/// kept as a [`ConsentRecord`] before the vendor is asked.
	///
	/// # Errors
	/// Errors where the address once left or was blocked
	/// ([`NewsletterError::Withheld`]), and where there is no store to keep
	/// the evidence in.
	pub async fn subscribe(
		&self,
		audience: AudienceId,
		email: &str,
		evidence: ConsentEvidence,
	) -> Result<SubscribeOutcome> {
		let email = SmolStr::new(email.trim());
		let current = self
			.provider
			.subscription(audience.clone(), email.clone())
			.await?;
		match current.state {
			SubscriptionState::NotSubscribed => {}
			state @ (SubscriptionState::Subscribed
			| SubscriptionState::Pending) => {
				return SubscribeOutcome::Already(state).xok();
			}
			state => return Err(NewsletterError::Withheld { state }.into()),
		}
		self.keep_evidence(ConsentRecord {
			product: self.provider.id().into(),
			audience: audience.clone(),
			email: email.clone(),
			evidence: evidence.clone(),
		})
		.await?;
		self.provider
			.add_subscriber(audience, email, evidence)
			.await?;
		SubscribeOutcome::Accepted.xok()
	}

	async fn keep_evidence(&self, record: ConsentRecord) -> Result {
		let receipts = self.receipts.as_ref().ok_or_else(|| {
			bevyhow!(
				"subscribing keeps how a person agreed, and there is no \
				 `PackageTableStore` to keep it in"
			)
		})?;
		receipts
			.store()
			.await?
			.table::<ConsentRecord>()
			.put(record)
			.await?;
		OK
	}
}

impl AudienceId {
	/// Names `email` in this audience without showing whose it is, the same in
	/// either case.
	fn digest(&self, email: &str) -> Cid {
		Cid::new(
			Cid::RAW,
			format!("{self}/{}", email.to_lowercase()).as_bytes(),
		)
	}
}

impl ModifiedEntry for ChangedSubscription {
	fn id(&self) -> SmolStr {
		let Self {
			audience, email, ..
		} = self;
		format!("{audience}:{}", audience.digest(email)).into()
	}
	fn modified(&self) -> Timestamp { self.changed }
	fn body(&self) -> Option<Value> {
		value!({
			"audience": self.audience.as_str(),
			"email": self.email.as_str(),
		})
		.xsome()
	}
}

impl TableStoreRow for ConsentRecord {
	fn table_name() -> SmolStr { "consent_record".into() }

	/// The address as a digest, so no key shows whose it is.
	fn key(&self) -> TableKey {
		let digest = self.audience.digest(&self.email);
		format!("{}:{digest}", self.product).into()
	}
}

// ---- verbs ----

impl Contract for NewsletterClient {
	const PREFIX: &'static str = "newsletter";

	fn verbs() -> Vec<Verb> {
		vec![
			Verb::read::<NewsletterAudiences>("newsletter/audiences"),
			Verb::read::<NewsletterSubscription>("newsletter/subscription"),
			Verb::read::<NewsletterSubscriptions>("newsletter/subscriptions"),
			Verb::read::<NewsletterCampaigns>("newsletter/campaigns"),
			Verb::read::<NewsletterCampaignReport>(
				"newsletter/campaign-report",
			),
			Verb::shared::<NewsletterSubscribe>("newsletter/subscribe")
				.shows(describe_subscribed),
			Verb::shared::<NewsletterUnsubscribe>("newsletter/unsubscribe")
				.shows(describe_unsubscribed),
		]
	}
	fn provider(&self) -> &dyn ProductProvider { &*self.provider }
	fn with_receipts(mut self, receipts: CallReceipts) -> Self {
		self.receipts = Some(receipts);
		self
	}
}

/// Every audience there is.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn NewsletterAudiences(
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let audiences = NewsletterClient::of(&cx.caller).await?.audiences().await?;
	MediaBytes::serialize(MediaType::Json, &audiences)
}

/// Whether an address may be mailed.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn NewsletterSubscription(
	cx: ActionContext<NewsletterAddressInput>,
) -> Result<MediaBytes> {
	let NewsletterAddressInput { audience, email } = cx.input;
	let subscription = NewsletterClient::of(&cx.caller)
		.await?
		.subscription(audience, email.trim().into())
		.await?;
	MediaBytes::serialize(MediaType::Json, &subscription)
}

/// The arguments of a [`NewsletterSubscription`] or [`NewsletterUnsubscribe`]
/// call, a body so the address is in no log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct NewsletterAddressInput {
	pub audience: AudienceId,
	pub email: SmolStr,
}

/// Everyone an audience knows, whatever their state.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn NewsletterSubscriptions(
	/// The audience's id.
	#[param(path)]
	audience: SmolStr,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let subscriptions = NewsletterClient::of(&cx.caller)
		.await?
		.subscriptions(AudienceId::parse(&audience)?, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &subscriptions)
}

/// The campaigns, newest first.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn NewsletterCampaigns(
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let campaigns = NewsletterClient::of(&cx.caller)
		.await?
		.campaigns(page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &campaigns)
}

/// How a campaign did.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn NewsletterCampaignReport(
	/// The campaign's id.
	#[param(path)]
	campaign: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let report = NewsletterClient::of(&cx.caller)
		.await?
		.campaign_report(CampaignId::parse(&campaign)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &report)
}

/// Subscribe somebody who agreed.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn NewsletterSubscribe(
	cx: ActionContext<NewsletterSubscribeInput>,
) -> Result<MediaBytes> {
	let NewsletterSubscribeInput {
		audience,
		email,
		source,
		agreed,
	} = cx.input;
	let agreed = match agreed {
		Some(agreed) => agreed.timestamp()?,
		None => Timestamp::now(),
	};
	let outcome = NewsletterClient::of(&cx.caller)
		.await?
		.subscribe(audience, &email, ConsentEvidence { source, agreed })
		.await?;
	MediaBytes::serialize(MediaType::Json, &outcome)
}

/// The arguments of a [`NewsletterSubscribe`] call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct NewsletterSubscribeInput {
	pub audience: AudienceId,
	pub email: SmolStr,
	/// How they agreed, ie `ticked "news" at checkout`.
	pub source: SmolStr,
	/// When they agreed, ie `2026-07-01`, now by default.
	#[serde(default)]
	pub agreed: Option<PrecisionDate>,
}

/// Take an address out of an audience.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn NewsletterUnsubscribe(
	cx: ActionContext<NewsletterAddressInput>,
) -> Result<MediaBytes> {
	let NewsletterAddressInput { audience, email } = cx.input;
	NewsletterClient::of(&cx.caller)
		.await?
		.unsubscribe(audience, email.trim().into())
		.await?;
	MediaBytes::serialize(MediaType::Json, &())
}

/// Who a call would subscribe and to which audience, for whoever is asked to
/// consent to it.
async fn describe_subscribed(cx: ActionContext<Request>) -> Result<String> {
	let NewsletterSubscribeInput {
		audience, email, ..
	} = cx.input.body.into_json().await?;
	address_line(&cx.caller, audience, &email).await
}

/// Who a call would unsubscribe, and from which audience.
async fn describe_unsubscribed(cx: ActionContext<Request>) -> Result<String> {
	let NewsletterAddressInput { audience, email } =
		cx.input.body.into_json().await?;
	address_line(&cx.caller, audience, &email).await
}

/// An address and its audience by name.
async fn address_line(
	route: &AsyncEntity,
	audience: AudienceId,
	email: &str,
) -> Result<String> {
	let audiences = NewsletterClient::of(route).await?.audiences().await?;
	match audiences.into_iter().find(|found| found.id == audience) {
		Some(found) => {
			format!("{}, the audience `{}`", email.trim(), found.name).xok()
		}
		None => Err(NewsletterError::NoAudience { audience }.into()),
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use std::sync::Arc;
	use std::sync::Mutex;

	/// An audience whose one address is in the state given, and what was added.
	#[derive(Clone)]
	struct OneAddress {
		state: SubscriptionState,
		added: Arc<Mutex<Vec<SmolStr>>>,
	}

	impl ProductProvider for OneAddress {
		fn id(&self) -> &'static str { "test" }
		fn describe(&self) -> String { "test".into() }
	}

	impl NewsletterProvider for OneAddress {
		fn lacks(&self, _: NewsletterAbility) -> Option<&'static str> {
			Some("nothing")
		}
		fn audiences(&self) -> Reply<Vec<NewsletterAudience>> {
			Box::pin(async { Ok(Vec::new()) })
		}
		fn subscription(
			&self,
			_: AudienceId,
			email: SmolStr,
		) -> Reply<Subscription> {
			let state = self.state.clone();
			Box::pin(async move {
				Ok(Subscription {
					email,
					state,
					changed: None,
				})
			})
		}
		fn add_subscriber(
			&self,
			_: AudienceId,
			email: SmolStr,
			_: ConsentEvidence,
		) -> Reply {
			self.added.lock().unwrap().push(email);
			Box::pin(async { OK })
		}
		fn unsubscribe(&self, _: AudienceId, _: SmolStr) -> Reply {
			Box::pin(async { OK })
		}
	}

	async fn subscribe(
		state: SubscriptionState,
	) -> (Result<SubscribeOutcome>, usize) {
		let added = Arc::new(Mutex::new(Vec::new()));
		let outcome = NewsletterClient::new(OneAddress {
			state,
			added: added.clone(),
		})
		.subscribe(
			AudienceId::parse("news").unwrap(),
			"ada@example.com",
			ConsentEvidence {
				source: "ticked the box".into(),
				agreed: Timestamp::from_millis(0),
			},
		)
		.await;
		let count = added.lock().unwrap().len();
		(outcome, count)
	}

	/// Somebody who left is never put back.
	#[beet::test]
	async fn never_resubscribes() {
		let (outcome, added) = subscribe(SubscriptionState::Unsubscribed).await;
		outcome
			.unwrap_err()
			.downcast_ref::<NewsletterError>()
			.cloned()
			.xpect_eq(Some(NewsletterError::Withheld {
				state: SubscriptionState::Unsubscribed,
			}));
		added.xpect_eq(0);
	}

	#[beet::test]
	async fn already_subscribed_asks_nothing() {
		let (outcome, added) = subscribe(SubscriptionState::Subscribed).await;
		outcome
			.unwrap()
			.xpect_eq(SubscribeOutcome::Already(SubscriptionState::Subscribed));
		added.xpect_eq(0);
	}

	/// Without a store for the evidence the vendor is never asked.
	#[beet::test]
	async fn refuses_without_a_place_for_evidence() {
		let (outcome, added) =
			subscribe(SubscriptionState::NotSubscribed).await;
		outcome
			.unwrap_err()
			.to_string()
			.xpect_contains("PackageTableStore");
		added.xpect_eq(0);
	}

	/// How they agreed is kept, and only then is the vendor asked.
	#[beet::test]
	async fn keeps_how_a_person_agreed() {
		let store = TableStore::new(InMemoryTableStore::new());
		let added = Arc::new(Mutex::new(Vec::new()));
		let evidence = ConsentEvidence {
			source: "ticked the box".into(),
			agreed: Timestamp::from_millis(0),
		};
		NewsletterClient::new(OneAddress {
			state: SubscriptionState::NotSubscribed,
			added: added.clone(),
		})
		.with_receipts(CallReceipts::new(store.clone(), "test", "studio"))
		.subscribe(
			AudienceId::parse("news").unwrap(),
			"ada@example.com",
			evidence.clone(),
		)
		.await
		.unwrap()
		.xpect_eq(SubscribeOutcome::Accepted);
		added.lock().unwrap().len().xpect_eq(1);
		let records = store.table::<ConsentRecord>().get_all().await.unwrap();
		records.len().xpect_eq(1);
		records[0].evidence.clone().xpect_eq(evidence);
	}

	/// A change names nobody but in its body.
	#[beet::test]
	fn a_change_shows_no_address() {
		let changed = |email: &str| ChangedSubscription {
			audience: AudienceId::parse("news").unwrap(),
			email: email.into(),
			changed: Timestamp::from_millis(0),
		};
		let ada = changed("Ada@Example.com");
		ada.id()
			.xpect_starts_with("news:")
			.to_lowercase()
			.xnot()
			.xpect_contains("ada");
		ada.id().xpect_eq(changed("ada@example.com").id());
		ada.id().xpect_not_eq(changed("bea@example.com").id());
		ada.body().xpect_eq(Some(value!({
			"audience": "news",
			"email": "Ada@Example.com",
		})));
	}
}
