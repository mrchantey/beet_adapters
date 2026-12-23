//! The suite of [`Bookings`].
use super::*;
use crate::prelude::*;
use beet::prelude::*;
use std::sync::Arc;

/// What a mock holds for the suite of [`Bookings`].
#[derive(Clone)]
pub struct BookingsMockIds {
	/// The days listed, with bookings on both the first and the last.
	pub days: DateRange,
	/// Every booking starting within `days`, over at least three pages, those
	/// below among them.
	pub bookings: Vec<BookingId>,
	/// One that starts the day after `days`.
	pub outside: BookingId,
	/// One of `bookings` that is canceled, `None` where the product lists none.
	pub canceled: Option<BookingId>,
	/// Four confirmed bookings made directly, or more, each moved or canceled
	/// by the suite.
	pub open: Vec<BookingId>,
	/// The guest of the first of `open`, with every detail the product stores.
	pub guest: Guest,
	/// One made on a channel, `None` where the product takes none from any.
	pub channel: Option<BookingId>,
	/// Two waiting for an answer, none where the product lacks
	/// [`BookingAbility::Answer`].
	pub requests: Vec<BookingId>,
	/// Another time the first of `open` fits, as long as its own.
	pub free: EventSpan,
	/// The id of no booking, in the vendor's shape.
	pub missing: BookingId,
	/// How often the mock has told the guest of a booking, which no method
	/// answers.
	pub told: Arc<dyn Fn(&BookingId) -> usize + Send + Sync>,
}

impl ContractSuite for Bookings {
	type MockIds = BookingsMockIds;

	fn run(handle: Self, mock: MockTransport, ids: Self::MockIds) -> Reply {
		Box::pin(async move {
			let suite = BookingsSuite {
				checks: ContractChecks::new(&mock),
				handle,
				ids,
			};
			suite.listings().await?;
			suite.reads().await?;
			suite.answers().await?;
			suite.channels().await?;
			suite.reschedules().await?;
			suite.cancels().await?;
			suite.checks.hides_credential(&suite.handle)
		})
	}
}

struct BookingsSuite {
	checks: ContractChecks,
	handle: Bookings,
	ids: BookingsMockIds,
}

