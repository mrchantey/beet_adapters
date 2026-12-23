//! The one audience of a [`SquarespaceClient`], everyone its site knows, by
//! whether each
//! [accepts marketing](https://developers.squarespace.com/commerce-apis/contacts-overview#primary-email-and-marketing-preferences).
use crate::contacts::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

impl WireMarketing {
	/// Somebody who joined at any time and does not now is one who left.
	fn state(&self) -> SubscriptionState {
		match self.accepts_marketing {
			true => SubscriptionState::Subscribed,
			false if self.changed().is_some() => {
				SubscriptionState::Unsubscribed
			}
			false => SubscriptionState::NotSubscribed,
		}
	}

	/// When they last joined or left, `None` where they did neither.
	fn changed(&self) -> Option<Timestamp> {
		[self.joined_on, self.left_on]
			.into_iter()
			.flatten()
			.map(|time| time.0)
			.max()
	}
}

impl WireContact {
	fn state(&self) -> SubscriptionState {
		self.primary_email
			.as_ref()
			.and_then(|held| held.accepts_marketing.as_ref())
			.map_or(SubscriptionState::NotSubscribed, WireMarketing::state)
	}

	/// `None` for one who cannot be mailed, having no address.
	fn subscription(self) -> Option<Subscription> {
		let state = self.state();
		let held = self.primary_email?;
		Subscription {
			state,
			changed: held.accepts_marketing.and_then(|held| held.changed()),
			email: held.email,
		}
		.xsome()
	}

	/// Their joining or leaving as a feed tells it, dated by when they were
	/// first known where they did neither.
	pub fn changed_subscription(
		self,
		audience: &AudienceId,
	) -> Option<ChangedSubscription> {
		let held = self.primary_email?;
		ChangedSubscription {
			audience: audience.clone(),
			changed: held
				.accepts_marketing
				.and_then(|held| held.changed())
				.or(held.created_on.map(|time| time.0))
				.unwrap_or(Timestamp::from_secs(0)),
			email: held.email,
		}
		.xsome()
	}
}

impl SquarespaceClient {
	/// The site, an error where `audience` is another.
	async fn site_of(&self, audience: &AudienceId) -> Result<WireSite> {
		let site = WireSite::read(&self.api).await?;
		match site.id == audience.as_str() {
			true => site.xok(),
			false => Err(NewsletterError::NoAudience {
				audience: audience.clone(),
			}
			.into()),
		}
	}

	/// Error for what is no address, which a search would find in a name.
	fn check_email(action: &str, email: &str) -> Result {
		match email.contains('@') {
			true => OK,
			false => Err(Self::failure(
				action,
				ApiFailureKind::Invalid,
				format!("`{email}` is no email address"),
			)),
		}
	}

	async fn accept_marketing(
		&self,
		action: &'static str,
		contact: &WireContact,
		accepts: bool,
	) -> Result {
		self.patch_contact(
			action,
			&contact.id,
			&json!({ "primaryEmail": { "acceptsMarketing": accepts } }),
		)
		.await?;
		OK
	}
}

impl NewsletterProvider for SquarespaceClient {
	fn lacks(&self, ability: NewsletterAbility) -> Option<&'static str> {
		match ability {
			NewsletterAbility::ListSubscriptions => None,
			NewsletterAbility::Campaigns
			| NewsletterAbility::CampaignReports => {
				Some("no API tells of Squarespace's email campaigns")
			}
		}
	}

	fn audiences(&self) -> Reply<Vec<NewsletterAudience>> {
		let this = self.clone();
		Box::pin(async move {
			let site = WireSite::read(&this.api).await?;
			vec![NewsletterAudience {
				id: AudienceId::parse(&site.id)?,
				name: WireText::read(site.title).unwrap_or(site.id),
				// a setting of each of its forms, which the API does not tell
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
			Self::check_email("find subscription", &email)?;
			this.site_of(&audience).await?;
			this.contact_at(&email)
				.await?
				.and_then(WireContact::subscription)
				.unwrap_or(Subscription {
					email,
					state: SubscriptionState::NotSubscribed,
					changed: None,
				})
				.xok()
		})
	}

	fn add_subscriber(
		&self,
		audience: AudienceId,
		email: SmolStr,
		_: ConsentEvidence,
	) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let action = "subscribe";
			Self::check_email(action, &email)?;
			let site = this.site_of(&audience).await?;
			let mut known = this.contact_at(&email).await?;
			// 1. nobody yet, so a contact with their consent, a second of the
			// same address being refused
			if known.is_none() {
				let request =
					Self::new_contact(site, [None, None], &email, true)?;
				match this.api.send(action, request, Self::repeatable()).await {
					Ok(_) => return OK,
					Err(err)
						if Self::refusal(&err)
							.is_some_and(SquarespaceReader::is_taken) =>
					{
						// made by the first of two sends, or by somebody else
						known = this.contact_at(&email).await?;
						if known.is_none() {
							return Err(err);
						}
					}
					Err(err) => return Err(err),
				}
			}
			// 2. somebody known, never back against their own word
			let Some(known) = known else {
				return OK;
			};
			match known.state() {
				SubscriptionState::Subscribed => OK,
				SubscriptionState::NotSubscribed => {
					this.accept_marketing(action, &known, true).await
				}
				state => Err(NewsletterError::Withheld { state }.into()),
			}
		})
	}

	fn unsubscribe(&self, audience: AudienceId, email: SmolStr) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let action = "unsubscribe";
			Self::check_email(action, &email)?;
			this.site_of(&audience).await?;
			match this.contact_at(&email).await? {
				Some(known)
					if known.state() == SubscriptionState::Subscribed =>
				{
					this.accept_marketing(action, &known, false).await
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
			this.site_of(&audience).await?;
			let Paged { items, next } =
				this.contacts_page(page.as_ref()).await?;
			Paged {
				items: items
					.into_iter()
					.filter_map(WireContact::subscription)
					.collect(),
				next,
			}
			.xok()
		})
	}
}
