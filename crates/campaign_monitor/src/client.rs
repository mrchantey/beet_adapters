//! [`CampaignMonitorClient`], the API as one client of an account asks it.
use crate::prelude::*;
use crate::types::*;
use crate::zone::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

/// The lists and campaigns of one client, which [`CampaignMonitor`] lands for
/// its own verb. The contract is reached by its handle.
#[derive(Debug, Clone, Component)]
pub struct CampaignMonitorClient {
	pub(crate) api: ApiClient,
	/// Whose lists and campaigns they are.
	pub(crate) client: TenantRef,
	/// What the client calls its time zone, asked for once.
	zone_name: Arc<Mutex<Option<SmolStr>>>,
}

impl ProductProvider for CampaignMonitorClient {
	fn id(&self) -> &'static str { CampaignMonitor::ID }
	fn describe(&self) -> String {
		format!("campaign_monitor {:?}", self.client)
	}
}

impl CampaignMonitorClient {
	pub(crate) fn new(api: ApiClient, client: TenantRef) -> Self {
		Self {
			api,
			client,
			zone_name: default(),
		}
	}

	/// Shared with a feed, which answers as its product does.
	pub(crate) fn shared(&self) -> Arc<dyn ProductProvider> {
		Arc::new(self.clone())
	}

	/// `collection/<segment>/<segment>.json`, each segment escaped, the suffix
	/// asking for JSON where the default is XML.
	pub(crate) fn path(collection: &str, segments: &[&str]) -> Result<Url> {
		let path = Url::parse(collection)?;
		let Some((last, before)) = segments.split_last() else {
			return path.xok();
		};
		before
			.iter()
			.fold(path, |path, segment| path.push(*segment))
			.push(format!("{last}.json"))
			.xok()
	}

	/// What is beneath the client, ie `lists`.
	pub(crate) async fn beneath_client(&self, segment: &str) -> Result<Url> {
		let client = self.client.get().await?;
		Self::path("clients", &[&client.id, segment])
	}

	/// Ask for something that only reads.
	pub(crate) async fn read(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<ApiResponse> {
		self.api.send(action, request, Resend::Safe).await
	}

	/// The number Campaign Monitor refused with, by the tables of
	/// [its reference](https://www.campaignmonitor.com/api/v3-3/subscribers/).
	pub(crate) fn code(err: &BevyError) -> Option<&str> {
		err.downcast_ref::<ApiError>()
			.map(|err| err.failure.code.as_str())
	}

	pub(crate) fn is_not_found(err: &BevyError) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.kind == ApiFailureKind::NotFound)
	}

	/// Every list of the client, which answers them whole.
	pub(crate) async fn lists(&self) -> Result<Vec<WireList>> {
		let request = Request::get(self.beneath_client("lists").await?);
		self.read("list audiences", request).await?.json()
	}

	/// What the client calls its time zone.
	async fn zone_name(&self) -> Result<SmolStr> {
		let held = || {
			self.zone_name
				.lock()
				.unwrap_or_else(PoisonError::into_inner)
		};
		let name = held().clone();
		if let Some(name) = name {
			return name.xok();
		}
		let client = self.client.get().await?;
		let request = Request::get(Self::path("clients", &[&client.id])?);
		let name = self
			.read("read the client's time zone", request)
			.await?
			.json::<WireClientDetails>()?
			.basic_details
			.time_zone;
		*held() = Some(name.clone());
		name.xok()
	}

	/// The zone the client's times are read by, `None` for one nobody knows.
	pub(crate) async fn zone(&self) -> Result<Option<ClientZone>> {
		ClientZone::read(&self.zone_name().await?).xok()
	}

	/// The same, where nothing can be told without it.
	pub(crate) async fn known_zone(&self) -> Result<ClientZone> {
		let name = self.zone_name().await?;
		ClientZone::read(&name).ok_or_else(|| {
			bevyhow!(
				"no time zone is known by the client's `{name}`, so what \
				 changed since a time cannot be told"
			)
		})
	}
}
