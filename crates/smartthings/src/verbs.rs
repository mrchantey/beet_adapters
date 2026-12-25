//! What is read of a home, no contract being about one.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The things of the home and whether each can be reached.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SmartThingsThings(
	/// Those that can do this alone, ie `switch`, `lock` or
	/// `temperatureMeasurement`, with how each is in it.
	#[param]
	can: Option<SmolStr>,
	/// With this in their name alone, ie `kitchen`.
	#[param]
	name: Option<SmolStr>,
	/// In this room alone, by its id or name.
	#[param]
	room: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let things = ProductMount::own_of::<SmartThingsHome>(&cx.caller)
		.await?
		.things(can.as_deref(), name.as_deref(), room.as_deref())
		.await?;
	MediaBytes::serialize(MediaType::Json, &things)
}

/// A thing, what it can do and how it is in each.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SmartThingsThing(
	/// Its id.
	#[param(path)]
	id: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let thing = ProductMount::own_of::<SmartThingsHome>(&cx.caller)
		.await?
		.thing(&id)
		.await?;
	MediaBytes::serialize(MediaType::Json, &thing)
}

/// The rooms of the home.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SmartThingsRooms(
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let rooms = ProductMount::own_of::<SmartThingsHome>(&cx.caller)
		.await?
		.rooms()
		.await?;
	MediaBytes::serialize(MediaType::Json, &rooms)
}

/// The routines that may be run by `smartthings/run`.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SmartThingsScenes(
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let scenes = ProductMount::own_of::<SmartThingsHome>(&cx.caller)
		.await?
		.runnable()
		.await?;
	MediaBytes::serialize(MediaType::Json, &scenes)
}

/// What a thing that can do something is told and tells, ie the commands of
/// `switchLevel` and what each takes.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SmartThingsCapabilityOf(
	/// What it can do, ie `switchLevel`.
	#[param(path)]
	id: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let capability = ProductMount::own_of::<SmartThingsHome>(&cx.caller)
		.await?
		.capability(&id)
		.await?;
	MediaBytes::serialize(MediaType::Json, &capability)
}

/// What a thing told, the latest first.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SmartThingsHistoryOf(
	/// Its id.
	#[param(path)]
	id: SmolStr,
	/// How many, 50 by default.
	#[param]
	limit: Option<u32>,
	/// Those before these, the `next` of an answer before it.
	#[param]
	before: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let history = ProductMount::own_of::<SmartThingsHome>(&cx.caller)
		.await?
		.history(&id, limit, before.as_deref())
		.await?;
	MediaBytes::serialize(MediaType::Json, &history)
}