impl BookingsSuite {
	/// Every booking is listed once by the day it starts, one canceled among
	/// them, and as it then reads.
	async fn listings(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
		} = self;
		// 1. all of them, and no other
		let all = checks
			.pages("list", |page| handle.list(ids.days, page))
			.await?;
		let is_whole = all.len() == ids.bookings.len()
			&& ids
				.bookings
				.iter()
				.all(|id| all.iter().any(|listed| listed.id == *id));
		if !is_whole {
			bevybail!(
				"`list` listed {} of the {} bookings its mock holds within \
				 `days`, or others",
				all.len(),
				ids.bookings.len()
			);
		}
		// 2. a day alone, the last of a range being within it
		let (first, last) = ids.days.to_days()?;
		for day in [first, last] {
			let alone = DateRange::days(day, day)?;
			let on_day = checks
				.listing("list", |page| handle.list(alone, page))
				.await?;
			let mut starts = Vec::new();
			for booking in &on_day {
				starts.push(Self::start(booking)?);
			}
			self.expect(
				"list",
				"bookings of one day",
				!starts.is_empty() && starts.iter().all(|start| *start == day),
			)?;
		}
		// 3. each as it reads by itself
		for id in ids.open.iter().chain(&ids.channel).chain(&ids.requests) {
			let read = self.booking(id).await?;
			let is_same = all.iter().any(|listed| {
				listed.id == read.id
					&& listed.status == read.status
					&& listed.reserved == read.reserved
					&& listed.channel == read.channel
			});
			self.expect("list", "booking as it then reads", is_same)?;
		}
		// 4. one canceled, and one that starts the day after
		if let Some(canceled) = &ids.canceled {
			let status = self.booking(canceled).await?.status;
			let is_canceled = status == BookingStatus::Canceled;
			self.expect("get", "canceled status", is_canceled)?;
		}
		let outside = self.booking(&ids.outside).await?;
		let is_next = Self::start(&outside)? == last.add_days(1);
		self.expect("get", "booking of the day after", is_next)
	}

	/// Each read, met by every way a vendor refuses one.
	async fn reads(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
		} = self;
		let booking = self.first()?;
		let get = || handle.get(booking.clone());
		checks.read("list", || handle.list(ids.days, None)).await?;
		checks.read("get", get).await?;
		checks.missing("get", get).await?;
		// one the vendor has truly never heard of
		let missing = handle.get(ids.missing.clone()).await;
		let is_missing = checks.ok("get", missing)?.is_none();
		self.expect("get", "`None` for a missing one", is_missing)?;
		// whom it is for, and that it stands
		let read = self.booking(&booking).await?;
		self.expect("get", "guest", read.guest == ids.guest)?;
		let is_open = read.status == BookingStatus::Confirmed;
		self.expect("get", "confirmed status", is_open)?;
		self.expect("get", "channel, it having none", read.channel.is_none())
	}

	/// A request is accepted or declined, and is then what the answer says.
	async fn answers(&self) -> Result {
		const ANSWERS: [RequestAnswer; 2] =
			[RequestAnswer::Accept, RequestAnswer::Decline];
		let Self {
			checks,
			handle,
			ids,
		} = self;
		if !handle.supports(BookingAbility::Answer) {
			for answer in ANSWERS {
				let refused = handle.answer(self.first()?, answer);
				checks.ability("answer", false, refused).await?;
			}
			return OK;
		}
		if ids.requests.len() < 2 {
			bevybail!("give the mock of a product with `Answer` two requests");
		}
		for (request, answer) in ids.requests.iter().zip(ANSWERS) {
			let status = self.booking(request).await?.status;
			self.expect(
				"get",
				"request as one",
				matches!(status, BookingStatus::Requested { .. }),
			)?;
			let said = handle.answer(request.clone(), answer).await;
			let said = checks.ok("answer", said)?;
			let read = self.booking(&said.id).await?;
			self.expect("answer", "booking as it then reads", read == said)?;
			let is_taken = match answer {
				RequestAnswer::Accept => {
					said.status == BookingStatus::Confirmed
				}
				RequestAnswer::Decline => !said.status.holds_space(),
			};
			self.expect("answer", "status", is_taken)?;
		}
		OK
	}

	/// What was sold on a channel is changed there alone, and says where.
	async fn channels(&self) -> Result {
		let Self { handle, ids, .. } = self;
		let Some(id) = &ids.channel else {
			return OK;
		};
		let held = self.booking(id).await?;
		let Some(channel) = held.channel.clone() else {
			bevybail!("`get` did not give the channel a booking was made on");
		};
		let mut answers = Vec::new();
		if handle.supports(BookingAbility::Cancel) {
			let cancellation = Self::cancellation(None);
			let answer = handle.cancel(id.clone(), cancellation).await;
			answers.push(("cancel", answer));
		}
		if handle.supports(BookingAbility::Reschedule) {
			let answer = handle.reschedule(id.clone(), ids.free.clone()).await;
			answers.push(("reschedule", answer.map(|_| ())));
		}
		for (what, answer) in answers {
			let is_named = answer.is_err_and(|err| {
				err.downcast_ref::<BookingError>()
					== Some(&BookingError::MadeElsewhere {
						channel: channel.clone(),
					})
			});
			self.expect(what, "refusal, naming the channel", is_named)?;
		}
		let is_kept = self.booking(id).await? == held;
		self.expect("cancel", "refusal before changing anything", is_kept)
	}

	/// A booking moves to another time, and nothing else of it does.
	async fn reschedules(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
		} = self;
		let id = self.first()?;
		let held = self.booking(&id).await?;
		let moved = handle.reschedule(id, ids.free.clone());
		let is_supported = handle.supports(BookingAbility::Reschedule);
		let Some(moved) =
			checks.ability("reschedule", is_supported, moved).await?
		else {
			return OK;
		};
		let read = self.booking(&moved.id).await?;
		self.expect("reschedule", "booking as it then reads", read == moved)?;
		let expected = Self::moved(held.reserved, &ids.free)?;
		self.expect(
			"reschedule",
			"new time, all else kept",
			moved.reserved == expected && moved.guest == held.guest,
		)?;
		self.expect("reschedule", "status, kept", moved.status == held.status)
	}

	/// A booking is canceled, its guest told as chosen.
	async fn cancels(&self) -> Result {
		const NOTICES: [Option<Notice>; 3] =
			[None, Some(Notice::Silent), Some(Notice::Send)];
		let Self {
			checks,
			handle,
			ids,
		} = self;
		// the first was moved, and may have a new id
		let [_, open @ ..] = ids.open.as_slice() else {
			bevybail!("give the mock four open bookings");
		};
		if open.len() < NOTICES.len() {
			bevybail!("give the mock four open bookings");
		}
		let can_cancel = handle.supports(BookingAbility::Cancel);
		let can_choose = handle.supports(BookingAbility::ChooseNotice);
		for (id, notice) in open.iter().zip(NOTICES) {
			let is_supported = can_cancel && (notice.is_none() || can_choose);
			let told = (ids.told)(id);
			let answer = handle.cancel(id.clone(), Self::cancellation(notice));
			let answer = checks.ability("cancel", is_supported, answer).await?;
			// 1. it is off, or stands where it was refused
			let read = handle.get(id.clone()).await;
			let holds_space = checks
				.ok("get", read)?
				.is_some_and(|read| read.status.holds_space());
			let is_right = holds_space == answer.is_none();
			self.expect("cancel", "outcome", is_right)?;
			// 2. and the guest knows, where that was chosen
			let told = (ids.told)(id) - told;
			let is_told = match (answer, notice) {
				(Some(()), Some(Notice::Send)) => told == 1,
				(Some(()), None) => true,
				_ => told == 0,
			};
			self.expect("cancel", "notice, as chosen", is_told)?;
		}
		OK
	}

	// ---- what the checks are made of ----

	fn cancellation(notice: Option<Notice>) -> Cancellation {
		Cancellation {
			reason: "Conformance".into(),
			notice,
		}
	}

	/// The day a booking starts, where it is held.
	fn start(booking: &Booking) -> Result<Date> {
		match &booking.reserved {
			Reserved::Appointment { span, .. } => span.start.date(),
			Reserved::Stay { rooms, .. } => {
				let mut first = None::<Date>;
				for room in rooms {
					let (start, _) = room.nights.to_days()?;
					first = Some(first.map_or(start, |held| held.min(start)));
				}
				first.ok_or_else(|| {
					bevyhow!("booking `{}` is of no room", booking.id)
				})
			}
		}
	}

	/// What is reserved, at another time.
	fn moved(reserved: Reserved, to: &EventSpan) -> Result<Reserved> {
		match (reserved, to) {
			(
				Reserved::Appointment { service, with, .. },
				EventSpan::Times(span),
			) => Reserved::Appointment {
				service,
				span: span.clone(),
				with,
			},
			(
				Reserved::Stay {
					rooms,
					adults,
					children,
				},
				EventSpan::Days(nights),
			) => Reserved::Stay {
				rooms: rooms
					.into_iter()
					.map(|room| RoomStay {
						nights: *nights,
						..room
					})
					.collect(),
				adults,
				children,
			},
			_ => bevybail!(
				"give the mock a `free` span of days for a stay, and of times \
				 for an appointment"
			),
		}
		.xok()
	}

	/// The open booking that is read and moved.
	fn first(&self) -> Result<BookingId> {
		self.ids
			.open
			.first()
			.cloned()
			.ok_or_else(|| bevyhow!("give the mock four open bookings"))
	}

	/// The booking as it reads now, which must be there.
	async fn booking(&self, id: &BookingId) -> Result<Booking> {
		let read = self.handle.get(id.clone()).await;
		match self.checks.ok("get", read)? {
			Some(read) => read.xok(),
			None => bevybail!("`get` finds no booking `{id}`"),
		}
	}

	fn expect(&self, what: &str, field: &str, holds: bool) -> Result {
		match holds {
			true => OK,
			false => bevybail!("`{what}` did not give its {field}"),
		}
	}
}

