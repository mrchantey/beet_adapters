//! [`LettingBookings`], who comes to stay and when.
use crate::prelude::*;
use beet::prelude::*;

#[derive(Clone)]
pub(super) struct LettingBookings(pub LettingSite);

impl LettingSite {
	/// The booking and its page's row, `None` where the site says there is none.
	pub(super) async fn reservation(
		&self,
		booking: &BookingId,
	) -> Result<Option<(Booking, SiteRow)>> {
		let url = self
			.pages
			.reservation
			.path
			.url(&self.home, booking.as_str());
		let read = self
			.site
			.with_fresh_page(url, |page| self.reservation_on(page, booking))
			.await;
		match read {
			Ok(read) => read.xsome().xok(),
			Err(err) if Self::is_absent(&err) => None.xok(),
			Err(err) => Err(err),
		}
	}

	/// The booking whose page this is.
	async fn reservation_on(
		&self,
		page: Page,
		booking: &BookingId,
	) -> Result<(Booking, SiteRow)> {
		let names = &self.pages.reservation.booking;
		let mut rows = self.site.find_rows(&page, names, None).await?;
		// last, since a page may become another's as it is read
		let path = &self.pages.reservation.path;
		self.check_address(&page, path, booking.as_str()).await?;
		if rows.len() != 1 {
			return Err(self.site.changed(format!(
				"{} alone, but {}",
				names.name,
				rows.len()
			)));
		}
		let row = rows.remove(0);
		(self.booking(booking.clone(), &row, names)?, row).xok()
	}

	fn is_absent(err: &BevyError) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.kind == ApiFailureKind::NotFound)
	}

	/// What `row` says of the booking `id`, `names` being what it was read by.
	///
	/// What cannot be read is an error, since a night taken for free is sold
	/// twice.
	fn booking(
		&self,
		id: BookingId,
		row: &SiteRow,
		names: &SiteRows,
	) -> Result<Booking> {
		let page = &self.pages.reservation;
		let changed = |field: &str| {
			self.site.changed(format!("{field} of each {}", names.name))
		};
		let day = |field: &str| {
			(page.day)(row.text(field)).ok_or_else(|| changed(field))
		};
		let status = row.text("status");
		if status.is_empty() {
			return Err(changed("status"));
		}
		let (arrives, leaves) = (day("arrives")?, day("leaves")?);
		if leaves <= arrives {
			return Err(changed("leaves"));
		}
		let party =
			(page.party)(row.text("party")).ok_or_else(|| changed("party"))?;
		let until = row
			.get("until")
			.and_then(|until| (self.pages.thread.time)(until));
		let said = |field: &str| {
			row.get(field)
				.filter(|text| !text.is_empty())
				.map(SmolStr::new)
		};
		Booking {
			id,
			status: page.status(status, until),
			reserved: Reserved::Stay {
				rooms: vec![RoomStay {
					unit: UnitId::parse(&row.text("unit").replace('/', "~2F"))
						.map_err(|_| changed("unit"))?,
					nights: DateRange::days(arrives, leaves.add_days(-1))?,
				}],
				adults: party.adults,
				children: party.children,
			},
			guest: Guest {
				contact: None,
				name: said("guest"),
				email: said("email"),
				phone: said("phone"),
			},
			channel: None,
			total: row.get("total").and_then(page.total),
		}
		.xok()
	}

	/// The first night of a booking of this site's, which is of one place.
	fn first_night(booking: &Booking) -> Result<Date> {
		match &booking.reserved {
			Reserved::Stay { rooms, .. } if rooms.len() == 1 => {
				rooms[0].nights.to_days()?.0.xok()
			}
			_ => bevybail!("booking `{}` is of no one place", booking.id),
		}
	}

	/// Press what answers a request on its `page`, answering it as it then is.
	async fn answer_on(
		&self,
		page: Page,
		booking: &BookingId,
		answer: RequestAnswer,
	) -> Result<Booking> {
		const ACTION: &str = "bookings/answer";
		// any other word says nothing of whether it was taken
		let is_answered = |booking: &Booking| match answer {
			RequestAnswer::Accept => matches!(
				booking.status,
				BookingStatus::Confirmed | BookingStatus::Started
			),
			RequestAnswer::Decline => matches!(
				booking.status,
				BookingStatus::Declined | BookingStatus::Canceled
			),
		};
		let (held, _) = self.reservation_on(page.clone(), booking).await?;
		if !matches!(held.status, BookingStatus::Requested { .. }) {
			return Err(self.site.failure(
				ACTION,
				ApiFailureKind::Conflict,
				"it is no request waiting for an answer",
			));
		}
		let buttons = match answer {
			RequestAnswer::Accept => &self.pages.reservation.accept,
			RequestAnswer::Decline => &self.pages.reservation.decline,
		};
		// 1. the first is there, or nothing is done
		let mut buttons = buttons.iter();
		let first = match buttons.next() {
			Some(first) => self.site.find(&page, first).await?,
			None => bevybail!("no button answers a request"),
		};
		let path = &self.pages.reservation.path;
		self.check_address(&page, path, booking.as_str()).await?;
		// 2. pressed, and from here nothing proves it was not
		async {
			first.click().await?;
			for button in buttons {
				let button = self.site.find(&page, button).await?;
				self.check_address(&page, path, booking.as_str()).await?;
				button.click().await?;
			}
			// shown in place, else once loaded again
			let start = Instant::now();
			while start.elapsed() < page.timeout() {
				match self.reservation_on(page.clone(), booking).await {
					Ok((read, _)) if is_answered(&read) => return read.xok(),
					Ok(_) => {}
					// it may lead somewhere else once it is answered
					Err(err) if err.is::<BrowserError>() => {}
					Err(err) => return Err(err),
				}
				time_ext::sleep(poll_ext::DEFAULT_INTERVAL).await;
			}
			let url = path.url(&self.home, booking.as_str());
			page.navigate(&url.to_string()).await?;
			let (read, _) = self.reservation_on(page, booking).await?;
			match is_answered(&read) {
				true => read.xok(),
				false => bevybail!("its page does not say that it was taken"),
			}
		}
		.await
		.map_err(|err| self.site.unknown(ACTION, err))
	}
}

