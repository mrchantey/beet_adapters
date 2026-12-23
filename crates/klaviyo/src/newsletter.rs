//! The lists and campaigns of a [`KlaviyoClient`], by
//! [consent](https://developers.klaviyo.com/en/docs/collect_email_and_sms_consent_via_api),
//! [campaigns](https://developers.klaviyo.com/en/docs/campaigns_api_overview)
//! and [reports](https://developers.klaviyo.com/en/reference/reporting_api_overview).
use crate::client::*;
use crate::feed::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// Somebody as one list knows them.
struct ListedProfile {
	email: SmolStr,
	state: SubscriptionState,
	changed: Option<Timestamp>,
	/// Whether they are on the list, whatever they agreed to.
	is_member: bool,
}

impl KlaviyoClient {
	async fn list(&self, id: &AudienceId) -> Result<WireList> {
		let request = Request::get(Self::path("lists", &[id.as_str()])?);
		let answer =
			self.api.send("read audience", request, Resend::Safe).await;
		Self::of_audience(answer, id)?
			.json::<WireDocument<WireList>>()?
			.data
			.xok()
	}

	/// A list not there as the audience it is.
	pub(crate) fn of_audience<T>(
		answer: Result<T>,
		audience: &AudienceId,
	) -> Result<T> {
		Self::found(answer)?.ok_or_else(|| {
			NewsletterError::NoAudience {
				audience: audience.clone(),
			}
			.into()
		})
	}

	/// The one with this address, on the list or not, `None` where the list is
	/// there and nobody has it.
	async fn listed(
		&self,
		audience: &AudienceId,
		email: &str,
	) -> Result<Option<ListedProfile>> {
		let action = "read subscription";
		let query = || ProfileQuery {
			filter: Self::by_email([email]).xsome(),
			is_consent: true,
			..default()
		};
		// 1. on the list, which answers for one not there
		let answer = self
			.profiles(action, Some(audience.as_str()), query())
			.await;
		let member =
			Self::of_audience(answer, audience)?.data.into_iter().next();
		// 2. else anywhere, since who left is on no list
		let is_member = member.is_some();
		let profile = match member {
			Some(member) => member.xsome(),
			None => self
				.profiles(action, None, query())
				.await?
				.data
				.into_iter()
				.next(),
		};
		profile
			.map(|profile| {
				let (state, changed) =
					profile.state(audience.as_str(), is_member);
				ListedProfile {
					email: profile
						.attributes
						.email
						.unwrap_or_else(|| email.into()),
					state,
					changed,
					is_member,
				}
			})
			.xok()
	}

	/// The document changing one address's consent on one list, `kind` being
	/// the job that does.
	fn consent_job(
		kind: &str,
		audience: &AudienceId,
		email: &str,
		consent: &str,
	) -> serde_json::Value {
		json!({
			"type": kind,
			"attributes": {
				"profiles": { "data": [{
					"type": "profile",
					"attributes": {
						"email": email,
						"subscriptions": {
							"email": { "marketing": { "consent": consent } },
						},
					},
				}] },
			},
			"relationships": {
				"list": { "data": { "type": "list", "id": audience.as_str() } },
			},
		})
	}

	/// A campaign and what `include` names of it.
	pub(crate) async fn campaign(
		&self,
		action: &'static str,
		campaign: &CampaignId,
		include: &str,
	) -> Result<WireDocument<WireCampaign, WireCampaignPart>> {
		let request =
			Request::get(Self::path("campaigns", &[campaign.as_str()])?)
				.with_param("include", include);
		self.api.send(action, request, Resend::Safe).await?.json()
	}

	/// Any metric of the account, which a report must name and which only its
	/// conversions, never asked for, depend on.
	async fn metric(&self, action: &'static str) -> Result<SmolStr> {
		self.api
			.send(action, Request::get("metrics"), Resend::Safe)
			.await?
			.json::<WirePage<WireMetric>>()?
			.data
			.into_iter()
			.next()
			.map(|metric| metric.id)
			.ok_or_else(|| {
				Self::invalid(
					action,
					"a report names a metric, and it has none",
				)
			})
	}
}

impl NewsletterProvider for KlaviyoClient {
	fn lacks(&self, _: NewsletterAbility) -> Option<&'static str> { None }

