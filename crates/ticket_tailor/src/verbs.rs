//! What Ticket Tailor does beside its contract: the door, a ticket given, and
//! one voided.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Mark a ticket's holder as arrived. One who has already is a success.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TicketTailorCheckIn(
	/// The attendee's id, as `ticketing/attendees` lists it.
	#[param(path)]
	attendee: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let attendee = ProductMount::own_of::<TicketTailorClient>(&cx.caller)
		.await?
		.check_in(AttendeeId::parse(&attendee)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &attendee)
}

/// Mark a ticket's holder as not arrived. One who has not is a success.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TicketTailorCheckOut(
	/// The attendee's id, as `ticketing/attendees` lists it.
	#[param(path)]
	attendee: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let attendee = ProductMount::own_of::<TicketTailorClient>(&cx.caller)
		.await?
		.check_out(AttendeeId::parse(&attendee)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &attendee)
}

/// Give somebody a ticket nobody bought, which costs the box office a credit.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TicketTailorIssueTicket(
	cx: ActionContext<TicketTailorIssueTicketInput>,
) -> Result<MediaBytes> {
	let client = ProductMount::own_of::<TicketTailorClient>(&cx.caller).await?;
	let receipts = CallReceipts::nearest(
		cx.caller.clone(),
		TicketTailor::ID,
		client.account.name(),
	);
	let TicketTailorIssueTicketInput { ticket, token } = cx.input;
	let attendee = client
		.with_receipts(receipts)
		.issue_ticket(
			ticket,
			token.map_or_else(CallToken::mint, CallToken::new),
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &attendee)
}

/// What [`TicketTailorIssueTicket`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct TicketTailorIssueTicketInput {
	pub ticket: TicketTailorNewTicket,
	/// Names this act, so asking again gives no other. Minted where left out.
	#[serde(default)]
	pub token: Option<SmolStr>,
}

/// A ticket to give.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct TicketTailorNewTicket {
	pub event: TicketedEventId,
	/// One with some left, which this leaves one fewer of. One whose places
	/// are on a seating chart is refused.
	pub ticket_type: TicketTypeId,
	/// Whoever will hold it.
	pub name: SmolStr,
	#[serde(default)]
	pub email: Option<SmolStr>,
	/// Have Ticket Tailor mail it to `email`. It does so only for a box office
	/// that sends event confirmations by themselves and an event its staff have
	/// approved, and never says that it did not.
	#[serde(default)]
	pub send_email: bool,
	/// What another system calls it, which `reference` finds it by in Ticket
	/// Tailor.
	#[serde(default)]
	pub reference: Option<SmolStr>,
}

impl TicketTailorIssueTicket {
	/// What a call would give and to whom, for whoever is asked to consent to
	/// it.
	pub(crate) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let TicketTailorIssueTicketInput { ticket, .. } =
			cx.input.body.into_json().await?;
		let client =
			ProductMount::own_of::<TicketTailorClient>(&cx.caller).await?;
		let event = client
			.event(ticket.event.clone())
			.await?
			.ok_or_else(|| bevyhow!("there is no event `{}`", ticket.event))?;
		let kind = client
			.ticket_types(ticket.event.clone())
			.await?
			.into_iter()
			.find(|kind| kind.id == ticket.ticket_type)
			.ok_or_else(|| {
				bevyhow!(
					"`{}` sells no ticket type `{}`",
					event.name,
					ticket.ticket_type
				)
			})?;
		let mailed = match (&ticket.email, ticket.send_email) {
			(Some(email), true) => format!(", mailed to {email}"),
			_ => String::new(),
		};
		format!(
			"one credit, for the ticket `{}` to {} for {}{mailed}",
			kind.name, event.name, ticket.name
		)
		.xok()
	}
}