impl ProductProvider for LettingBookings {
	fn id(&self) -> &'static str { self.0.site.product() }
	fn describe(&self) -> String { self.0.describe() }
}

impl BookingProvider for LettingBookings {
	fn lacks(&self, ability: BookingAbility) -> Option<&'static str> {
		match ability {
			BookingAbility::Answer => None,
			BookingAbility::Reschedule => Some(
				"whether a guest must first agree to other nights has not been \
				 read",
			),
			BookingAbility::Cancel | BookingAbility::ChooseNotice => Some(
				"a cancellation may cost the host a penalty, so it is made on \
				 the site by whoever reads what it says",
			),
			BookingAbility::KnownGuests => {
				Some("a guest books for themself, so none is booked for")
			}
			BookingAbility::RefuseClashes => Some(
				"nothing is booked here, and nights sold elsewhere are taken by \
				 a calendar's feed",
			),
			BookingAbility::Keyed => {
				Some("a press of the button answers, whatever was asked before")
			}
			BookingAbility::CloseNights => Some(
				"nights are closed by a calendar's feed, and the site's own \
				 calendar page has not been read",
			),
		}
	}

	/// Every booking there is a page at a time, each page's of `days`, there
	/// being no address that asks for those alone.
	fn list(
		&self,
		days: DateRange,
		page: Option<PageCursor>,
	) -> Reply<Paged<Booking>> {
		let this = self.0.clone();
		Box::pin(async move {
			let (first, last) = days.to_days()?;
			let pages = &this.pages;
			let path = &pages.reservation.path;
			let list = SiteList {
				rows: pages.reservations.bookings.clone(),
				keys: LettingSite::keys(path),
				none: pages.reservations.none.clone().xsome(),
				more: pages.reservations.more.clone(),
				from_end: false,
			};
			let after = page.as_ref().map(PageCursor::as_str);
			let url = pages.reservations.path.url(&this.home, "");
			let work = async |page: Page| {
				this.site.rows_past(&page, &list, after).await
			};
			let rows = match after {
				Some(_) => this.site.with_page(url, work).await,
				None => this.site.with_fresh_page(url, work).await,
			}?;
			let rows = this.identified(rows, path, &list.rows)?;
			let next = rows.last().map(|(id, _)| PageCursor::new(id.clone()));
			let mut items = Vec::new();
			for (id, row) in &rows {
				let booking =
					this.booking(BookingId::parse(id)?, row, &list.rows)?;
				let night = LettingSite::first_night(&booking)?;
				if (first..=last).contains(&night) {
					items.push(booking);
				}
			}
			Paged { items, next }.xok()
		})
	}

	fn get(&self, booking: BookingId) -> Reply<Option<Booking>> {
		let this = self.0.clone();
		Box::pin(async move {
			let read = this.reservation(&booking).await?;
			read.map(|(booking, _)| booking).xok()
		})
	}

	fn answer(
		&self,
		booking: BookingId,
		answer: RequestAnswer,
	) -> Reply<Booking> {
		let this = self.0.clone();
		Box::pin(async move {
			let url = this
				.pages
				.reservation
				.path
				.url(&this.home, booking.as_str());
			this.site
				.with_fresh_page(url, |page| {
					this.answer_on(page, &booking, answer)
				})
				.await
		})
	}
}