	fn audiences(&self) -> Reply<Vec<NewsletterAudience>> {
		let api = self.api.clone();
		Box::pin(async move {
			WireList::all(&api)
				.await?
				.into_iter()
				.map(|list| {
					NewsletterAudience {
						id: AudienceId::parse(&list.id)?,
						double_opt_in: list.double_opt_in(),
						// one with no name of its own
						name: list
							.attributes
							.name
							.unwrap_or_else(|| list.id.clone()),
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
			match this.listed(&audience, &email).await? {
				Some(held) => Subscription {
					email: held.email,
					state: held.state,
					changed: held.changed,
				},
				None => Subscription {
					email,
					state: SubscriptionState::NotSubscribed,
					changed: None,
				},
			}
			.xok()
		})
	}

	/// A list that asks to confirm mails its confirmation itself, and says
	/// nothing of the person until they have.
	fn add_subscriber(
		&self,
		audience: AudienceId,
		email: SmolStr,
		evidence: ConsentEvidence,
	) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let mut job = Self::consent_job(
				"profile-subscription-bulk-create-job",
				&audience,
				&email,
				"SUBSCRIBED",
			);
			job["attributes"]["custom_source"] = json!(evidence.source);
			let resend = match this.list(&audience).await?.double_opt_in() {
				Some(false) => Resend::Safe,
				// a second would be a second confirmation
				_ => Resend::Once {
					look: "read the subscription, or ask whether a \
					       confirmation came",
				},
			};
			let request =
				Request::post("profile-subscription-bulk-create-jobs");
			this.api
				.send("add subscriber", Self::document(request, &job)?, resend)
				.await?;
			OK
		})
	}

	/// Klaviyo unsubscribes one who is not on the list from every list, so only
	/// a member is ever sent, and once. One blocked is sent too, since a block
	/// may be lifted and their consent would still stand.
	fn unsubscribe(&self, audience: AudienceId, email: SmolStr) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let is_leaving =
				this.listed(&audience, &email).await?.is_some_and(|held| {
					held.is_member
						&& held.state != SubscriptionState::Unsubscribed
				});
			if !is_leaving {
				return OK;
			}
			let job = Self::consent_job(
				"profile-subscription-bulk-delete-job",
				&audience,
				&email,
				"UNSUBSCRIBED",
			);
			let request =
				Request::post("profile-subscription-bulk-delete-jobs");
			this.api
				.send(
					"unsubscribe",
					Self::document(request, &job)?,
					Resend::Once {
						look: "read the subscription again",
					},
				)
				.await?;
			OK
		})
	}

	/// Those on the list, then those who left it.
	fn subscriptions(
		&self,
		audience: AudienceId,
		page: Option<PageCursor>,
	) -> Reply<Paged<Subscription>> {
		let this = self.clone();
		Box::pin(async move {
			let walk = match page {
				Some(page) => ListWalk::read(&page)?,
				None => ListWalk::new([audience.as_str().into()]),
			};
			let answer = this.walk("list subscriptions", None, walk).await;
			let page = Self::of_audience(answer, &audience)?;
			Paged {
				next: page.next,
				items: page
					.items
					.into_iter()
					.filter(|held| {
						// read once, among those who left
						!held.is_member
							|| held
								.profile
								.suppressed_from(&held.audience)
								.is_none()
					})
					.filter_map(|held| {
						let (state, changed) =
							held.profile.state(&held.audience, held.is_member);
						Subscription {
							state,
							changed,
							// one known by a phone alone is mailed nothing
							email: held.profile.attributes.email?,
						}
						.xsome()
					})
					.collect(),
			}
			.xok()
		})
	}

	fn campaigns(&self, page: Option<PageCursor>) -> Reply<Paged<Campaign>> {
		let api = self.api.clone();
		Box::pin(async move {
			let request = Request::get("campaigns")
				.with_param("page[size]", &Self::PAGE.to_string())
				.with_param("sort", "-created_at")
				.with_param("include", "campaign-messages");
			let request = match &page {
				Some(page) => request.with_param("page[cursor]", page.as_str()),
				None => request,
			};
			let page = api
				.send("list campaigns", request, Resend::Safe)
				.await?
				.json::<WirePage<WireCampaign, WireCampaignPart>>()?;
			Paged {
				next: page.next()?.map(PageCursor::new),
				items: page
					.data
					.iter()
					.map(|campaign| campaign.read(&page.included))
					.collect::<Result<Vec<_>>>()?,
			}
			.xok()
		})
	}

	/// The year from when it went out, the most a report covers.
	fn campaign_report(&self, campaign: CampaignId) -> Reply<CampaignReport> {
		const DAY: Duration = Duration::from_secs(24 * 60 * 60);
		let this = self.clone();
		Box::pin(async move {
			let action = "read campaign report";
			let held = this
				.campaign(action, &campaign, "campaign-messages")
				.await?;
			let Some(sent) = held.data.send_time(&held.included) else {
				return Err(Self::invalid(action, "it has not been sent"));
			};
			let start = sent - DAY;
			let end = (start + DAY * 364).min(Timestamp::now() + DAY);
			let report = json!({
				"type": "campaign-values-report",
				"attributes": {
					"statistics": WireReport::STATISTICS,
					"timeframe": {
						"start": start.format_iso8601_secs(),
						"end": end.format_iso8601_secs(),
					},
					"conversion_metric_id": this.metric(action).await?,
					"filter": format!(
						"equals(campaign_id,{})",
						Self::quoted(campaign.as_str())
					),
				},
			});
			let request = Self::document(
				Request::post("campaign-values-reports"),
				&report,
			)?;
			this.api
				.send(action, request, Resend::Safe)
				.await?
				.json::<WireDocument<WireReport>>()?
				.data
				.read()
				.xok()
		})
	}
}
