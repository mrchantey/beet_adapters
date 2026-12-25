//! An organizer's acts at Eventbrite as commands.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Make an event, a draft nobody else can see until it is published.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn EventbriteCreateEvent(
	cx: ActionContext<EventbriteCreateEventInput>,
) -> Result<MediaBytes> {
	let EventbriteCreateEventInput { event, token } = cx.input;
	let made = EventbriteMaker::of(&cx.caller)
		.await?
		.create_event(event, EventbriteMaker::token(token))
		.await?;
	MediaBytes::serialize(MediaType::Json, &made)
}

/// What [`EventbriteCreateEvent`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct EventbriteCreateEventInput {
	pub event: EventbriteNewEvent,
	/// Names this act, so asking again makes no other. Minted where left out.
	#[serde(default)]
	pub token: Option<SmolStr>,
}

/// Change an event's name, times, place or description. The public sees a
/// change to one published at once.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn EventbriteUpdateEvent(
	cx: ActionContext<EventbriteUpdateEventInput>,
) -> Result<MediaBytes> {
	let EventbriteUpdateEventInput { event, change } = cx.input;
	let changed = ProductMount::own_of::<EventbriteClient>(&cx.caller)
		.await?
		.update_event(event, change)
		.await?;
	MediaBytes::serialize(MediaType::Json, &changed)
}

/// What [`EventbriteUpdateEvent`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct EventbriteUpdateEventInput {
	pub event: TicketedEventId,
	pub change: EventbriteEventChange,
}

/// Sell another type of ticket to an event.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn EventbriteCreateTicketType(
	cx: ActionContext<EventbriteCreateTicketTypeInput>,
) -> Result<MediaBytes> {
	let EventbriteCreateTicketTypeInput {
		event,
		ticket_type,
		token,
	} = cx.input;
	let made = EventbriteMaker::of(&cx.caller)
		.await?
		.create_ticket_type(event, ticket_type, EventbriteMaker::token(token))
		.await?;
	MediaBytes::serialize(MediaType::Json, &made)
}

/// What [`EventbriteCreateTicketType`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct EventbriteCreateTicketTypeInput {
	pub event: TicketedEventId,
	pub ticket_type: EventbriteNewTicketType,
	/// Names this act, so asking again makes no other. Minted where left out.
	#[serde(default)]
	pub token: Option<SmolStr>,
}

/// Put an event before the public, on sale.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn EventbritePublish(
	/// The event's id.
	#[param(path)]
	event: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let event = ProductMount::own_of::<EventbriteClient>(&cx.caller)
		.await?
		.publish(TicketedEventId::parse(&event)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &event)
}

/// Take an event from the public, a draft again. Eventbrite refuses one that
/// has orders, unless it is a paid one over and paid out.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn EventbriteUnpublish(
	/// The event's id.
	#[param(path)]
	event: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let event = ProductMount::own_of::<EventbriteClient>(&cx.caller)
		.await?
		.unpublish(TicketedEventId::parse(&event)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &event)
}

/// Call an event off for good. Eventbrite refuses one that has orders, which
/// are refunded first.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn EventbriteCancel(
	/// The event's id.
	#[param(path)]
	event: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let event = ProductMount::own_of::<EventbriteClient>(&cx.caller)
		.await?
		.cancel(TicketedEventId::parse(&event)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &event)
}

impl EventbriteMaker {
	/// The nearest above `route`.
	async fn of(route: &AsyncEntity) -> Result<Self> {
		let client = ProductMount::own_of::<EventbriteClient>(route).await?;
		let receipts = CallReceipts::nearest(
			route.clone(),
			Eventbrite::ID,
			client.account.name(),
		);
		client.with_receipts(receipts).xok()
	}

	fn token(token: Option<SmolStr>) -> CallToken {
		token.map_or_else(CallToken::mint, CallToken::new)
	}
}

impl EventbriteClient {
	/// Which event a call is of and when it is, for whoever is asked to
	/// consent to it.
	pub(crate) async fn describe_event(
		cx: ActionContext<Request>,
	) -> Result<String> {
		let event =
			TicketedEventId::parse(&Verb::argument(&cx.input, "event")?)?;
		let held = ProductMount::own_of::<Self>(&cx.caller)
			.await?
			.event(event.clone())
			.await?
			.ok_or_else(|| bevyhow!("there is no event `{event}`"))?;
		match held.sessions.first() {
			Some(session) => {
				format!(
					"`{}`, {}",
					held.name,
					session.span.start.format_local()?
				)
			}
			None => format!("`{}`", held.name),
		}
		.xok()
	}
}
