//! Who a [`CampaignMonitorClient`] may mail, by
//! [lists](https://www.campaignmonitor.com/api/v3-3/lists/) and
//! [subscribers](https://www.campaignmonitor.com/api/v3-3/subscribers/).
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// Where a walk of a list's subscribers goes on, written `unconfirmed:2`: the
/// listing, and a page of it by number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ListingPage {
	/// Into [`WireSubscriber::LISTINGS`].
	listing: usize,
	page: u64,
}

impl ListingPage {
	pub const START: Self = Self {
		listing: 0,
		page: 1,
	};

	pub fn read(page: &str) -> Result<Self> {
		page.split_once(':')
			.and_then(|(listing, page)| {
				Self {
					listing: WireSubscriber::LISTINGS
						.iter()
						.position(|held| *held == listing)?,
					page: page.parse().ok()?,
				}
				.xsome()
			})
			.ok_or_else(|| bevyhow!("`{page}` is no page of a list"))
	}

	pub fn listing(&self) -> &'static str {
		WireSubscriber::LISTINGS[self.listing]
	}

	/// `next` being the listing's own next page, else the listing after.
	fn onward(self, next: Option<u64>) -> Option<Self> {
		match next {
			Some(page) => Self { page, ..self }.xsome(),
			None => (self.listing + 1 < WireSubscriber::LISTINGS.len())
				.then_some(Self {
					listing: self.listing + 1,
					page: 1,
				}),
		}
	}
}

impl core::fmt::Display for ListingPage {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		write!(f, "{}:{}", self.listing(), self.page)
	}
}

/// Why a list would not add somebody, by the codes of
/// [adding a subscriber](https://www.campaignmonitor.com/api/v3-3/subscribers/#adding-a-subscriber).
struct AddRefusal;

impl AddRefusal {
	const NOT_IN_LIST: &'static str = "203";

	fn state(code: &str) -> Option<SubscriptionState> {
		match code {
			"204" => SubscriptionState::Suppressed,
			"205" => SubscriptionState::Removed,
			"206" => SubscriptionState::Unsubscribed,
			"207" => SubscriptionState::Undeliverable,
			"208" => SubscriptionState::Pending,
			_ => return None,
		}
		.xsome()
	}
}

impl CampaignMonitorClient {
	/// What is not there being the audience.
	fn in_audience<T>(audience: &AudienceId, answer: Result<T>) -> Result<T> {
		answer.map_err(|err| match Self::is_not_found(&err) {
			true => NewsletterError::NoAudience {
				audience: audience.clone(),
			}
			.into(),
			false => err,
		})
	}

	/// A page of those `audience` knows in one state, and where to go on. Those
	/// who came to be so after `since` alone, a day by the client's own
	/// calendar.
	pub(crate) async fn listing(
		&self,
		action: &'static str,
		audience: &AudienceId,
		since: Option<Date>,
		at: ListingPage,
	) -> Result<(Vec<WireSubscriber>, Option<ListingPage>)> {
		let url = Self::path("lists", &[audience.as_str(), at.listing()])?;
		let request = Request::get(url)
			.with_param("page", &at.page.to_string())
			.with_param("pagesize", WirePage::<WireSubscriber>::SIZE)
			.with_param("orderfield", "date")
			.with_param("orderdirection", "asc");
		let request = match since {
			Some(since) => request.with_param("date", &since.to_string()),
			None => request,
		};
		let page =
			Self::in_audience(audience, self.read(action, request).await)?
				.json::<WirePage<WireSubscriber>>()?;
		let next = at.onward(page.next());
		(page.results, next).xok()
	}

	/// Somebody `audience` knows, `None` where it is there and does not.
	async fn subscriber(
		&self,
		audience: &AudienceId,
		email: &str,
	) -> Result<Option<WireSubscriber>> {
		let url = Self::path("subscribers", &[audience.as_str()])?;
		let request = Request::get(url)
			.with_param("email", email)
			.with_param("includetrackingpreference", "true");
		match self.read("read subscription", request).await {
			Err(err) if Self::code(&err) == Some(AddRefusal::NOT_IN_LIST) => {
				None.xok()
			}
			answer => Self::in_audience(audience, answer)?
				.json::<WireSubscriber>()?
				.xsome()
				.xok(),
		}
	}

	/// The client's refusal to mail `email`, `None` where there is none. Read a
	/// thousand at a time, the newest first, nothing answering for one alone.
	async fn suppression(
		&self,
		email: &str,
	) -> Result<Option<WireSuppression>> {
		let url = self.beneath_client("suppressionlist").await?;
		let mut number = 1;
		loop {
			let request = Request::get(url.clone())
				.with_param("page", &number.to_string())
				.with_param("pagesize", WirePage::<WireSuppression>::SIZE)
				.with_param("orderfield", "date")
				.with_param("orderdirection", "desc");
			let page = self
				.read("read the suppression list", request)
				.await?
				.json::<WirePage<WireSuppression>>()?;
			let next = page.next();
			let found = page
				.results
				.into_iter()
				.find(|held| held.email_address.eq_ignore_ascii_case(email));
			match (found, next) {
				(None, Some(next)) => number = next,
				(found, _) => return found.xok(),
			}
		}
	}

	/// Whether the client holds a yes or no of `email` to tracking, one answer
	/// for all its lists, so any list that knows them tells it.
	async fn has_said_tracking(&self, email: &str) -> Result<bool> {
		let request = Request::get(self.beneath_client("listsforemail").await?)
			.with_param("email", email);
		let lists = self
			.read("read the lists of a subscriber", request)
			.await?
			.json::<Vec<WireEmailList>>()?;
		let Some(list) = lists.first() else {
			return false.xok();
		};
		let audience = AudienceId::parse(&list.id)?;
		self.subscriber(&audience, email)
			.await?
			.and_then(|held| held.consent_to_track)
			.is_some_and(|said| matches!(said.as_str(), "Yes" | "No"))
			.xok()
	}
}

