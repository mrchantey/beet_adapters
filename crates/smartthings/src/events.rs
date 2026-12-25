//! [`SmartThingsEvents`], the stream a home says over that something changed.
use crate::feed::*;
use crate::prelude::*;
use beet::exports::SendWrapper;
use beet::exports::futures_lite::Stream;
use beet::exports::futures_lite::StreamExt;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;
use std::sync::Arc;

/// Wakes the feed as a thing followed tells of anything, by
/// [Subscribe to Server-Sent Events](https://developer.smartthings.com/docs/service-integrations/sse-subscriptions).
///
/// It lands nothing itself: the time an event gives is never said to be the
/// one its attribute then has, which the feed names a change by.
#[derive(Clone)]
pub(crate) struct SmartThingsEvents {
	pub follow: SmartThingsFollow,
	/// Authorizes the stream, which an [`ApiClient`] reads no part of until it
	/// ends.
	pub auth: Arc<dyn RequestAuth>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireSubscription {
	subscription_id: SmolStr,
	registration_url: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireEvent {
	device_event: WireDeviceEvent,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireDeviceEvent {
	device_id: SmolStr,
	capability: SmolStr,
	attribute: SmolStr,
}

impl SmartThingsEvents {
	const ACTION: &'static str = "subscribe to things";
	/// How many ids one filter takes.
	pub const PER_FILTER: usize = 10;
	/// How many filters one subscription takes.
	pub const FILTERS: usize = 10;
	/// How long it may say nothing before it is taken for gone: it repeats its
	/// welcome `periodically`, and no page says how often, so this is assumed.
	const QUIET: Duration = Duration::from_secs(30 * 60);

	async fn connect(self, feed: ChangeFeed) -> Result {
		let subscription = self.subscribe().await?;
		let id = subscription.subscription_id.clone();
		let held = async {
			let events = self
				.auth
				.authorize(Self::activate(&subscription)?)
				.await?
				.send()
				.await?
				.event_source_raw()
				.await?
				.map(|event| event.map(|event| (event.event, event.data)));
			Self::hold(events, &self.follow, &feed).await
		}
		.await;
		// two may stand at once, so one done with must not wait to lapse. One
		// that already has is refused, as is no matter
		let path = Url::from("sse/subscriptions").push(id.as_str());
		let api = &self.follow.home.api;
		let ended = api.send(Self::ACTION, Request::delete(path), Resend::Safe);
		if let Err(err) = ended.await {
			debug!("smartthings: a subscription was not ended: {err}");
		}
		held
	}

	/// Ask for a stream of what the things followed tell.
	pub(crate) async fn subscribe(&self) -> Result<WireSubscription> {
		let filters = self
			.follow
			.things
			.chunks(Self::PER_FILTER)
			.map(|ids| {
				json!({
					"type": "DEVICEIDS", "value": ids,
					"eventType": ["DEVICE_EVENT"],
				})
			})
			.collect::<Vec<_>>();
		let body = json!({"name": "beet", "subscriptionFilters": filters});
		self.follow
			.home
			.api
			.send(
				Self::ACTION,
				Request::post("sse/subscriptions").with_json_body(&body)?,
				// one never activated is gone in a minute
				Resend::Safe,
			)
			.await?
			.json::<WireSubscription>()
	}

	/// The request that opens it.
	///
	/// # Errors
	/// Errors for an address that is none of SmartThings', the credential going
	/// with it.
	pub(crate) fn activate(subscription: &WireSubscription) -> Result<Request> {
		let address = &subscription.registration_url;
		let ours = format!("https://{}/", SmartThingsAccount::HOST);
		if !address.starts_with(&ours) {
			bevybail!("SmartThings gave a stream at an address not its own");
		}
		Request::get(Url::parse(address)?)
			.with_accept(MediaType::EventStream)
			.with_header_raw("user-agent", SmartThings::AGENT)
			.with_redirects(Redirects::None)
			.xok()
	}

	/// Wake `feed` for each of `events` it would tell of, until they end.
	pub(crate) async fn hold<Failed>(
		events: impl Stream<Item = Result<(String, String), Failed>>,
		follow: &SmartThingsFollow,
		feed: &ChangeFeed,
	) -> Result
	where
		Failed: core::fmt::Display,
	{
		let mut events = core::pin::pin!(events);
		let mut is_open = false;
		loop {
			let Ok(event) =
				async_ext::timeout(Self::QUIET, events.next()).await
			else {
				bevybail!("SmartThings' stream fell silent");
			};
			let (kind, data) = match event {
				Some(Ok(event)) => event,
				Some(Err(err)) => {
					bevybail!("SmartThings' stream broke: {err}")
				}
				None => bevybail!("SmartThings closed its stream"),
			};
			match (kind.as_str(), data.trim()) {
				// what came before it opened is told by nothing else
				("CONTROL_EVENT", "welcome") if !is_open => {
					is_open = true;
					feed.wake();
				}
				// it lapsed, as each does
				("CONTROL_EVENT", "goodbye") => return OK,
				("DEVICE_EVENT", data) => {
					let is_told = serde_json::from_str::<WireEvent>(data)
						.map(
							|WireEvent {
							     device_event: event,
							 }| {
								follow.things.contains(&event.device_id)
									&& follow.tells(
										&event.capability,
										&event.attribute,
									)
							},
						)
						// one that does not read may still be a change
						.unwrap_or(true);
					if is_told {
						feed.wake();
					}
				}
				_ => {}
			}
		}
	}
}

impl ProductProvider for SmartThingsEvents {
	fn id(&self) -> &'static str { SmartThings::ID }
	fn describe(&self) -> String {
		format!("events of {}", self.follow.home.describe())
	}
}

impl ChangeSocket for SmartThingsEvents {
	fn resource(&self) -> SmolStr { SmartThingsFollow::RESOURCE.into() }
	fn run(&self, feed: ChangeFeed) -> Reply {
		// a stream is read on the thread that opened it
		Box::pin(SendWrapper::new(self.clone().connect(feed)))
	}
}
