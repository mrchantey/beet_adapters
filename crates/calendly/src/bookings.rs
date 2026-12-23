//! The meetings of a [`CalendlyDesk`], a booking being one invitee's place at
//! one.
use crate::product::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

impl BookingProvider for CalendlyDesk {
	fn lacks(&self, ability: BookingAbility) -> Option<&'static str> {
		match ability {
			BookingAbility::Answer => Some(
				"an invitee's booking is confirmed as it is made, and no call \
				 accepts or declines one",
			),
			BookingAbility::Reschedule => Some(
				"no call moves a meeting: its invitee moves it at the \
				 `reschedule_url` Calendly sends them",
			),
			BookingAbility::ChooseNotice => Some(
				"Calendly writes to an invitee by the settings of the event \
				 type, and no call takes a choice",
			),
			BookingAbility::KnownGuests => {
				Some("an invitee is booked by name and email, never by an id")
			}
			BookingAbility::Keyed => Some("no write takes an idempotency key"),
			BookingAbility::CloseNights => Some("it sells no nights"),
			// a start time must be open as it is booked
			BookingAbility::Cancel | BookingAbility::RefuseClashes => None,
		}
	}

	/// A page is of meetings, whose invitees Calendly answers one meeting at a
	/// time.
	fn list(
		&self,
		days: DateRange,
		page: Option<PageCursor>,
	) -> Reply<Paged<Booking>> {
		/// Few, each being another request.
		const MEETINGS: usize = 20;
		let this = self.clone();
		Box::pin(async move {
			let user = this.user().await?;
			let zone = user.zone()?;
			let (first, last) = days.to_days()?;
			let since = ZonedTime::start_of_day(first, zone.clone())?.at;
			let until =
				ZonedTime::start_of_day(last.add_days(1), zone.clone())?.at;
			let request = Request::get("scheduled_events")
				.with_param("user", &user.uri.0)
				// those after it alone, so a moment before the first
				.with_param(
					"min_start_time",
					&(since - Duration::from_secs(1)).format_iso8601(),
				)
				.with_param("max_start_time", &until.format_iso8601())
				.with_param("sort", "start_time:asc");
			let answer = this
				.read::<WirePage<WireEvent>>(
					"list meetings",
					WirePage::<WireEvent>::request(
						request,
						MEETINGS,
						page.as_ref(),
					),
				)
				.await?;
			let next = answer.next();
			let mut items = Vec::new();
			for event in answer.collection {
				if !(since..until).contains(&event.start()?) {
					continue;
				}
				for invitee in this.invitees(&event).await? {
					items.push(invitee.read(&event, &zone)?);
				}
			}
			Paged { items, next }.xok()
		})
	}

	fn get(&self, booking: BookingId) -> Reply<Option<Booking>> {
		let this = self.clone();
		Box::pin(async move {
			match this.find("get booking", &booking).await? {
				Some((event, invitee)) => {
					let zone = this.user().await?.zone()?;
					invitee.read(&event, &zone)?.xsome()
				}
				None => None,
			}
			.xok()
		})
	}

	/// A meeting is called off whole, so one held for others too is not.
	fn cancel(&self, booking: BookingId, cancellation: Cancellation) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let action = "cancel meeting";
			let Some((event, invitee)) = this.find(action, &booking).await?
			else {
				return Err(Self::failure(
					action,
					ApiFailureKind::NotFound,
					format!("there is no booking `{booking}`"),
				));
			};
			if invitee.status(Some(&event)) == BookingStatus::Canceled {
				return OK;
			}
			if event.invitees_counter.active > 1. {
				return Err(BookingError::Shared.into());
			}
			let path =
				format!("scheduled_events/{}/cancellation", event.uri.id()?);
			let request = Request::post(path)
				.with_json_body(&json!({ "reason": cancellation.reason }))?;
			match this.api.send(action, request, Resend::Safe).await {
				Ok(_) => OK,
				// sent again after a lost reply
				Err(err)
					if Self::refusal(&err).is_some_and(|refusal| {
						refusal.message.contains("already canceled")
					}) =>
				{
					OK
				}
				Err(err) => Err(err),
			}
		})
	}
}

impl CalendlyDesk {
	/// The meeting and the place at it, `None` where there is none.
	async fn find(
		&self,
		action: &'static str,
		booking: &BookingId,
	) -> Result<Option<(WireEvent, WireInvitee)>> {
		let Some((event, invitee)) = WireInvitee::split(booking) else {
			return None.xok();
		};
		let path = format!("scheduled_events/{event}");
		let place = format!("{path}/invitees/{invitee}");
		let answer: Result<_> = async {
			let event = self
				.read::<WireResource<WireEvent>>(action, Request::get(path))
				.await?;
			let invitee = self
				.read::<WireResource<WireInvitee>>(action, Request::get(place))
				.await?;
			(event.resource, invitee.resource).xok()
		}
		.await;
		match answer {
			Ok(found) => found.xsome().xok(),
			Err(err)
				if Self::refusal(&err).is_some_and(|refusal| {
					refusal.kind == ApiFailureKind::NotFound
				}) =>
			{
				None.xok()
			}
			Err(err) => Err(err),
		}
	}
}
