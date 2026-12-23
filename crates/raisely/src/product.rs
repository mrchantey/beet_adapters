//! [`Raisely`], what a campaign was given.
use crate::hook::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// The donations of a Raisely campaign, ie
/// `<Raisely account=$entity:run verbs=["payments"] watch=["payments"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Raisely>)]
pub struct Raisely {
	/// The [`RaiselyAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `payments`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, fifteen minutes by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

/// One campaign, which [`Raisely`] lands for its own verbs. The payments
/// contract is reached by its handle.
#[derive(Clone, Component)]
pub struct RaiselyClient {
	pub(crate) api: ApiClient,
	/// The uuid of the campaign.
	pub(crate) campaign: SmolStr,
}

impl Raisely {
	/// Well under any limit likely, Raisely
	/// [having one](https://developers.raisely.com/docs/error-handling) and not
	/// saying what it is.
	const PACE: Pace = Pace {
		at_once: 3,
		per_minute: 120,
		..Pace::UNLIMITED
	};
}

impl ProductTag for Raisely {
	const ID: &'static str = "raisely";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	/// A key has none: it does whatever an administrator may.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }

	fn land(&self, mount: &mut ProductMount) -> Result {
		let account = mount.vendor::<RaiselyAccount>()?;
		let api = mount.api(
			Url::parse(RaiselyAccount::BASE)?,
			Audience::Account,
			RaiselyReader,
		)?;
		let client = RaiselyClient {
			api: mount.paced(api, Self::PACE)?,
			campaign: account.campaign()?,
		};
		mount.contract(Payments::new(client.clone()))?;
		mount.own(client.clone());
		mount.verb(Verb::read::<RaiselyDonation>("raisely/donation/:payment"));
		mount.feed(client.changed_donations());
		mount.hook(RaiselyHook {
			client,
			declared: account.hook_secret.map(|name| mount.secret(&name)),
		});
		OK
	}
}

impl ProductProvider for RaiselyClient {
	fn id(&self) -> &'static str { Raisely::ID }
	fn describe(&self) -> String { format!("raisely {}", self.campaign) }
}

impl RaiselyClient {
	/// Shared with a feed, which answers as its product does.
	pub(crate) fn shared(&self) -> Arc<dyn ProductProvider> {
		Arc::new(self.clone())
	}

	/// Whether the vendor said there is no such thing.
	pub(crate) fn is_missing(err: &BevyError) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.kind == ApiFailureKind::NotFound)
	}

	/// `id` as a part of a path, one that would lead to another refused.
	pub(crate) fn path_id(id: &str) -> Result<&str> {
		let is_uuid = !id.is_empty()
			&& id
				.chars()
				.all(|char| char.is_ascii_alphanumeric() || char == '-');
		match is_uuid {
			true => id.xok(),
			false => bevybail!("`{id}` is no uuid of Raisely's"),
		}
	}

	/// Ask for `request`, a read.
	pub(crate) async fn read<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<T> {
		self.api.send(action, request, Resend::Safe).await?.json()
	}

	/// The [donation](https://developers.raisely.com/reference/getdonation) of
	/// this id, `None` where there is none. One of another campaign is refused,
	/// a key reading more than its own.
	pub(crate) async fn donation(
		&self,
		id: &str,
	) -> Result<Option<WireDonation>> {
		let request = Request::get(format!("donations/{}", Self::path_id(id)?))
			.with_param("private", "true");
		let donation = match self
			.read::<WireData<WireDonation>>("get donation", request)
			.await
		{
			Err(err) if Self::is_missing(&err) => return None.xok(),
			answer => answer?.data,
		};
		match &donation.campaign_uuid {
			Some(campaign) if *campaign != self.campaign => bevybail!(
				"that donation is of the campaign `{campaign}`, and this \
				 account's is `{}`",
				self.campaign
			),
			_ => donation.xsome().xok(),
		}
	}
}
