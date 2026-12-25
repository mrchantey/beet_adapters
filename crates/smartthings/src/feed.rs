//! What changes in a home, asked for.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;

/// The things followed in a home.
#[derive(Debug, Clone)]
pub(crate) struct SmartThingsFollow {
	pub home: SmartThingsHome,
	/// Their ids.
	pub things: Vec<SmolStr>,
	/// The attributes told of, ie `lock.lock`, empty for every one.
	pub attributes: Vec<SmolStr>,
}

/// An attribute that was told again since it was last looked at.
struct ToldAttribute {
	/// `<thing>/<part>/<capability>.<attribute>`.
	id: SmolStr,
	value: Json,
	unit: Option<SmolStr>,
	told: Timestamp,
}

impl ModifiedEntry for ToldAttribute {
	fn id(&self) -> SmolStr { self.id.clone() }
	fn modified(&self) -> Timestamp { self.told }
	/// What it was then, which it may be no longer.
	fn body(&self) -> Option<Value> {
		let mut body = json!({"value": self.value});
		if let Some(unit) = &self.unit {
			body["unit"] = unit.as_str().into();
		}
		Value::from_serde(body).ok()
	}
}

impl SmartThingsFollow {
	pub const RESOURCE: &'static str = "things";
	/// How often to ask, the [stream](crate::events::SmartThingsEvents)
	/// besides saying when to. At this pace a month takes some 9,000 of the
	/// 100,000 calls the Developer plan has.
	const INTERVAL: Duration = Duration::from_secs(5 * 60);
	/// How far behind another's a thing's own time may be. Every attribute is
	/// in each answer, so a long one asks for no more.
	const OVERLAP: Duration = Duration::from_secs(24 * 60 * 60);

	/// Whether `attribute` of `capability` is told of.
	pub fn tells(&self, capability: &str, attribute: &str) -> bool {
		!Withheld::is(capability, attribute)
			&& (self.attributes.is_empty()
				|| self.attributes.iter().any(|followed| {
					followed.rsplit_once('.') == Some((capability, attribute))
				}))
	}

	/// By the `timestamp` of each attribute, when it
	/// [was last updated](https://developer.smartthings.com/docs/service-integrations/query-and-list-devices),
	/// so a button pressed twice is two changes though its value is the same.
	pub fn feed(&self) -> impl ChangeFeedProvider + use<> {
		let follow = self.clone();
		ModifiedFeed {
			product: Arc::new(self.home.clone()),
			resource: Self::RESOURCE.into(),
			scope: FeedScope::Tenant(self.home.tenant.clone()),
			interval: Self::INTERVAL,
			overlap: Self::OVERLAP,
			ask: move |since: Option<Timestamp>, _| {
				let follow = follow.clone();
				Box::pin(async move {
					Paged {
						items: follow
							.told()
							.await?
							.into_iter()
							.filter(|entry| {
								since.is_none_or(|since| entry.told >= since)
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

	/// Everything told of the things followed, by `list` of
	/// `endpoint/devices.js`, which takes the ids of several.
	async fn told(&self) -> Result<Vec<ToldAttribute>> {
		const ACTION: &str = "read the things followed";
		let devices = self
			.home
			.devices(ACTION, |request| {
				self.things.iter().fold(
					request.with_param("includeStatus", "true"),
					|request, id| request.with_param("deviceId", id),
				)
			})
			.await?;
		let missing = self
			.things
			.iter()
			.filter(|id| !devices.iter().any(|device| device.device_id == **id))
			.cloned()
			.collect::<Vec<_>>();
		if !missing.is_empty() {
			let said = format!(
				"`{}` in `follow` is not in this home, so nothing is told of it",
				missing.join("`, `")
			);
			if missing.len() == self.things.len() {
				return Err(SmartThingsHome::failure(
					ACTION,
					ApiFailureKind::NotFound,
					said,
				));
			}
			// one taken away silences no other
			warn!("smartthings: {said}");
		}
		let mut told = Vec::new();
		for device in devices {
			// a filter it does not know would answer every one
			if !self.things.contains(&device.device_id) {
				continue;
			}
			for component in device.components {
				for held in component.capabilities {
					let capability = held.id;
					for (attribute, now) in held.status {
						let Some(time) = now.timestamp else {
							continue;
						};
						if now.value.is_null()
							|| !self.tells(&capability, &attribute)
						{
							continue;
						}
						told.push(ToldAttribute {
							id: format!(
								"{}/{}/{capability}.{attribute}",
								device.device_id, component.id
							)
							.into(),
							value: now.value,
							unit: now.unit,
							told: time,
						});
					}
				}
			}
		}
		told.xok()
	}
}