#[cfg(test)]
mod test {
	use super::super::stays_suite::test::*;
	use super::*;

	async fn run(flaw: InnFlaw) -> Result {
		let mock = InnMock::default();
		let ids = mock.booking_ids();
		mock.transport()
			.run(&InnMock::scene(flaw), move |scene| async move {
				let bookings = scene.handle::<Bookings>().await?;
				Bookings::run(bookings, scene.mock.clone(), ids).await
			})
			.await
	}

	async fn found(flaw: InnFlaw) -> String {
		run(flaw).await.unwrap_err().to_string()
	}

	/// An inn that answers requests, and tells a guest when asked to.
	#[beet::test(timeout_ms = 30_000)]
	async fn conforms() { run(InnFlaw::Absent).await.unwrap(); }

	/// Bookings of other days are not those asked for.
	#[beet::test(timeout_ms = 30_000)]
	async fn finds_a_filter_forgotten() {
		found(InnFlaw::ForgetsFilters)
			.await
			.xpect_contains("within `days`");
	}

	/// A channel never hears of what is canceled behind it.
	#[beet::test(timeout_ms = 30_000)]
	async fn finds_a_channel_passed_over() {
		found(InnFlaw::ForgetsChannels)
			.await
			.xpect_contains("naming the channel");
	}

	/// A notice asked for and not honored is said.
	#[beet::test(timeout_ms = 30_000)]
	async fn finds_a_notice_dropped() {
		found(InnFlaw::DropsNotice)
			.await
			.xpect_contains("notice, as chosen");
	}

	/// A last night taken for the day of leaving is a night lost.
	#[beet::test(timeout_ms = 30_000)]
	async fn finds_a_night_lost() {
		found(InnFlaw::LosesLastNight)
			.await
			.xpect_contains("new time");
	}
}
