//! The subscription types and marketing emails of a [`HubSpotClient`], by
//! [communication preferences](https://developers.hubspot.com/docs/api-reference/latest/communication-preferences/guide)
//! and [marketing emails](https://developers.hubspot.com/docs/api-reference/latest/marketing/marketing-emails/guide).
use crate::client::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

impl HubSpotClient {
	/// How many emails a page holds, each being sent whole.
	const EMAILS: usize = 50;

	fn statuses(segments: &[&str]) -> Result<Url> {
		Self::path(
			"communication-preferences",
			&[&["statuses"], segments].concat(),
		)
	}

	async fn definitions(
		&self,
		action: &'static str,
	) -> Result<Vec<WireDefinition>> {
		let url = Self::path("communication-preferences", &["definitions"])?;
		self.api
			.send(action, Request::get(url), Resend::Safe)
			.await?
			.json::<WirePage<WireDefinition>>()?
			.results
			.xok()
	}

	/// What `email` said of one subscription type, whatever they said of all
	/// of them. Every type is answered, for an address never seen too.
	async fn status(
		&self,
		action: &'static str,
		audience: &AudienceId,
		email: &str,
	) -> Result<WireStatus> {
		let request = Request::get(Self::statuses(&[email])?)
			.with_param("channel", "EMAIL");
		self.api
			.send(action, request, Resend::Safe)
			.await?
			.json::<WirePage<WireStatus>>()?
			.results
			.into_iter()
			.find(|held| held.subscription_id.to_string() == audience.as_str())
			.ok_or_else(|| {
				NewsletterError::NoAudience {
					audience: audience.clone(),
				}
				.into()
			})
	}

	/// Set what one address says of one subscription type.
	async fn set_status(
		&self,
		action: &'static str,
		held: &WireStatus,
		email: &str,
		state: &str,
		basis: (&str, &str),
		resend: Resend,
	) -> Result<ApiResponse> {
		let (basis, explanation) = basis;
		let request = Request::post(Self::statuses(&[email])?)
			.with_body(Body::from_json(&json!({
				"subscriptionId": held.subscription_id,
				"statusState": state,
				"legalBasis": basis,
				"legalBasisExplanation": explanation,
				"channel": "EMAIL",
			}))?)
			.with_content_type(MediaType::Json);
		self.api.send(action, request, resend).await
	}

	/// Take somebody out of one subscription type, `held` being what they said
	/// of it.
	async fn opt_out(
		&self,
		action: &'static str,
		held: &WireStatus,
		email: &str,
	) -> Result {
		// what mailing them rests on, which is nothing from here on
		let basis = ("NON_GDPR", "Asked not to be mailed");
		let state = WireStatus::UNSUBSCRIBED;
		self.set_status(action, held, email, state, basis, Resend::Safe)
			.await?;
		OK
	}
}