/// Void a ticket for good, putting its place back on sale. Its order stands and
/// nothing is refunded. One voided already is a success.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TicketTailorVoidTicket(
	/// The attendee's id, as `ticketing/attendees` lists it.
	#[param(path)]
	attendee: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let attendee = ProductMount::own_of::<TicketTailorClient>(&cx.caller)
		.await?
		.void_ticket(AttendeeId::parse(&attendee)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &attendee)
}

impl TicketTailorVoidTicket {
	/// Whose ticket a call would void, for whoever is asked to consent to it.
	pub(crate) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let attendee =
			AttendeeId::parse(&Verb::argument(&cx.input, "attendee")?)?;
		let held = ProductMount::own_of::<TicketTailorClient>(&cx.caller)
			.await?
			.attendee(attendee.clone())
			.await?
			.ok_or_else(|| bevyhow!("there is no ticket `{attendee}`"))?;
		format!(
			"the `{}` ticket of {} to `{}`",
			held.ticket_type_name,
			held.name.as_deref().unwrap_or("nobody named"),
			held.event
		)
		.xok()
	}
}

/// A [`TicketTailorClient`] that does an act of one token once.
pub struct TicketTailorIssuer {
	client: TicketTailorClient,
	receipts: CallReceipts,
}

impl TicketTailorClient {
	/// How long a scan is taken to be known again by its own id, which is not
	/// told.
	const SCAN_KEPT: Duration = Duration::from_secs(5 * 60);

