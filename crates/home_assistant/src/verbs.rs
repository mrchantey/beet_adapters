//! What is read of a home, no contract being about one.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// `time`, ie `2026-12-24T09:00:00+11:00`.
fn instant(time: Option<SmolStr>) -> Result<Option<Timestamp>> {
	time.map(|time| {
		Timestamp::parse_rfc3339(&time).ok_or_else(|| {
			bevyhow!(
				"`{time}` is no time with its offset, ie \
				 `2026-12-24T09:00:00+11:00`"
			)
		})
	})
	.transpose()
}

/// The things of the home and how each is now.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn HomeAssistantThings(
	/// Of this kind alone, ie `light`, `sensor`, `lock` or `climate`.
	#[param]
	kind: Option<SmolStr>,
	/// With this in their name or id alone, ie `kitchen`.
	#[param]
	name: Option<SmolStr>,
	/// In this room alone, by its id or name. Takes an administrator's token.
	#[param]
	room: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let things = ProductMount::own_of::<HomeAssistantClient>(&cx.caller)
		.await?
		.things(kind.as_deref(), name.as_deref(), room.as_deref())
		.await?;
	MediaBytes::serialize(MediaType::Json, &things)
}

/// A thing and everything told of it, ie the brightness of a light.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn HomeAssistantThing(
	/// Its id, ie `light.kitchen`.
	#[param(path)]
	id: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let thing = ProductMount::own_of::<HomeAssistantClient>(&cx.caller)
		.await?
		.thing(&id)
		.await?;
	MediaBytes::serialize(MediaType::Json, &thing)
}

/// The rooms of the home and what is in each. Takes an administrator's token.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn HomeAssistantRooms(
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let rooms = ProductMount::own_of::<HomeAssistantClient>(&cx.caller)
		.await?
		.rooms()
		.await?;
	MediaBytes::serialize(MediaType::Json, &rooms)
}

/// What the home can be asked to do by `home_assistant/act`, and with what.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn HomeAssistantActions(
	/// Of this kind alone, ie `light`, or a script of its owner's by `script`.
	#[param]
	kind: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let actions = ProductMount::own_of::<HomeAssistantClient>(&cx.caller)
		.await?
		.actions(kind.as_deref())
		.await?;
	MediaBytes::serialize(MediaType::Json, &actions)
}

/// What a thing was and since when, the oldest first and beginning with what it
/// was at `since`. Nothing where the home kept nothing.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn HomeAssistantHistory(
	/// Its id, ie `sensor.outdoor_temperature`.
	#[param(path)]
	id: SmolStr,
	/// From this instant, ie `2026-12-24T09:00:00+11:00`. A day before `until`
	/// where left out.
	#[param]
	since: Option<SmolStr>,
	/// Up to this instant, now where left out.
	#[param]
	until: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let moments = ProductMount::own_of::<HomeAssistantClient>(&cx.caller)
		.await?
		.history(&id, instant(since)?, instant(until)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &moments)
}

/// What a camera sees now, or the picture an image is. Answers the file itself.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn HomeAssistantPicture(
	/// Its id, ie `camera.front_door`.
	#[param(path)]
	id: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	ProductMount::own_of::<HomeAssistantClient>(&cx.caller)
		.await?
		.picture(&id)
		.await
}

/// The weather a service of the home's expects.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn HomeAssistantForecast(
	/// Its id, ie `weather.home`.
	#[param(path)]
	id: SmolStr,
	/// `daily`, which it is where left out, `hourly` or `twice_daily`, not
	/// every service having each.
	#[param]
	by: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let forecast = ProductMount::own_of::<HomeAssistantClient>(&cx.caller)
		.await?
		.forecast(&id, by.as_deref())
		.await?;
	MediaBytes::serialize(MediaType::Json, &forecast)
}

/// What is on in a calendar of the home's.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn HomeAssistantEvents(
	/// Its id, ie `calendar.family`.
	#[param(path)]
	id: SmolStr,
	/// From this instant, ie `2026-12-24T09:00:00+11:00`, now where left out.
	#[param]
	since: Option<SmolStr>,
	/// Up to this instant, a week after `since` where left out.
	#[param]
	until: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let events = ProductMount::own_of::<HomeAssistantClient>(&cx.caller)
		.await?
		.events(&id, instant(since)?, instant(until)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &events)
}

/// What is on a list of the home's, ie its shopping.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn HomeAssistantItems(
	/// Its id, ie `todo.shopping_list`.
	#[param(path)]
	id: SmolStr,
	/// Those done alone where `true`, those to do where `false`, all where left
	/// out.
	#[param]
	done: Option<bool>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let items = ProductMount::own_of::<HomeAssistantClient>(&cx.caller)
		.await?
		.items(&id, done)
		.await?;
	MediaBytes::serialize(MediaType::Json, &items)
}
