//! [`Mailchimp`], the audiences, campaigns and contacts of an account.
use crate::hook::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// The audiences and campaigns of an account through the `newsletter/` verbs,
/// and one audience's contacts through `contacts/`, ie
/// `<Mailchimp account=$entity:mailchimp verbs=["newsletter"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Mailchimp>)]
pub struct Mailchimp {
	/// The [`MailchimpAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The audience by name or id: whose contacts these are, needed where the
	/// account has several, and the only one watched where it is given.
	#[reflect(default)]
	pub audience: Option<SmolStr>,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `subscriptions` and `contacts`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, five minutes by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

/// The Marketing API as one account asks it, which [`Mailchimp`] lands for its
/// own verb. The contracts are reached by their handles.
#[derive(Debug, Clone, Component)]
pub struct MailchimpClient {
	pub(crate) api: ApiClient,
	pub(crate) account: VendorAccount,
	/// The audience the contacts are of.
	pub(crate) audience: TenantRef,
	/// Whether the tag names that audience, so no other is watched.
	pub(crate) is_declared: bool,
}

impl Mailchimp {
	/// Ten at once for each user, by
	/// [its limits](https://mailchimp.com/developer/marketing/api-concepts/rate-limits-and-timeouts/),
	/// which count nothing by the minute.
	const PACE: Pace = Pace {
		at_once: 10,
		per_minute: u32::MAX,
		..Pace::UNLIMITED
	};
}

impl ProductTag for Mailchimp {
	const ID: &'static str = "mailchimp";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	fn tenant(&self) -> Option<&str> { self.audience.as_deref() }
	/// A key has none: it does whatever the user who made it may.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }

	fn land(&self, mount: &mut ProductMount) -> Result {
		let api = mount.api(
			mount.vendor::<MailchimpAccount>()?.base()?,
			Audience::Account,
			MailchimpReader,
		)?;
		let client = MailchimpClient {
			api: mount.paced(api, Self::PACE)?,
			account: mount.account()?.clone(),
			audience: mount.tenant()?,
			is_declared: self.audience.is_some(),
		};
		mount.contract(NewsletterClient::new(client.clone()))?;
		mount.contract(ContactBook::new(client.clone()))?;
		mount.own(client.clone());
		mount.verb(
			Verb::shared::<MailchimpSendCampaign>(
				"mailchimp/send-campaign/:campaign",
			)
			.and(VerbLabel::Permanent)
			.shows(MailchimpSendCampaign::describe),
		);
		mount.feed(client.changed_subscriptions());
		mount.feed(client.changed_contacts());
		mount.hook(MailchimpHook(client));
		OK
	}
}

impl ProductProvider for MailchimpClient {
	fn id(&self) -> &'static str { Mailchimp::ID }
	fn describe(&self) -> String { format!("mailchimp {:?}", self.audience) }
}

impl MailchimpClient {
	/// An error of Mailchimp's own kind for what was never sent.
	pub(crate) fn invalid(
		action: &str,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: Mailchimp::ID.into(),
			action: action.into(),
			failure: ApiFailure::new(ApiFailureKind::Invalid, message),
		}
		.into()
	}

	/// Whether Mailchimp refused with this kind.
	pub(crate) fn is_failure(err: &BevyError, kind: ApiFailureKind) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.kind == kind)
	}

	/// `None` for what is not there.
	pub(crate) fn found<T>(answer: Result<T>) -> Result<Option<T>> {
		match answer {
			Err(err) if Self::is_failure(&err, ApiFailureKind::NotFound) => {
				None.xok()
			}
			answer => answer.map(Some),
		}
	}

	/// What is beneath an audience, each segment escaped.
	pub(crate) fn beneath(audience: &str, segments: &[&str]) -> Result<Url> {
		segments
			.iter()
			.fold(Url::parse("lists")?.push(audience), |url, segment| {
				url.push(*segment)
			})
			.xok()
	}

	/// The audiences to watch: the one declared, else every one there is.
	pub(crate) async fn watched(&self) -> Result<Vec<SmolStr>> {
		match self.is_declared {
			true => vec![self.audience.get().await?.id],
			false => WireList::all(&self.api)
				.await?
				.into_iter()
				.map(|list| list.id)
				.collect(),
		}
		.xok()
	}

	/// The member an audience knows by `key`, an address in either case or a
	/// contact's id, `None` where the audience is missing too.
	pub(crate) async fn member(
		&self,
		action: &'static str,
		audience: &str,
		key: &str,
	) -> Result<Option<WireMember>> {
		let request = Request::get(Self::beneath(audience, &["members", key])?)
			.with_param("fields", &WireMember::FIELDS.join(","));
		let answer = self.api.send(action, request, Resend::Safe).await;
		match Self::found(answer)? {
			Some(response) => response.json::<WireMember>()?.xsome().xok(),
			None => None.xok(),
		}
	}

	/// A page of an audience's members, the last changed first, so one that
	/// changes as they are read is read twice and never missed.
	///
	/// Those changed at or after `since`, which Mailchimp keeps in whole
	/// seconds.
	pub(crate) async fn members(
		&self,
		action: &'static str,
		audience: &str,
		since: Option<Timestamp>,
		offset: Offset,
	) -> Result<(Vec<WireMember>, Option<Offset>)> {
		let fields = Self::fields_of("members", &WireMember::FIELDS);
		let request = Request::get(Self::beneath(audience, &["members"])?)
			.with_param("sort_field", "last_changed")
			.with_param("sort_dir", "DESC");
		// it answers those changed after a time, and not those at it
		let since = since.map(|since| {
			Timestamp::from_secs(since.millis().div_euclid(1_000))
		});
		let request = match since {
			None => request,
			Some(since) => {
				let before = since - Duration::from_secs(1);
				request.with_param(
					"since_last_changed",
					&before.format_iso8601_secs(),
				)
			}
		};
		let page = self
			.api
			.send(action, offset.ask(request, &fields), Resend::Safe)
			.await?
			.json::<WireMembers>()?;
		let next = offset.next(page.members.len(), page.total_items);
		let members = page
			.members
			.into_iter()
			.filter(|member| {
				since.is_none_or(|since| member.last_changed >= since)
			})
			.collect();
		(members, next).xok()
	}

	/// Shared with a feed, which answers as its product does.
	pub(crate) fn shared(&self) -> Arc<dyn ProductProvider> {
		Arc::new(self.clone())
	}
}