	/// Mark whoever holds a ticket as arrived, answering it as it is then.
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::Conflict`] for one voided.
	pub async fn check_in(
		&self,
		attendee: AttendeeId,
	) -> Result<TicketAttendee> {
		let held = self.held("check in", &attendee).await?;
		if held.state != TicketState::Valid {
			return Err(Self::failure(
				"check in",
				ApiFailureKind::Conflict,
				format!("the ticket `{attendee}` is not valid"),
			));
		}
		self.scan("check in", held, true).await
	}

	/// Mark whoever holds a ticket as not arrived, answering it as it is then.
	pub async fn check_out(
		&self,
		attendee: AttendeeId,
	) -> Result<TicketAttendee> {
		let held = self.held("check out", &attendee).await?;
		self.scan("check out", held, false).await
	}

	/// Void a ticket, answering it as it is then.
	pub async fn void_ticket(
		&self,
		attendee: AttendeeId,
	) -> Result<TicketAttendee> {
		let action = "void ticket";
		let held = self.held(action, &attendee).await?;
		if held.state == TicketState::Canceled {
			return held.xok();
		}
		let answer = self
			.write::<WireVoided>(
				action,
				format!("v1/issued_tickets/{attendee}/void"),
				// said, since its place may otherwise be kept from sale
				&[("void_to_hold", "false")],
				Resend::Once {
					look: "read the ticket, which says whether it is voided",
				},
			)
			.await
			.and_then(|answer| {
				match answer.voided.read() && answer.id == attendee.as_str() {
					true => OK,
					false => Err(Self::failure(
						action,
						ApiFailureKind::OutcomeUnknown,
						"the answer does not say that it was voided",
					)),
				}
			});
		self.settle(answer, TicketAttendee {
			state: TicketState::Canceled,
			..held
		})
		.await
	}

	/// Give tickets, keeping what came of each in `receipts`.
	pub fn with_receipts(self, receipts: CallReceipts) -> TicketTailorIssuer {
		TicketTailorIssuer {
			client: self,
			receipts,
		}
	}

	/// The ticket as it is, which there must be.
	async fn held(
		&self,
		action: &'static str,
		attendee: &AttendeeId,
	) -> Result<TicketAttendee> {
		match self.find_ticket(action, attendee).await? {
			Some(ticket) => ticket.read(),
			None => Err(Self::failure(
				action,
				ApiFailureKind::NotFound,
				format!("there is no ticket `{attendee}`"),
			)),
		}
	}

	/// Add a scan to `held`, unless it reads as one already has.
	async fn scan(
		&self,
		action: &'static str,
		held: TicketAttendee,
		checked_in: bool,
	) -> Result<TicketAttendee> {
		// each scan is added to those before it, so one too many counts
		if held.checked_in == checked_in {
			return held.xok();
		}
		let quantity = if checked_in { 1 } else { -1 };
		let answer = self
			.write::<WireCheckIn>(
				action,
				"v1/check_ins",
				&[
					("issued_ticket_id", held.id.as_str()),
					("quantity", &quantity.to_string()),
					// by which one sent again is known
					("local_unique_id", CallToken::mint().as_str()),
				],
				Resend::Keyed {
					until: Timestamp::now() + Self::SCAN_KEPT,
				},
			)
			.await
			.and_then(|answer| {
				let is_it = answer.issued_ticket_id == held.id.as_str()
					&& answer.quantity == quantity;
				match is_it {
					true => OK,
					false => Err(Self::failure(
						action,
						ApiFailureKind::OutcomeUnknown,
						"the answer is of another scan",
					)),
				}
			});
		self.settle(answer, TicketAttendee { checked_in, ..held })
			.await
	}

	/// `done` where `answer` says so, or where the ticket then reads as that,
	/// since what an act asked for twice is answered is not told.
	async fn settle(
		&self,
		answer: Result,
		done: TicketAttendee,
	) -> Result<TicketAttendee> {
		let Err(err) = answer else {
			return done.xok();
		};
		match self.find_ticket("get ticket", &done.id).await {
			Ok(Some(ticket)) if ticket.read()? == done => done.xok(),
			_ => Err(err),
		}
	}
}

impl TicketTailorIssuer {
	/// Give a ticket, answering it as it was made.
	///
	/// # Errors
	/// Errors before anything is asked for where it is to be mailed and there
	/// is no address.
	pub fn issue_ticket(
		&self,
		ticket: TicketTailorNewTicket,
		token: CallToken,
	) -> Reply<AttendeeId> {
		if ticket.send_email && ticket.email.is_none() {
			return Box::pin(async {
				bevybail!("a ticket to be mailed needs an `email`")
			});
		}
		let client = self.client.clone();
		CallReceipts::once(
			Some(&self.receipts),
			"ticket_tailor/issue-ticket",
			token,
			ticket.clone(),
			move |_| Box::pin(async move { client.issue(ticket).await }),
			|made| vec![made.as_str().into()],
			|made| {
				Box::pin(async move {
					match made.first() {
						Some(made) => AttendeeId::parse(made),
						None => bevybail!("its receipt names no ticket"),
					}
				})
			},
		)
	}
}

impl TicketTailorClient {
	async fn issue(&self, ticket: TicketTailorNewTicket) -> Result<AttendeeId> {
		let action = "issue ticket";
		let mut form = vec![
			("event_id", ticket.event.as_str()),
			("ticket_type_id", ticket.ticket_type.as_str()),
			("full_name", ticket.name.as_str()),
			// said, since it might otherwise be mailed
			("send_email", match ticket.send_email {
				true => "true",
				false => "false",
			}),
		];
		if let Some(email) = &ticket.email {
			form.push(("email", email));
		}
		if let Some(reference) = &ticket.reference {
			form.push(("reference", reference));
		}
		let made = self
			.write::<WireMade>(
				action,
				"v1/issued_tickets",
				&form,
				Resend::Once {
					look: "read the event's tickets, the newest of which come first",
				},
			)
			.await?;
		// what was asked for, and one of it
		match made.data.as_slice() {
			[made]
				if made.event_id == ticket.event.as_str()
					&& made.ticket_type_id.as_deref()
						== Some(ticket.ticket_type.as_str()) =>
			{
				AttendeeId::parse(&made.id)
			}
			_ => Err(Self::failure(
				action,
				ApiFailureKind::OutcomeUnknown,
				"the answer is of no such ticket: read the event's tickets, \
				 the newest of which come first",
			)),
		}
	}
}
