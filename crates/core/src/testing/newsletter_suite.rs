//! The suite of [`NewsletterClient`].
use super::*;
use crate::prelude::*;
use beet::prelude::*;

/// What a mock holds for the suite of [`NewsletterClient`].
#[derive(Debug, Clone)]
pub struct NewsletterMockIds {
	/// Every audience there is.
	pub audiences: Vec<AudienceId>,
	/// The one asked about most, which a new subscriber joins without being
	/// asked to confirm, where its vendor allows that.
	pub audience: AudienceId,
	/// One that asks a new subscriber to confirm, `None` where the vendor does
	/// not say which do.
	pub confirmed: Option<AudienceId>,
	/// An id of the vendor's own shape that no audience has.
	pub missing: AudienceId,
	/// Everyone `audience` knows and their state, over at least three pages
	/// where the product lists them, somebody in each state it tells apart, and
	/// a letter in every address.
	pub subscriptions: Vec<(SmolStr, SubscriptionState)>,
	/// Every campaign, newest first and over at least three pages, empty where
	/// the product lacks [`NewsletterAbility::Campaigns`].
	pub campaigns: Vec<Campaign>,
	/// A campaign that was sent and how it did, `None` where the product lacks
	/// [`NewsletterAbility::CampaignReports`].
	pub report: Option<(CampaignId, CampaignReport)>,
}

impl ContractSuite for NewsletterClient {
	type MockIds = NewsletterMockIds;

	fn run(handle: Self, mock: MockTransport, ids: Self::MockIds) -> Reply {
		Box::pin(async move {
			let suite = NewsletterSuite {
				checks: ContractChecks::new(&mock),
				handle,
				ids,
			};
			suite.audiences().await?;
			suite.states().await?;
			suite.listings().await?;
			suite.campaigns().await?;
			suite.subscribes().await?;
			suite.keeps_out().await?;
			suite.confirms().await?;
			suite.unsubscribes().await?;
			suite.missing_audience().await?;
			suite.checks.hides_credential(&suite.handle)
		})
	}
}

struct NewsletterSuite {
	checks: ContractChecks,
	handle: NewsletterClient,
	ids: NewsletterMockIds,
}

