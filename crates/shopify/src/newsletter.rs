//! The one audience of a [`ShopifyClient`], everyone its shop knows, by the
//! [email consent](https://shopify.dev/docs/api/admin-graphql/2026-10/mutations/customerEmailMarketingConsentUpdate)
//! of each customer.
use crate::contacts::*;
use crate::documents;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

#[derive(Deserialize)]
pub(crate) struct WireSubscribers {
	shop: WireId,
	pub customers: Connection<WireSubscriber>,
}

#[derive(Deserialize)]
struct WireFoundSubscriber {
	shop: WireId,
	#[serde(flatten)]
	found: WireFound<WireSubscriber>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireSubscriber {
	id: SmolStr,
	#[serde(with = "beet::prelude::timestamp_iso8601")]
	pub updated_at: Timestamp,
	/// `None` for a customer known by a phone or a name alone.
	default_email_address: Option<WireConsent>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireConsent {
	email_address: SmolStr,
	marketing_state: SmolStr,
	marketing_updated_at: Option<SmolStr>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireSubscriberCreate {
	customer_create: WireConsentErrors,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireConsentUpdate {
	customer_email_marketing_consent_update: WireConsentErrors,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireConsentErrors {
	user_errors: Vec<WireUserError>,
}

impl WireConsent {
	fn state(&self) -> SubscriptionState {
		match self.marketing_state.as_str() {
			"NOT_SUBSCRIBED" => SubscriptionState::NotSubscribed,
			"PENDING" => SubscriptionState::Pending,
			"SUBSCRIBED" => SubscriptionState::Subscribed,
			"UNSUBSCRIBED" => SubscriptionState::Unsubscribed,
			"INVALID" => SubscriptionState::Undeliverable,
			state => SubscriptionState::Unknown(state.into()),
		}
	}
}

impl WireSubscriber {
	pub fn gid(&self) -> &str { &self.id }

	/// `None` for one who cannot be mailed, having no address.
	pub fn read(self) -> Option<Subscription> {
		let consent = self.default_email_address?;
		Subscription {
			state: consent.state(),
			changed: consent
				.marketing_updated_at
				.as_deref()
				.and_then(Timestamp::parse_rfc3339),
			email: consent.email_address,
		}
		.xsome()
	}
}

impl WireSubscribers {
	/// The shop these are of, as its audience.
	pub fn audience(&self) -> Result<AudienceId> {
		AudienceId::parse(&Gid::read(&self.shop.id)?)
	}
}

impl ShopifyClient {
	/// Error where `audience` is another than the shop asked.
	fn check_audience(audience: &AudienceId, shop: &WireId) -> Result {
		match Gid::read(&shop.id)? == audience.as_str() {
			true => OK,
			false => Err(NewsletterError::NoAudience {
				audience: audience.clone(),
			}
			.into()),
		}
	}

	/// The customer with this address, `None` where the shop knows nobody by
	/// it.
	async fn subscriber(
		&self,
		audience: &AudienceId,
		email: &str,
	) -> Result<Option<WireSubscriber>> {
		if !email.contains('@') {
			return Err(self.graph.error(
				documents::FIND_SUBSCRIBER,
				ApiFailure::new(
					ApiFailureKind::Invalid,
					format!("`{email}` is no email address"),
				),
			));
		}
		let WireFoundSubscriber { shop, found } = self
			.graph
			.read(documents::FIND_SUBSCRIBER, Self::by_email(email))
			.await?;
		Self::check_audience(audience, &shop)?;
		let sought = email.to_lowercase();
		found
			.each(|customer| &customer.id)
			.into_iter()
			.find(|customer| {
				customer.default_email_address.as_ref().is_some_and(|held| {
					held.email_address.to_lowercase() == sought
				})
			})
			.xok()
	}

	/// One opt in is claimed, the least there is, since what is known is that
	/// they agreed and not that their address was confirmed.
	fn subscribed(agreed: Timestamp) -> Value {
		value!({
			"marketingState": "SUBSCRIBED",
			"marketingOptInLevel": "SINGLE_OPT_IN",
			// a clock ahead of Shopify's would date it to come
			"consentUpdatedAt": agreed
				.min(Timestamp::now())
				.format_iso8601_secs(),
		})
	}

	async fn write_consent(
		&self,
		customer: &WireSubscriber,
		consent: Value,
	) -> Result {
		let answer = self
			.graph
			.write::<WireConsentUpdate>(
				documents::UPDATE_CONSENT,
				value!({ "input": {
					"customerId": customer.id.as_str(),
					"emailMarketingConsent": consent,
				} }),
				Resend::Safe,
			)
			.await?;
		self.check_customer(
			documents::UPDATE_CONSENT,
			answer.customer_email_marketing_consent_update.user_errors,
		)
	}
}

impl NewsletterProvider for ShopifyClient {
	fn lacks(&self, ability: NewsletterAbility) -> Option<&'static str> {
		match ability {
			NewsletterAbility::ListSubscriptions => None,
			NewsletterAbility::Campaigns
			| NewsletterAbility::CampaignReports => Some(
				"the API answers only what an app itself recorded of its own \
				 marketing, and nothing of what Shopify Messaging mailed",
			),
		}
	}

	fn audiences(&self) -> Reply<Vec<NewsletterAudience>> {
		let this = self.clone();
		Box::pin(async move {
			let shop = this
				.graph
				.read::<WireShop>(documents::READ_SHOP, value!({}))
				.await?
				.shop;
			vec![NewsletterAudience {
				id: AudienceId::parse(&Gid::read(&shop.id)?)?,
				name: shop.name,
				// a setting of its checkout, which the API does not tell
				double_opt_in: None,
			}]
			.xok()
		})
	}

	fn subscription(
		&self,
		audience: AudienceId,
		email: SmolStr,
	) -> Reply<Subscription> {
		let this = self.clone();
		Box::pin(async move {
			this.subscriber(&audience, &email)
				.await?
				.and_then(WireSubscriber::read)
				.unwrap_or(Subscription {
					email,
					state: SubscriptionState::NotSubscribed,
					changed: None,
				})
				.xok()
		})
	}

	/// Shopify mails no confirmation to one an app subscribes.
	fn add_subscriber(
		&self,
		audience: AudienceId,
		email: SmolStr,
		evidence: ConsentEvidence,
	) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let consent = Self::subscribed(evidence.agreed);
			let mut known = this.subscriber(&audience, &email).await?;
			// 1. nobody yet, so a customer with their consent, a second of the
			// same address being refused
			if known.is_none() {
				let answer = this
					.graph
					.write::<WireSubscriberCreate>(
						documents::CREATE_SUBSCRIBER,
						value!({ "input": {
							"email": email.as_str(),
							"emailMarketingConsent": consent.clone(),
						} }),
						Resend::Safe,
					)
					.await?;
				match this.check_customer(
					documents::CREATE_SUBSCRIBER,
					answer.customer_create.user_errors,
				) {
					Ok(()) => return OK,
					Err(err)
						if matches!(
							err.downcast_ref::<ContactError>(),
							Some(ContactError::Taken { .. })
						) =>
					{
						// made by the first of two sends, or by somebody else
						known = this.subscriber(&audience, &email).await?;
						if known.is_none() {
							return Err(err);
						}
					}
					Err(err) => return Err(err),
				}
			}
			// 2. somebody known, never back against their own word
			let state = known
				.as_ref()
				.and_then(|known| known.default_email_address.as_ref())
				.map_or(SubscriptionState::NotSubscribed, WireConsent::state);
			match (state, known) {
				(
					SubscriptionState::Subscribed | SubscriptionState::Pending,
					_,
				) => OK,
				(SubscriptionState::NotSubscribed, Some(known)) => {
					this.write_consent(&known, consent).await
				}
				(state, _) => Err(NewsletterError::Withheld { state }.into()),
			}
		})
	}

	fn unsubscribe(&self, audience: AudienceId, email: SmolStr) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let Some(known) = this.subscriber(&audience, &email).await? else {
				return OK;
			};
			let state =
				known.default_email_address.as_ref().map(WireConsent::state);
			match state {
				Some(
					SubscriptionState::Subscribed
					| SubscriptionState::Pending
					| SubscriptionState::NotSubscribed,
				) => {
					this.write_consent(
						&known,
						value!({ "marketingState": "UNSUBSCRIBED" }),
					)
					.await
				}
				_ => OK,
			}
		})
	}

	fn subscriptions(
		&self,
		audience: AudienceId,
		page: Option<PageCursor>,
	) -> Reply<Paged<Subscription>> {
		let this = self.clone();
		Box::pin(async move {
			let answer = this
				.graph
				.read::<WireSubscribers>(
					documents::LIST_SUBSCRIBERS,
					value!({ "after": PageInfo::after(page.as_ref()) }),
				)
				.await?;
			Self::check_audience(&audience, &answer.shop)?;
			Paged {
				next: answer.customers.page_info.next(),
				items: answer
					.customers
					.nodes
					.into_iter()
					.filter_map(WireSubscriber::read)
					.collect(),
			}
			.xok()
		})
	}
}