impl NewsletterProvider for HubSpotClient {
	fn lacks(&self, ability: NewsletterAbility) -> Option<&'static str> {
		match ability {
			NewsletterAbility::ListSubscriptions => Some(
				"it answers for one address at a time, and for a hundred only \
				 on Marketing Hub Enterprise",
			),
			_ => None,
		}
	}

	fn audiences(&self) -> Reply<Vec<NewsletterAudience>> {
		let this = self.clone();
		Box::pin(async move {
			this.definitions("list audiences")
				.await?
				.into_iter()
				.filter(|definition| definition.is_active)
				.map(|definition| {
					NewsletterAudience {
						id: AudienceId::parse(&definition.id)?,
						name: definition.name,
						double_opt_in: None,
					}
					.xok()
				})
				.collect()
		})
	}

	fn subscription(
		&self,
		audience: AudienceId,
		email: SmolStr,
	) -> Reply<Subscription> {
		let this = self.clone();
		Box::pin(async move {
			let action = "read subscription";
			let address = Self::address(&email);
			// 1. of this type
			let held = this.status(action, &audience, &address).await?;
			// 2. of all of them, which is asked for apart
			let url = Self::statuses(&[&address, "unsubscribe-all"])?;
			let request = Request::get(url).with_param("channel", "EMAIL");
			let wide = this
				.api
				.send(action, request, Resend::Safe)
				.await?
				.json::<WirePage<WireWideStatus>>()?
				.results
				.into_iter()
				.find(|wide| wide.is_out(&held));
			// 3. a time is of something said
			let (state, changed) = match (wide, held.status.as_str()) {
				(Some(wide), _) => {
					(SubscriptionState::Unsubscribed, wide.timestamp)
				}
				(None, WireStatus::SUBSCRIBED) => {
					(SubscriptionState::Subscribed, held.timestamp)
				}
				(None, WireStatus::UNSUBSCRIBED) => {
					(SubscriptionState::Unsubscribed, held.timestamp)
				}
				(None, "NOT_SPECIFIED") => {
					(SubscriptionState::NotSubscribed, None)
				}
				(None, state) => {
					(SubscriptionState::Unknown(state.into()), held.timestamp)
				}
			};
			Subscription {
				email,
				state,
				changed,
			}
			.xok()
		})
	}

	/// HubSpot puts somebody who left back as readily as it adds anybody, and
	/// says that it did, so one who left since they were read is taken out
	/// again.
	fn add_subscriber(
		&self,
		audience: AudienceId,
		email: SmolStr,
		evidence: ConsentEvidence,
	) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let action = "add subscriber";
			let address = Self::address(&email);
			let held = this.status(action, &audience, &address).await?;
			let withheld = || NewsletterError::Withheld {
				state: SubscriptionState::Unsubscribed,
			};
			if held.status == WireStatus::UNSUBSCRIBED {
				return Err(withheld().into());
			}
			let explanation = format!(
				"{} at {}",
				evidence.source,
				evidence.agreed.format_iso8601_secs()
			);
			let basis = ("CONSENT_WITH_NOTICE", explanation.as_str());
			let state = WireStatus::SUBSCRIBED;
			// a second would say that nothing changed, whatever the first did
			let resend = Resend::Once {
				look: "read the subscription",
			};
			let is_resubscribed = this
				.set_status(action, &held, &address, state, basis, resend)
				.await?
				.json::<WirePage<WireStatus>>()?
				.results
				.into_iter()
				.filter_map(|set| set.set_status_success_reason)
				.any(|reason| reason == WireStatus::RESUBSCRIBED);
			if is_resubscribed {
				this.opt_out(action, &held, &address).await?;
				return Err(withheld().into());
			}
			OK
		})
	}

	fn unsubscribe(&self, audience: AudienceId, email: SmolStr) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let action = "unsubscribe";
			let address = Self::address(&email);
			let held = this.status(action, &audience, &address).await?;
			match held.status == WireStatus::UNSUBSCRIBED {
				true => OK,
				false => this.opt_out(action, &held, &address).await,
			}
		})
	}

	fn campaigns(&self, page: Option<PageCursor>) -> Reply<Paged<Campaign>> {
		let this = self.clone();
		Box::pin(async move {
			let request = Request::get(Self::path("marketing/emails", &[])?)
				.with_param("limit", &Self::EMAILS.to_string())
				.with_param("sort", "-createdAt");
			let request = match &page {
				Some(page) => request.with_param("after", page.as_str()),
				None => request,
			};
			let page = this
				.api
				.send("list campaigns", request, Resend::Safe)
				.await?
				.json::<WirePage<WireEmail>>()?;
			let now = Timestamp::now();
			Paged {
				next: page.next(),
				items: page
					.results
					.into_iter()
					.map(|email| {
						Campaign {
							id: CampaignId::parse(&email.id)?,
							state: email.state(now),
							name: email.name.unwrap_or(email.id),
						}
						.xok()
					})
					.collect::<Result<Vec<_>>>()?,
			}
			.xok()
		})
	}

	fn campaign_report(&self, campaign: CampaignId) -> Reply<CampaignReport> {
		let this = self.clone();
		Box::pin(async move {
			let action = "report campaign";
			let url = Self::path("marketing/emails", &[campaign.as_str()])?;
			let request = Request::get(url).with_param("includeStats", "true");
			let counters = this
				.api
				.send(action, request, Resend::Safe)
				.await?
				.json::<WireEmail>()?
				.stats
				.map(|stats| stats.counters)
				.filter(|counters| counters.contains_key("sent"))
				.ok_or_else(|| {
					Self::invalid(action, None, "it has no statistics yet")
				})?;
			let count =
				|name: &str| counters.get(name).copied().unwrap_or_default();
			CampaignReport {
				recipients: count("sent"),
				unique_opens: count("open"),
				clicks: count("click"),
				unsubscribed: count("unsubscribed"),
				bounced: count("bounce"),
			}
			.xok()
		})
	}
}
