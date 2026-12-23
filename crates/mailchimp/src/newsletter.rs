//! The audiences and campaigns of a [`MailchimpClient`], by
//! [members](https://mailchimp.com/developer/marketing/api/list-members/),
//! [campaigns](https://mailchimp.com/developer/marketing/api/campaigns/) and
//! [reports](https://mailchimp.com/developer/marketing/api/reports/).
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

impl MailchimpClient {
	/// The audience `id` is, which Mailchimp answers as it does a missing
	/// member.
	async fn list(&self, id: &AudienceId) -> Result<WireList> {
		let request = Request::get(Self::beneath(id.as_str(), &[])?)
			.with_param("fields", "id,name,double_optin");
		let answer =
			self.api.send("read audience", request, Resend::Safe).await;
		match Self::found(answer)? {
			Some(response) => response.json(),
			None => Err(NewsletterError::NoAudience {
				audience: id.clone(),
			}
			.into()),
		}
	}

	/// The member with this address, `None` where the audience is there and
	/// knows nobody by it.
	async fn subscriber(
		&self,
		audience: &AudienceId,
		email: &str,
	) -> Result<Option<WireMember>> {
		let action = "read subscription";
		// a hash or a contact's id would find somebody too
		if !email.contains('@') {
			return Err(Self::invalid(
				action,
				format!("`{email}` is no email address"),
			));
		}
		let found = self.member(action, audience.as_str(), email).await?;
		if found.is_none() {
			self.list(audience).await?;
		}
		found.xok()
	}

	/// Write the status of an address the audience knows.
	async fn set_status(
		&self,
		action: &'static str,
		audience: &AudienceId,
		email: &str,
		status: &str,
	) -> Result {
		let request = Request::patch(Self::beneath(audience.as_str(), &[
			"members", email,
		])?)
		.with_param("skip_merge_validation", "true")
		.with_json_body(&json!({ "status": status }))?;
		self.api.send(action, request, Resend::Safe).await?;
		OK
	}

	pub(crate) async fn campaign(
		&self,
		action: &'static str,
		campaign: &CampaignId,
	) -> Result<WireCampaign> {
		let url = Url::parse("campaigns")?.push(campaign.as_str());
		let request = Request::get(url)
			.with_param("fields", &WireCampaign::FIELDS.join(","));
		self.api.send(action, request, Resend::Safe).await?.json()
	}
}

impl NewsletterProvider for MailchimpClient {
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
						name: list.name,
						double_opt_in: Some(list.double_optin),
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
			match this.subscriber(&audience, &email).await? {
				Some(member) => Subscription {
					state: member.state(),
					changed: Some(member.last_changed),
					email: member.email_address.unwrap_or(email),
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

	/// Mailchimp mails no confirmation to one added as `subscribed`, so an
	/// audience that asks for one is given them as `pending`.
	fn add_subscriber(
		&self,
		audience: AudienceId,
		email: SmolStr,
		evidence: ConsentEvidence,
	) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let action = "add subscriber";
			// 1. as its audience has it
			let status = match this.list(&audience).await?.double_optin {
				true => WireMember::PENDING,
				false => WireMember::SUBSCRIBED,
			};
			let request =
				Request::post(Self::beneath(audience.as_str(), &["members"])?)
					.with_param("skip_merge_validation", "true")
					.with_json_body(&json!({
						"email_address": email,
						"status": status,
						"timestamp_signup":
							evidence.agreed.format_iso8601_secs(),
					}))?;
			// 2. a second is refused, so nobody known is ever overwritten
			let err = match this.api.send(action, request, Resend::Safe).await {
				Ok(_) => return OK,
				Err(err) if Self::is_failure(&err, ApiFailureKind::Invalid) => {
					err
				}
				Err(err) => return Err(err),
			};
			// 3. added by the first of two sends, or known as a contact alone
			let Some(member) = this.subscriber(&audience, &email).await? else {
				return Err(err);
			};
			match member.state() {
				SubscriptionState::Subscribed | SubscriptionState::Pending => {
					OK
				}
				SubscriptionState::NotSubscribed => {
					this.set_status(action, &audience, &email, status).await
				}
				state => Err(NewsletterError::Withheld { state }.into()),
			}
		})
	}

	fn unsubscribe(&self, audience: AudienceId, email: SmolStr) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let Some(member) = this.subscriber(&audience, &email).await? else {
				return OK;
			};
			match member.state() {
				SubscriptionState::Subscribed
				| SubscriptionState::Pending
				| SubscriptionState::NotSubscribed => {
					this.set_status(
						"unsubscribe",
						&audience,
						&email,
						WireMember::UNSUBSCRIBED,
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
			let offset = Offset::read(page.as_ref())?;
			let (members, next) = this
				.members("list subscriptions", audience.as_str(), None, offset)
				.await?;
			Paged {
				items: members
					.into_iter()
					.filter_map(|member| {
						Subscription {
							state: member.state(),
							changed: Some(member.last_changed),
							// one known by a phone alone is mailed nothing
							email: member.email_address?,
						}
						.xsome()
					})
					.collect(),
				next: next.map(Offset::cursor),
			}
			.xok()
		})
	}

	fn campaigns(&self, page: Option<PageCursor>) -> Reply<Paged<Campaign>> {
		let api = self.api.clone();
		Box::pin(async move {
			let offset = Offset::read(page.as_ref())?;
			let request = Request::get("campaigns")
				.with_param("sort_field", "create_time")
				.with_param("sort_dir", "DESC");
			let fields = Self::fields_of("campaigns", &WireCampaign::FIELDS);
			let request = offset.ask(request, &fields);
			let page = api
				.send("list campaigns", request, Resend::Safe)
				.await?
				.json::<WireCampaigns>()?;
			Paged {
				next: offset
					.next(page.campaigns.len(), page.total_items)
					.map(Offset::cursor),
				items: page
					.campaigns
					.into_iter()
					.map(WireCampaign::read)
					.collect::<Result<Vec<_>>>()?,
			}
			.xok()
		})
	}

	fn campaign_report(&self, campaign: CampaignId) -> Reply<CampaignReport> {
		let api = self.api.clone();
		Box::pin(async move {
			let url = Url::parse("reports")?.push(campaign.as_str());
			let request = Request::get(url).with_param(
				"fields",
				"emails_sent,unsubscribed,opens.unique_opens,\
				 clicks.clicks_total,bounces",
			);
			api.send("read campaign report", request, Resend::Safe)
				.await?
				.json::<WireReport>()?
				.read()
				.xok()
		})
	}
}
