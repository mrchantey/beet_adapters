//! What Humanitix does beside its contracts: the door, and a ticket handed on.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// Mark a ticket's holder as arrived. One who has already is a success.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn HumanitixCheckIn(
	/// The attendee's id, as `ticketing/attendees` lists it.
	#[param(path)]
	attendee: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let attendee = ProductMount::own_of::<HumanitixClient>(&cx.caller)
		.await?
		.check_in(AttendeeId::parse(&attendee)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &attendee)
}

/// Mark a ticket's holder as not arrived. One who has not is a success.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn HumanitixCheckOut(
	/// The attendee's id, as `ticketing/attendees` lists it.
	#[param(path)]
	attendee: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let attendee = ProductMount::own_of::<HumanitixClient>(&cx.caller)
		.await?
		.check_out(AttendeeId::parse(&attendee)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &attendee)
}

/// Hand a ticket on to somebody else. The one there was is canceled and another
/// made, and Humanitix writes to both people and to the host.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn HumanitixTransfer(
	cx: ActionContext<HumanitixTransferInput>,
) -> Result<MediaBytes> {
	let client = ProductMount::own_of::<HumanitixClient>(&cx.caller).await?;
	let receipts = CallReceipts::nearest(
		cx.caller.clone(),
		Humanitix::ID,
		client.account.name(),
	);
	let HumanitixTransferInput {
		attendee,
		to,
		token,
	} = cx.input;
	let attendee = client
		.with_receipts(receipts)
		.transfer(
			attendee,
			to,
			token.map_or_else(CallToken::mint, CallToken::new),
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &attendee)
}

/// What [`HumanitixTransfer`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct HumanitixTransferInput {
	pub attendee: AttendeeId,
	pub to: HumanitixHolder,
	/// Names this act, so asking again hands on nothing more. Minted where left
	/// out.
	#[serde(default)]
	pub token: Option<SmolStr>,
}

/// Whom a ticket goes to, Humanitix taking none without every one of these.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct HumanitixHolder {
	pub given_name: SmolStr,
	pub family_name: SmolStr,
	pub email: SmolStr,
	pub phone: SmolStr,
}

impl HumanitixTransfer {
	/// Whose ticket a call would hand on and to whom, for whoever is asked to
	/// consent to it.
	pub(crate) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let HumanitixTransferInput { attendee, to, .. } =
			cx.input.body.into_json().await?;
		let held = ProductMount::own_of::<HumanitixClient>(&cx.caller)
			.await?
			.attendee(attendee.clone())
			.await?
			.ok_or_else(|| bevyhow!("there is no ticket `{attendee}`"))?;
		format!(
			"the `{}` ticket of {}, to {} {} at {}",
			held.ticket_type_name,
			held.name.as_deref().unwrap_or("nobody named"),
			to.given_name,
			to.family_name,
			to.email
		)
		.xok()
	}
}

/// A [`HumanitixClient`] that does an act of one token once.
pub struct HumanitixTransfers {
	client: HumanitixClient,
	receipts: CallReceipts,
}

impl HumanitixClient {
	/// Mark whoever holds a ticket as arrived, answering it as it is then.
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::Conflict`] for one canceled or handed on.
	pub async fn check_in(
		&self,
		attendee: AttendeeId,
	) -> Result<TicketAttendee> {
		self.scan("check in", attendee, "check-in", true).await
	}

	/// Mark whoever holds a ticket as not arrived, answering it as it is then.
	pub async fn check_out(
		&self,
		attendee: AttendeeId,
	) -> Result<TicketAttendee> {
		self.scan("check out", attendee, "check-out", false).await
	}

	/// Hand tickets on, keeping what came of each in `receipts`.
	pub fn with_receipts(self, receipts: CallReceipts) -> HumanitixTransfers {
		HumanitixTransfers {
			client: self,
			receipts,
		}
	}

	async fn scan(
		&self,
		action: &'static str,
		attendee: AttendeeId,
		path: &'static str,
		checked_in: bool,
	) -> Result<TicketAttendee> {
		// 1. whose it is, read before since the answer to a scan does not say
		let held = self.attendee(attendee.clone()).await?.ok_or_else(|| {
			Self::failure(
				action,
				ApiFailureKind::NotFound,
				format!("there is no ticket `{attendee}`"),
			)
		})?;
		// 2. done again is done once
		let url = Self::ticket_path(&attendee, path)?;
		let request = self.within_market(Request::post(url));
		self.api.send(action, request, Resend::Safe).await?;
		TicketAttendee { checked_in, ..held }.xok()
	}

	fn ticket_path(attendee: &AttendeeId, path: &str) -> Result<String> {
		match EventPart::split(attendee.as_str()) {
			Some((event, ticket)) => {
				format!("events/{event}/tickets/{ticket}/{path}").xok()
			}
			None => bevybail!("`{attendee}` is no ticket of Humanitix's"),
		}
	}
}

impl HumanitixTransfers {
	/// Cancel a ticket and give `to` another in its place, answering that one.
	/// Everybody concerned is written to.
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::QuotaSpent`] past ten in a day.
	pub fn transfer(
		&self,
		attendee: AttendeeId,
		to: HumanitixHolder,
		token: CallToken,
	) -> Reply<AttendeeId> {
		let client = self.client.clone();
		let arguments = (attendee.clone(), to.clone());
		CallReceipts::once(
			Some(&self.receipts),
			"humanitix/transfer",
			token,
			arguments,
			move |_| {
				Box::pin(async move {
					let request = Request::post(HumanitixClient::ticket_path(
						&attendee, "transfer",
					)?)
					.with_json_body(&json!({
						"firstName": to.given_name,
						"lastName": to.family_name,
						"email": to.email,
						"mobile": to.phone,
					}))?;
					client
						.api
						.send("hand on ticket", request, Resend::Once {
							look: "read the ticket: it is canceled where it \
							       was handed on",
						})
						.await?
						.json::<WireTicket>()?
						.id()
				})
			},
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