impl NewsletterProvider for CampaignMonitorClient {
	fn lacks(&self, _: NewsletterAbility) -> Option<&'static str> { None }

	/// A call for each, which alone says whether it asks to confirm.
	fn audiences(&self) -> Reply<Vec<NewsletterAudience>> {
		let this = self.clone();
		Box::pin(async move {
			let mut audiences = Vec::new();
			for list in this.lists().await? {
				let request = Request::get(Self::path("lists", &[&list.id])?);
				let details = this
					.read("read audience", request)
					.await?
					.json::<WireListDetails>()?;
				audiences.push(NewsletterAudience {
					id: AudienceId::parse(&list.id)?,
					name: details.title,
					double_opt_in: Some(details.confirmed_opt_in),
				});
			}
			audiences.xok()
		})
	}

	/// One active in the list is, whatever the suppression list says, since one
	/// resubscribed to a list is
	/// [still on it](https://help.campaignmonitor.com/articles/Knowledge/suppression-list).
	fn subscription(
		&self,
		audience: AudienceId,
		email: SmolStr,
	) -> Reply<Subscription> {
		let this = self.clone();
		Box::pin(async move {
			// 1. as the list has them
			let zone = this.zone().await?;
			if let Some(held) = this.subscriber(&audience, &email).await? {
				return held.read(zone.as_ref());
			}
			// 2. as the client has them
			match this.suppression(&email).await? {
				Some(held) => Subscription {
					email,
					state: held.state(),
					changed: zone
						.map(|zone| zone.time(&held.date))
						.transpose()?,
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

	/// A list that asks to confirm does so by itself. Nobody who left is added
	/// again, which Campaign Monitor is asked to refuse too.
	fn add_subscriber(
		&self,
		audience: AudienceId,
		email: SmolStr,
		_: ConsentEvidence,
	) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			// 1. they agreed to mail and not to be tracked, and an answer they
			// gave before is left. `Unchanged` with none held is read as a yes
			let tracking = match this.has_said_tracking(&email).await? {
				true => "Unchanged",
				false => "No",
			};
			// 2. added, or as they were
			let url = Self::path("subscribers", &[audience.as_str()])?;
			let request = Request::post(url).with_json_body(&json!({
				"EmailAddress": email,
				"Resubscribe": false,
				"ConsentToTrack": tracking,
			}))?;
			let answer =
				this.api.send("add subscriber", request, Resend::Safe).await;
			let Err(err) = answer else {
				return OK;
			};
			match Self::code(&err).and_then(AddRefusal::state) {
				Some(SubscriptionState::Pending) => OK,
				Some(state) => Err(NewsletterError::Withheld { state }.into()),
				None => Self::in_audience(&audience, Err(err)),
			}
		})
	}

	fn unsubscribe(&self, audience: AudienceId, email: SmolStr) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			// 1. who is out already is left
			let state = async || {
				let held = this.subscriber(&audience, &email).await?;
				held.map(|held| held.state()).xok::<BevyError>()
			};
			let is_pending = match state().await? {
				Some(SubscriptionState::Subscribed) => false,
				Some(SubscriptionState::Pending) => true,
				_ => return OK,
			};
			let url =
				Self::path("subscribers", &[audience.as_str(), "unsubscribe"])?;
			let request = Request::post(url)
				.with_json_body(&json!({ "EmailAddress": email }))?;
			this.api.send("unsubscribe", request, Resend::Safe).await?;
			// 2. documented of the active alone
			if is_pending && state().await? == Some(SubscriptionState::Pending)
			{
				bevybail!(
					"they were asked to confirm and have not yet, and Campaign \
					 Monitor left them so: remove them from the list in its own \
					 pages"
				);
			}
			OK
		})
	}

	/// Those in each state in turn.
	fn subscriptions(
		&self,
		audience: AudienceId,
		page: Option<PageCursor>,
	) -> Reply<Paged<Subscription>> {
		let this = self.clone();
		Box::pin(async move {
			let at = match page {
				Some(page) => ListingPage::read(page.as_str())?,
				None => ListingPage::START,
			};
			let zone = this.zone().await?;
			let (held, next) = this
				.listing("list subscriptions", &audience, None, at)
				.await?;
			Paged {
				items: held
					.into_iter()
					.map(|held| held.read(zone.as_ref()))
					.collect::<Result<Vec<_>>>()?,
				next: next.map(|next| PageCursor::new(next.to_string())),
			}
			.xok()
		})
	}

	fn campaigns(&self, page: Option<PageCursor>) -> Reply<Paged<Campaign>> {
		let this = self.clone();
		Box::pin(async move { this.campaign_page(page).await })
	}

	fn campaign_report(&self, campaign: CampaignId) -> Reply<CampaignReport> {
		let this = self.clone();
		Box::pin(async move {
			this.summary("read campaign report", &campaign)
				.await?
				.read()
				.xok()
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Each listing is read to its end, then the one after.
	#[beet::test]
	fn walks_each_state() {
		let next = ListingPage::START.onward(Some(2)).unwrap();
		next.to_string().xpect_eq("active:2");
		let next = ListingPage::read("active:2").unwrap().onward(None);
		next.unwrap().to_string().xpect_eq("unconfirmed:1");
		ListingPage::read("deleted:7")
			.unwrap()
			.onward(None)
			.xpect_none();
		for page in ["", "2", "stats:1", "active:"] {
			ListingPage::read(page).xpect_err();
		}
	}
}