impl NewsletterSuite {
	/// Every audience, and which of them asks to confirm.
	async fn audiences(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
		} = self;
		let held = checks.ok("audiences", handle.audiences().await)?;
		let is_whole = held.len() == ids.audiences.len()
			&& ids
				.audiences
				.iter()
				.all(|id| held.iter().any(|audience| audience.id == *id));
		self.expect("audiences", "every audience", is_whole)?;
		let asks = |id: &AudienceId| {
			held.iter()
				.find(|audience| audience.id == *id)
				.and_then(|audience| audience.double_opt_in)
		};
		if let Some(confirmed) = &ids.confirmed {
			let is_told = asks(confirmed) == Some(true);
			self.expect("audiences", "double opt-in", is_told)?;
		}
		checks.read("audiences", || handle.audiences()).await
	}

	/// Each state is told as it is, in either case, and somebody never seen is
	/// not subscribed.
	async fn states(&self) -> Result {
		let audience = &self.ids.audience;
		for (email, state) in self.one_of_each() {
			for email in [
				email.clone(),
				email.to_uppercase().into(),
				email.to_lowercase().into(),
			] {
				let held = self.state(audience, email.clone()).await?;
				if held != state {
					bevybail!(
						"`subscription` answered {held:?} for `{email}`, who \
						 is {state:?}"
					);
				}
			}
		}
		let unseen = Self::email(self.checks.next_act());
		let held = self.state(audience, unseen).await?;
		let is_unseen = held == SubscriptionState::NotSubscribed;
		self.expect(
			"subscription",
			"`NotSubscribed` for an address never seen",
			is_unseen,
		)?;
		let Some((email, _)) = self.ids.subscriptions.first() else {
			bevybail!("give the mock's audience subscriptions");
		};
		self.checks
			.read("subscription", || {
				self.handle.subscription(audience.clone(), email.clone())
			})
			.await
	}

	/// Everyone is listed once, in the state each reads alone.
	async fn listings(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
		} = self;
		let ask = |page: Option<PageCursor>| {
			handle.subscriptions(ids.audience.clone(), page)
		};
		let is_listed = handle.supports(NewsletterAbility::ListSubscriptions);
		let first = checks.ability("subscriptions", is_listed, ask(None));
		if first.await?.is_none() {
			return OK;
		}
		let all = checks.pages("subscriptions", ask).await?;
		let is_whole = all.len() == ids.subscriptions.len()
			&& ids.subscriptions.iter().all(|(email, state)| {
				all.iter().any(|listed| {
					listed.email.eq_ignore_ascii_case(email)
						&& listed.state == *state
				})
			});
		self.expect("subscriptions", "every state of everyone", is_whole)?;
		checks.read("subscriptions", || ask(None)).await
	}

	/// The campaigns newest first, and how one did.
	async fn campaigns(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
		} = self;
		// 1. what there is
		let is_listed = handle.supports(NewsletterAbility::Campaigns);
		let first =
			checks.ability("campaigns", is_listed, handle.campaigns(None));
		if first.await?.is_some() {
			let all = checks
				.pages("campaigns", |page| handle.campaigns(page))
				.await?;
			let is_whole = all == ids.campaigns;
			self.expect("campaigns", "campaigns, newest first", is_whole)?;
			checks.read("campaigns", || handle.campaigns(None)).await?;
		}
		// 2. how one did
		let is_reported = handle.supports(NewsletterAbility::CampaignReports);
		if is_reported != ids.report.is_some() {
			bevybail!(
				"give the mock a report where its product has \
				 `CampaignReports`, and none where it lacks them"
			);
		}
		let campaign = match &ids.report {
			Some((campaign, _)) => campaign.clone(),
			None => CampaignId::parse("conformance")?,
		};
		let ask = || handle.campaign_report(campaign.clone());
		let held = checks.ability("campaign report", is_reported, ask());
		let Some(held) = held.await? else {
			return OK;
		};
		let is_right = ids
			.report
			.as_ref()
			.is_some_and(|(_, report)| held == *report);
		self.expect("campaign report", "numbers", is_right)?;
		checks.read("campaign report", ask).await?;
		checks.missing_parent("campaign report", ask).await
	}

	/// Somebody who agreed is subscribed, once, whatever becomes of a reply.
	async fn subscribes(&self) -> Result {
		let audience = &self.ids.audience;
		let act = self.checks.next_act();
		let outcome = self
			.checks
			.ok("subscribe", self.subscribe(audience, act).await)?;
		let is_accepted = outcome == SubscribeOutcome::Accepted;
		self.expect("subscribe", "acceptance", is_accepted)?;
		let state = self.state(audience, Self::email(act)).await?;
		self.expect("subscribe", "subscription", Self::is_joined(&state))?;
		// again
		let outcome = self
			.checks
			.ok("subscribe", self.subscribe(audience, act).await)?;
		let is_already = outcome == SubscribeOutcome::Already(state);
		self.expect("subscribe", "`Already` when repeated", is_already)?;
		// with any one of its replies spoiled
		self.checks
			.settles(
				"subscribe",
				|_| Box::pin(async { OK }),
				|act| self.subscribe(audience, act),
				|act| self.joined(act),
			)
			.await
	}

	/// Nobody who left or was blocked is subscribed again.
	async fn keeps_out(&self) -> Result {
		let audience = &self.ids.audience;
		for (email, state) in self.one_of_each() {
			if !Self::is_withheld(&state) {
				continue;
			}
			let answer = self.subscribe_as(audience, email.clone()).await;
			let is_withheld = answer.as_ref().err().is_some_and(|err| {
				err.downcast_ref::<NewsletterError>()
					== Some(&NewsletterError::Withheld {
						state: state.clone(),
					})
			});
			if !is_withheld {
				bevybail!(
					"`subscribe` did not answer `Withheld` for somebody \
					 {state:?}"
				);
			}
			let is_kept = self.state(audience, email).await? == state;
			self.expect("subscribe", "refusal, the state kept", is_kept)?;
		}
		OK
	}

	/// An audience that asks to confirm is never joined without.
	async fn confirms(&self) -> Result {
		let Some(audience) = &self.ids.confirmed else {
			return OK;
		};
		let act = self.checks.next_act();
		self.checks
			.ok("subscribe", self.subscribe(audience, act).await)?;
		let state = self.state(audience, Self::email(act)).await?;
		let is_asked = state == SubscriptionState::Pending;
		self.expect("subscribe", "confirmation its audience asks", is_asked)
	}

	/// Somebody unsubscribed is out, stays out, and it may be asked again.
	async fn unsubscribes(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
		} = self;
		let audience = &ids.audience;
		let unsubscribe =
			|email: SmolStr| handle.unsubscribe(audience.clone(), email);
		// 1. twice, and never back
		let act = checks.next_act();
		checks.ok("subscribe", self.subscribe(audience, act).await)?;
		for _ in 0..2 {
			checks.ok("unsubscribe", unsubscribe(Self::email(act)).await)?;
			let state = self.state(audience, Self::email(act)).await?;
			let is_out = Self::is_withheld(&state);
			self.expect("unsubscribe", "refusal that is kept", is_out)?;
		}
		let is_back = self.subscribe(audience, act).await.is_ok();
		self.expect("subscribe", "refusal of who left", !is_back)?;
		// 2. somebody never seen, and each who is out already
		let unseen = Self::email(checks.next_act());
		checks.ok("unsubscribe", unsubscribe(unseen.clone()).await)?;
		let is_joined = Self::is_joined(&self.state(audience, unseen).await?);
		self.expect("unsubscribe", "outcome for one unseen", !is_joined)?;
		for (email, state) in self.one_of_each() {
			if Self::is_withheld(&state) {
				checks.ok("unsubscribe", unsubscribe(email.clone()).await)?;
				let state = self.state(audience, email).await?;
				let is_out = Self::is_withheld(&state);
				self.expect("unsubscribe", "refusal that is kept", is_out)?;
			}
		}
		// 3. with any one of its replies spoiled
		checks
			.settles(
				"unsubscribe",
				|act| {
					let subscribed = self.subscribe(audience, act);
					Box::pin(async move { subscribed.await.map(|_| ()) })
				},
				|act| unsubscribe(Self::email(act)),
				|act| {
					let joined = self.joined(act);
					Box::pin(async move { (!joined.await?).xok() })
				},
			)
			.await
	}

	/// An audience that is not there is said to be missing, which is not that
	/// nobody is in it.
	async fn missing_audience(&self) -> Result {
		let Self { handle, ids, .. } = self;
		let missing = || ids.missing.clone();
		let act = self.checks.next_act();
		let email = Self::email(act);
		self.is_missing(
			"subscription",
			handle.subscription(missing(), email.clone()).await,
		)?;
		self.is_missing("subscribe", self.subscribe(&missing(), act).await)?;
		self.is_missing(
			"unsubscribe",
			handle.unsubscribe(missing(), email).await,
		)?;
		match handle.supports(NewsletterAbility::ListSubscriptions) {
			true => self.is_missing(
				"subscriptions",
				handle.subscriptions(missing(), None).await,
			),
			false => OK,
		}
	}

	// ---- what the checks are made of ----

	/// The address of the act of this number, unlike any the mock holds.
	fn email(act: usize) -> SmolStr {
		format!("conformance-{act}@example.com").into()
	}

	/// Waiting to confirm, or to be mailed.
	fn is_joined(state: &SubscriptionState) -> bool {
		matches!(
			state,
			SubscriptionState::Subscribed | SubscriptionState::Pending
		)
	}

	/// Only its owner can change it.
	fn is_withheld(state: &SubscriptionState) -> bool {
		!Self::is_joined(state) && *state != SubscriptionState::NotSubscribed
	}

	/// The first of the mock's in each state.
	fn one_of_each(&self) -> Vec<(SmolStr, SubscriptionState)> {
		self.ids.subscriptions.iter().fold(
			Vec::new(),
			|mut found, (email, state)| {
				if !found.iter().any(|(_, held)| held == state) {
					found.push((email.clone(), state.clone()));
				}
				found
			},
		)
	}

	/// The state of `email`, answered under its own address.
	async fn state(
		&self,
		audience: &AudienceId,
		email: SmolStr,
	) -> Result<SubscriptionState> {
		let held = self.handle.subscription(audience.clone(), email.clone());
		let held = self.checks.ok("subscription", held.await)?;
		let is_theirs = held.email.eq_ignore_ascii_case(&email);
		self.expect("subscription", "address", is_theirs)?;
		held.state.xok()
	}

	/// Whether the act of this number joined the audience.
	fn joined(&self, act: usize) -> Reply<bool> {
		let held = self
			.handle
			.subscription(self.ids.audience.clone(), Self::email(act));
		Box::pin(async move { Self::is_joined(&held.await?.state).xok() })
	}

	fn subscribe(
		&self,
		audience: &AudienceId,
		act: usize,
	) -> Reply<SubscribeOutcome> {
		self.subscribe_as(audience, Self::email(act))
	}

	fn subscribe_as(
		&self,
		audience: &AudienceId,
		email: SmolStr,
	) -> Reply<SubscribeOutcome> {
		let (handle, audience) = (self.handle.clone(), audience.clone());
		Box::pin(async move {
			let evidence = ConsentEvidence {
				source: "ticked the box".into(),
				agreed: Timestamp::now(),
			};
			handle.subscribe(audience, &email, evidence).await
		})
	}

	/// Whether `answer` says the audience is missing.
	fn is_missing<T>(&self, what: &str, answer: Result<T>) -> Result {
		let is_said = answer.as_ref().err().is_some_and(|err| {
			let is_ours = matches!(
				err.downcast_ref::<NewsletterError>(),
				Some(NewsletterError::NoAudience { .. })
			);
			let is_theirs = err.downcast_ref::<ApiError>().is_some_and(|err| {
				err.failure.kind == ApiFailureKind::NotFound
			});
			is_ours || is_theirs
		});
		self.expect(what, "refusal of an audience not there", is_said)
	}

	fn expect(&self, what: &str, field: &str, holds: bool) -> Result {
		match holds {
			true => OK,
			false => bevybail!("`{what}` did not give its {field}"),
		}
	}
}

