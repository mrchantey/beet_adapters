//! What changes in a home, asked for.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;
use std::sync::Arc;

/// The things followed in a home, and when each last changed.
#[derive(Debug, Clone)]
pub(crate) struct HomeFollow {
	pub client: HomeAssistantClient,
	/// Their ids.
	pub things: Vec<SmolStr>,
}

/// A thing whose state is another since it was last told of.
struct ChangedThing {
	id: SmolStr,
	state: SmolStr,
	changed: Timestamp,
}

impl ModifiedEntry for ChangedThing {
	fn id(&self) -> SmolStr { self.id.clone() }
	fn modified(&self) -> Timestamp { self.changed }
	/// What it was then, which it may be no longer.
	fn body(&self) -> Option<Value> { HomeFollow::body(&self.state) }
}

impl HomeFollow {
	pub const RESOURCE: &'static str = "things";
	/// How often to ask, the [socket](crate::socket::HomeAssistantSocket)
	/// telling of a change as it happens.
	const INTERVAL: Duration = Duration::from_secs(60);

	/// What a change says beside its thing.
	pub fn body(state: &str) -> Option<Value> {
		Value::from_serde(json!({"state": state})).ok()
	}

	/// By `last_changed`, which moves with the state and not with an attribute
	/// (<https://www.home-assistant.io/docs/configuration/state_object/>).
	/// Every state is one answer, so nothing is late and none overlaps.
	pub fn feed(&self) -> impl ChangeFeedProvider + use<> {
		let follow = self.clone();
		ModifiedFeed {
			product: Arc::new(self.client.clone()),
			resource: Self::RESOURCE.into(),
			scope: FeedScope::Account(self.client.account.clone()),
			interval: Self::INTERVAL,
			overlap: Duration::ZERO,
			ask: move |since: Option<Timestamp>, _| {
				let follow = follow.clone();
				Box::pin(async move {
					let states = follow.client.states().await?;
					Paged {
						items: states
							.into_iter()
							.filter(|state| {
								follow.things.contains(&state.entity_id)
									&& since.is_none_or(|since| {
										state.last_changed >= since
									})
							})
							.map(|state| ChangedThing {
								id: state.entity_id,
								state: state.state,
								changed: state.last_changed,
							})
							.collect(),
						next: None,
					}
					.xok()
				}) as Reply<_>
			},
			lists_all: true,
		}
	}
}