#[cfg(test)]
mod test {
	use super::super::accounting_suite::test::*;
	use super::*;
	use serde_json::json;
	use std::sync::Arc;
	use std::sync::Mutex;
	use std::sync::MutexGuard;
	use std::sync::PoisonError;

	// ---- the adapter ----

	/// Its mailing lists, which hold no campaigns.
	#[derive(Debug, Clone, Component, Reflect)]
	#[reflect(Component)]
	#[component(on_insert = ProductMount::on_insert::<OfficeNews>)]
	struct OfficeNews {
		#[entities]
		account: Entity,
		#[reflect(default)]
		flaw: NewsFlaw,
		#[reflect(default)]
		verbs: Vec<SmolStr>,
	}

	/// A mistake the suite must find.
	#[derive(Debug, Default, Clone, Copy, PartialEq, Reflect)]
	#[reflect(Default)]
	enum NewsFlaw {
		#[default]
		Absent,
		/// Whoever left reads as never seen.
		ForgetsWhoLeft,
		/// An address is asked for as it is written.
		MindsCase,
		/// Everyone is subscribed at once, whatever the audience asks.
		SkipsConfirmation,
		/// An audience that is not there reads as an empty one.
		MissesNoAudience,
	}

	impl ProductTag for OfficeNews {
		const ID: &'static str = "office_news";
		fn source(&self) -> ProductSource {
			ProductSource::Account(self.account)
		}
		fn verbs(&self) -> &[SmolStr] { &self.verbs }
		fn scopes() -> Vec<ScopeNeed> { Vec::new() }
		fn land(&self, mount: &mut ProductMount) -> Result {
			let api = mount.api(
				OfficeAccount::base()?,
				Audience::Account,
				StatusReader,
			)?;
			mount.contract(NewsletterClient::new(OfficeLists {
				api: OfficeApi(api),
				flaw: self.flaw,
			}))
		}
	}

	#[derive(Clone)]
	struct OfficeLists {
		api: OfficeApi,
		flaw: NewsFlaw,
	}

	impl OfficeLists {
		/// The audience, an error where there is none.
		async fn audience(&self, id: AudienceId) -> Result<NewsletterAudience> {
			self.api.find("audience", json!(id)).await?.ok_or_else(|| {
				NewsletterError::NoAudience { audience: id }.into()
			})
		}

		/// As the vendor keeps it.
		fn key(&self, email: SmolStr) -> SmolStr {
			match self.flaw {
				NewsFlaw::MindsCase => email,
				_ => email.to_lowercase().into(),
			}
		}

		/// Harmless to repeat, its reply saying nothing worth reading.
		async fn set(
			&self,
			audience: AudienceId,
			email: SmolStr,
			state: SubscriptionState,
		) -> Result {
			let request = Request::post("set").with_json_body(&json!([
				audience,
				self.key(email),
				state
			]))?;
			self.api.0.send("set", request, Resend::Safe).await?;
			OK
		}
	}

	impl ProductProvider for OfficeLists {
		fn id(&self) -> &'static str { "office_news" }
		fn describe(&self) -> String { "office news".into() }
	}

	impl NewsletterProvider for OfficeLists {
		fn lacks(&self, ability: NewsletterAbility) -> Option<&'static str> {
			match ability {
				NewsletterAbility::ListSubscriptions => None,
				_ => Some("it keeps nothing it sent"),
			}
		}
		fn audiences(&self) -> Reply<Vec<NewsletterAudience>> {
			self.api.call("audiences", json!(null), Resend::Safe)
		}
		/// The vendor answers alike where the person or the audience is not
		/// there.
		fn subscription(
			&self,
			audience: AudienceId,
			email: SmolStr,
		) -> Reply<Subscription> {
			let this = self.clone();
			Box::pin(async move {
				let key = this.key(email.clone());
				let found = this
					.api
					.find::<Subscription>(
						"subscription",
						json!([audience, key]),
					)
					.await?;
				if found.is_none() && this.flaw != NewsFlaw::MissesNoAudience {
					this.audience(audience).await?;
				}
				let mut held = found.unwrap_or(Subscription {
					email,
					state: SubscriptionState::NotSubscribed,
					changed: None,
				});
				if this.flaw == NewsFlaw::ForgetsWhoLeft
					&& held.state == SubscriptionState::Unsubscribed
				{
					held.state = SubscriptionState::NotSubscribed;
				}
				held.xok()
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
				let held = this.audience(audience.clone()).await?;
				let state = match held.double_opt_in {
					Some(true) if this.flaw != NewsFlaw::SkipsConfirmation => {
						SubscriptionState::Pending
					}
					_ => SubscriptionState::Subscribed,
				};
				this.set(audience, email, state).await
			})
		}
		fn unsubscribe(&self, audience: AudienceId, email: SmolStr) -> Reply {
			let this = self.clone();
			Box::pin(async move {
				let held =
					this.subscription(audience.clone(), email.clone()).await?;
				if !NewsletterSuite::is_joined(&held.state) {
					return OK;
				}
				this.set(audience, email, SubscriptionState::Unsubscribed)
					.await
			})
		}
		fn subscriptions(
			&self,
			audience: AudienceId,
			page: Option<PageCursor>,
		) -> Reply<Paged<Subscription>> {
			self.api.call(
				"subscriptions",
				json!([audience, page]),
				Resend::Safe,
			)
		}
	}

	// ---- its mock ----

	/// Two audiences, the first with seven addresses, three to a page.
	#[derive(Clone)]
	struct ListsMock(Arc<Mutex<Vec<(AudienceId, Subscription)>>>);

	impl Default for ListsMock {
		fn default() -> Self {
			let held = Self::known()
				.into_iter()
				.map(|(email, state)| {
					let held = Subscription {
						email: email.to_lowercase().into(),
						state,
						changed: None,
					};
					(Self::id("news"), held)
				})
				.collect();
			Self(Arc::new(Mutex::new(held)))
		}
	}

	impl ListsMock {
		fn id(id: &str) -> AudienceId { AudienceId::parse(id).unwrap() }

		fn audiences() -> Vec<NewsletterAudience> {
			[("news", false), ("events", true)]
				.map(|(id, asks)| NewsletterAudience {
					id: Self::id(id),
					name: id.into(),
					double_opt_in: Some(asks),
				})
				.into()
		}

		fn known() -> Vec<(SmolStr, SubscriptionState)> {
			(1..=7)
				.map(|index| {
					let state = match index {
						1 => SubscriptionState::Pending,
						2 => SubscriptionState::Unsubscribed,
						3 => SubscriptionState::Suppressed,
						_ => SubscriptionState::Subscribed,
					};
					(format!("P{index}@Example.com").into(), state)
				})
				.collect()
		}

		fn ids() -> NewsletterMockIds {
			NewsletterMockIds {
				audiences: vec![Self::id("news"), Self::id("events")],
				audience: Self::id("news"),
				confirmed: Some(Self::id("events")),
				missing: Self::id("nowhere"),
				subscriptions: Self::known(),
				campaigns: Vec::new(),
				report: None,
			}
		}

		fn held(&self) -> MutexGuard<'_, Vec<(AudienceId, Subscription)>> {
			self.0.lock().unwrap_or_else(PoisonError::into_inner)
		}

		fn reply(&self, action: &str, body: &[u8]) -> Result<Response> {
			let mut held = self.held();
			let audience = |id: &AudienceId| {
				Self::audiences().into_iter().find(|held| held.id == *id)
			};
			match action {
				"audiences" => Response::with_json(&Self::audiences()),
				"audience" => match audience(&serde_json::from_slice(body)?) {
					Some(audience) => Response::with_json(&audience),
					None => Response::not_found().xok(),
				},
				"subscription" => {
					let (id, email) =
						serde_json::from_slice::<(AudienceId, SmolStr)>(body)?;
					let found = held.iter().find(|(audience, held)| {
						*audience == id && held.email == email
					});
					match found {
						Some((_, held)) => Response::with_json(held),
						None => Response::not_found().xok(),
					}
				}
				"set" => {
					let (id, email, state) = serde_json::from_slice::<(
						AudienceId,
						SmolStr,
						SubscriptionState,
					)>(body)?;
					held.retain(|(audience, held)| {
						*audience != id || held.email != email
					});
					held.push((id, Subscription {
						email,
						state,
						changed: None,
					}));
					Response::with_json(&())
				}
				"subscriptions" => {
					let (id, page) = serde_json::from_slice::<(
						AudienceId,
						Option<PageCursor>,
					)>(body)?;
					if audience(&id).is_none() {
						return Response::not_found().xok();
					}
					let listed = held
						.iter()
						.filter(|(audience, _)| *audience == id)
						.map(|(_, held)| held.clone())
						.collect();
					Response::with_json(&OfficeReplies::page(listed, page))
				}
				_ => Response::not_found().xok(),
			}
		}
	}

	impl VendorMock for ListsMock {
		fn install(&self, app: &mut App) {
			app.register_type::<OfficeAccount>()
				.register_type::<OfficeNews>();
		}
		fn answer(
			&self,
			request: Request,
		) -> SendBoxedFuture<Result<Response>> {
			let this = self.clone();
			Box::pin(async move {
				let (parts, body) = request.into_parts();
				let body = body.into_bytes().await?;
				let action = parts.path().last().cloned().unwrap_or_default();
				this.reply(&action, &body)
			})
		}
		fn refuse(
			&self,
			_: &Request,
			refusal: MockRefusal,
		) -> Option<Response> {
			OfficeReplies::refuse(refusal)
		}
		fn happen(&self, _: MockEvent) {}
	}

	// ---- its suite ----

	async fn run(flaw: NewsFlaw) -> Result {
		let scene = format!(
			r#"
<OfficeAccount bx:ref="office" name="office"/>
<OfficeNews account=$entity:office flaw={flaw:?} verbs=["newsletter"]/>
"#
		);
		MockTransport::new(ListsMock::default())
			.run(&scene, move |scene| async move {
				let news = scene.handle::<NewsletterClient>().await?;
				let ids = ListsMock::ids();
				NewsletterClient::run(news, scene.mock.clone(), ids).await
			})
			.await
	}

	async fn found(flaw: NewsFlaw) -> String {
		run(flaw).await.unwrap_err().to_string()
	}

	/// Lists with no campaigns.
	#[beet::test(timeout_ms = 30_000)]
	async fn conforms() { run(NewsFlaw::Absent).await.unwrap(); }

	/// Somebody who left would be subscribed again.
	#[beet::test(timeout_ms = 30_000)]
	async fn finds_who_left_forgotten() {
		found(NewsFlaw::ForgetsWhoLeft)
			.await
			.xpect_contains("who is Unsubscribed");
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn finds_an_address_by_its_case() {
		found(NewsFlaw::MindsCase)
			.await
			.xpect_contains("answered NotSubscribed");
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn finds_a_confirmation_skipped() {
		found(NewsFlaw::SkipsConfirmation)
			.await
			.xpect_contains("confirmation");
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn finds_an_audience_never_missed() {
		found(NewsFlaw::MissesNoAudience)
			.await
			.xpect_contains("audience not there");
	}
}
