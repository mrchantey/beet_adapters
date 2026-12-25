//! [`LettingMock`], an invented letting site worked in a real browser.
use super::*;
use crate::prelude::*;
use beet::prelude::*;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

/// An invented letting site, its pages made of the very names its adapter knows
/// it by, so that a name read again changes the adapter's one file and no test.
///
/// **It proves the adapter's own half and nothing of the site**: a name that
/// finds nothing there finds what was written here.
///
/// Every page is asked for through its [`MockTransport`], so each suite's
/// faults are met by a real browser. Beside them it does what a site may: shows
/// a few rows at a time, sends a message on enter alone, shows one unsent
/// before it is sent, will not send some and alters others.
///
/// ```ignore
/// let mock = LettingMock::new(names(), |app| {
/// 	app.add_plugins(AirbnbPlugin);
/// });
/// let transport = mock.transport();
/// let scene = format!("<Airbnb site=\"{}\" ../>", mock.serve(&transport).await);
/// ```
#[derive(Clone)]
pub struct LettingMock {
	pages: Arc<LettingPages>,
	install: fn(&mut App),
	state: Arc<Mutex<LettingState>>,
}

#[derive(Default)]
struct LettingState {
	/// The last written in first.
	threads: Vec<MockThread>,
	bookings: Vec<MockBooking>,
	/// How many messages there have been.
	messages: i64,
	/// What somebody was writing in every thread, and never sent.
	draft: String,
	/// A thread that leads to another, and which.
	moved: Option<(SmolStr, SmolStr)>,
	/// A page that shows another's in its place without being loaded again.
	drift: Option<(MockMoment, SmolStr, SmolStr)>,
	/// A thread whose messages do not say who wrote them.
	unsigned: Option<SmolStr>,
	/// A thread that shows nothing the next time it is opened.
	blank: Option<SmolStr>,
	/// Whether a box sends whichever way a line is begun.
	is_eager: bool,
	/// Whether a thread is loaded again once a message is sent.
	reloads: bool,
	/// Whether it asks for a sign in wherever its user goes.
	is_signed_out: bool,
	/// Whether an answered request shows it without being loaded again.
	shows_answers: bool,
}

/// What a page is in the middle of as it shows another's in its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MockMoment {
	/// Its rows are still to come, and come as the other's.
	Loading,
	/// Something was typed in it.
	Typing,
	/// The first button of an answer was pressed.
	Answering,
}

struct MockThread {
	id: SmolStr,
	guest: SmolStr,
	messages: Vec<MockMessage>,
}

#[derive(Clone)]
struct MockMessage {
	id: i64,
	by: MockSide,
	text: String,
	file: Option<SmolStr>,
	sent: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MockSide {
	Guest,
	Host,
	/// Nobody, ie a booking confirmed.
	Site,
}

struct MockBooking {
	id: SmolStr,
	status: LettingStatus,
	guest: SmolStr,
	arrives: Date,
	nights: i64,
	thread: SmolStr,
}

impl LettingMock {
	/// How many threads, bookings and messages are shown at once.
	const THREADS: usize = 2;
	const BOOKINGS: usize = 3;
	const MESSAGES: usize = 3;
	const PICTURE: &'static [u8] = b"\x89PNG\r\n\x1a\nthe back door";
	/// A header on what a page asks by itself.
	const LIVE: &'static str = "x-mock-live";

	/// The guests of an invented house, on a site whose pages are `pages`, for
	/// the plugin `install` adds.
	pub fn new(pages: LettingPages, install: fn(&mut App)) -> Self {
		let mut state = LettingState::default();
		// 1. a thread of three pages, one of them nothing anybody said
		let long = [
			(MockSide::Guest, "Is there a kettle?"),
			(MockSide::Guest, "And a cot?"),
			(MockSide::Guest, "We come by *train*."),
			(MockSide::Site, "Booking confirmed"),
			(MockSide::Site, "Guests may write a review"),
			(MockSide::Site, "Payout sent"),
			(MockSide::Guest, "Which door is it?"),
			(MockSide::Guest, "This one?"),
			(MockSide::Guest, "See you then"),
		];
		state.thread("t-7", "Oskar Lind", &[(MockSide::Guest, "All the best")]);
		state.thread("t-8", "Runa Dahl", &[(MockSide::Host, "Safe travels")]);
		state
			.thread("t-9", "Ines Pardo", &[(MockSide::Guest, "We lost a hat")]);
		state.thread("t-4", "Tomas Vik", &[
			(MockSide::Guest, "Is it free in May?"),
			(MockSide::Host, "It is"),
		]);
		state.thread("t-1", "Mira Holt", &long);
		state.threads[0].messages[7].file = Some("door.png".into());
		// 2. ten days of bookings, and one the day after
		for (id, status, guest, day, nights, thread) in [
			("HB01", LettingStatus::Confirmed, "Mira Holt", 1, 3, "t-1"),
			("HB02", LettingStatus::Confirmed, "Tomas Vik", 2, 1, "t-4"),
			("HB03", LettingStatus::Canceled, "Ines Pardo", 3, 2, "t-9"),
			("HB04", LettingStatus::Confirmed, "Ines Pardo", 4, 2, "t-9"),
			("HB05", LettingStatus::Requested, "Tomas Vik", 6, 2, "t-4"),
			("HB06", LettingStatus::Requested, "Ines Pardo", 8, 1, "t-9"),
			("HB07", LettingStatus::Confirmed, "Mira Holt", 10, 5, "t-1"),
			("HB08", LettingStatus::Confirmed, "Tomas Vik", 11, 1, "t-4"),
			// 3. of other months, wherever each stands and with less said of it
			("HB09", LettingStatus::Declined, "Oskar Lind", 60, 2, ""),
			("HB10", LettingStatus::Started, "Runa Dahl", -60, 2, ""),
			("HB11", LettingStatus::Finished, "Oskar Lind", -90, 2, ""),
		] {
			state.bookings.push(MockBooking {
				id: id.into(),
				status,
				guest: guest.into(),
				arrives: Self::first_day().add_days(day - 1),
				nights,
				thread: thread.into(),
			});
		}
		state.shows_answers = true;
		Self {
			pages: Arc::new(pages),
			install,
			state: Arc::new(Mutex::new(state)),
		}
	}

	/// A transport over it, which a suite asks for its faults.
	pub fn transport(&self) -> MockTransport {
		MockTransport::new(self.clone())
	}

	/// Serve it, answering its address: what a tag names as its site.
	pub async fn serve(&self, transport: &MockTransport) -> String {
		let transport = transport.clone();
		HttpServer::spawn_test(exchange_ext::handler_async(
			move |request: Request| {
				let transport = transport.clone();
				async move {
					let is_unasked = request.path_string().contains("favicon")
						|| request.headers.first_raw(Self::LIVE).is_some();
					let answer = match is_unasked {
						true => transport.answer_unasked(request).await,
						false => transport.transport()(request).await,
					};
					answer.unwrap_or_else(|_| {
						Response::from_status(StatusCode::INTERNAL_SERVER_ERROR)
					})
				}
			},
		))
		.await
	}

	/// Send its user to its sign in page from now on, or let them back.
	pub fn sign_out(&self, is_signed_out: bool) {
		self.state().is_signed_out = is_signed_out;
	}

	/// Somebody began to write `text`, which the site keeps.
	pub fn leave_draft(&self, text: &str) { self.state().draft = text.into(); }

	/// Lead whoever opens the thread `from` to the thread `to`.
	pub fn move_thread(&self, from: &str, to: &str) {
		self.state().moved = Some((from.into(), to.into()));
	}

	/// Have the page of the thread or booking `from` become that of `to` once it
	/// is at `moment`, by a script alone.
	pub fn drift(&self, moment: MockMoment, from: &str, to: &str) {
		self.state().drift = Some((moment, from.into(), to.into()));
	}

	/// Where and when the page of `id` becomes another's.
	fn drift_of(&self, id: &str) -> Option<(MockMoment, SmolStr)> {
		self.state()
			.drift
			.as_ref()
			.filter(|(_, from, _)| from == id)
			.map(|(moment, _, to)| (*moment, to.clone()))
	}

	fn drift_held(
		moment: MockMoment,
		path: &SitePath,
		to: &str,
		rows: &str,
	) -> serde_json::Value {
		serde_json::json!({
			"moment": format!("{moment:?}"),
			"url": path.url(&Url::ROOT, to).to_string(),
			"rows": rows,
		})
	}

	/// Leave out who wrote each message of the thread `id`.
	pub fn unsign(&self, id: &str) { self.state().unsigned = Some(id.into()); }

	/// Show nothing of the thread `id` the next time it is opened.
	pub fn blank(&self, id: &str) { self.state().blank = Some(id.into()); }

	/// Send what a box holds as a line of it is begun, showing nothing of it for
	/// a while, or no longer.
	pub fn send_eagerly(&self, is_eager: bool) {
		self.state().is_eager = is_eager;
	}

	/// Load a thread again whenever a message is sent in it.
	pub fn reload_once_sent(&self) { self.state().reloads = true; }

	/// Show no answer to a request until its page is loaded again.
	pub fn hide_answers(&self) { self.state().shows_answers = false; }

	/// A guest writes in the thread `id`.
	pub fn arrives(&self, id: &str, text: &str) {
		self.say(id, MockSide::Guest, text);
	}

	/// The host writes in the thread `id` from somewhere else, ie a phone.
	pub fn host_writes(&self, id: &str, text: &str) {
		self.say(id, MockSide::Host, text);
	}

	/// How often `text` was sent to the thread `id`.
	pub fn count(&self, id: &str, text: &str) -> usize {
		self.state()
			.threads
			.iter()
			.filter(|thread| thread.id == id)
			.flat_map(|thread| &thread.messages)
			.filter(|message| message.text == text)
			.count()
	}

	/// What it holds for the suite of [`VendorThreads`].
	pub fn thread_ids(&self, product: &str) -> VendorThreadMockIds {
		let state = self.state();
		let id = |id: &str| VendorThreadId::from_parts(&[id]).unwrap();
		let posts = state.threads[0]
			.messages
			.iter()
			.filter(|message| message.by != MockSide::Site)
			.map(|message| {
				VendorPostId::parse(&message.id.to_string()).unwrap()
			})
			.collect::<Vec<_>>();
		VendorThreadMockIds {
			thread: id(&state.threads[0].id),
			file: Some((posts[4].clone(), Self::PICTURE.to_vec())),
			posts,
			threads: state.threads.iter().map(|held| id(&held.id)).collect(),
			actors: Vec::new(),
			person: VendorActor::id(product, "somebody").unwrap(),
		}
	}

	/// What it holds for the suite of [`Bookings`].
	pub fn booking_ids(&self) -> BookingsMockIds {
		let id = |id: &str| BookingId::parse(id).unwrap();
		let first = Self::first_day();
		BookingsMockIds {
			days: DateRange::days(first, first.add_days(9)).unwrap(),
			bookings: self.state().bookings[..7]
				.iter()
				.map(|booking| id(&booking.id))
				.collect(),
			outside: id("HB08"),
			canceled: id("HB03").xsome(),
			open: vec![id("HB01"), id("HB02"), id("HB04"), id("HB07")],
			guest: Guest {
				contact: None,
				name: Some("Mira Holt".into()),
				email: None,
				phone: Some("+61 2 5550 0101".into()),
			},
			channel: None,
			requests: vec![id("HB05"), id("HB06")],
			free: EventSpan::Days(
				DateRange::days(first.add_days(20), first.add_days(22))
					.unwrap(),
			),
			missing: id("HB99"),
			told: Arc::new(|_| 0),
		}
	}

	/// A time as it is shown, to the minute.
	fn time(time: Timestamp) -> String {
		time.format_iso8601_mins().replace('Z', ":00Z")
	}

	/// The first day any booking of it begins.
	fn first_day() -> Date { Date::from_civil(2027, 3, 1).unwrap() }

	fn say(&self, id: &str, by: MockSide, text: &str) -> MockMessage {
		let mut state = self.state();
		let message = state.message(by, text);
		let index = state
			.threads
			.iter()
			.position(|thread| thread.id == id)
			.unwrap();
		let mut thread = state.threads.remove(index);
		thread.messages.push(message.clone());
		state.threads.insert(0, thread);
		message
	}

	fn state(&self) -> MutexGuard<'_, LettingState> {
		self.state.lock().unwrap_or_else(PoisonError::into_inner)
	}

	// ---- its pages ----

	/// The inbox's first `count` rows, or those past them.
	fn inbox_rows(&self, skip: usize) -> String {
		let state = self.state();
		state
			.threads
			.iter()
			.skip(skip)
			.take(Self::THREADS)
			.map(|thread| {
				let link = self.pages.thread.path.url(&Url::ROOT, &thread.id);
				let last = thread.messages.last().unwrap();
				MockHtml::row(&self.pages.inbox.threads, &[
					("link", &link.to_string()),
					("guest", &thread.guest),
					("preview", &last.text),
					("time", &Self::time(last.sent)),
				])
			})
			.collect()
	}

	/// The messages of a thread before its last `skip`.
	fn thread_rows(&self, id: &str, skip: usize) -> (String, bool) {
		let state = self.state();
		let thread =
			state.threads.iter().find(|thread| thread.id == id).unwrap();
		let end = thread.messages.len().saturating_sub(skip);
		let start = end.saturating_sub(Self::MESSAGES);
		let rows = thread.messages[start..end]
			.iter()
			.map(|message| {
				let is_signed = state.unsigned.as_deref() != Some(id);
				let guest = is_signed.then_some(thread.guest.as_str());
				self.message_row(guest, message)
			})
			.collect();
		(rows, start > 0)
	}

	fn message_row(
		&self,
		guest: Option<&str>,
		message: &MockMessage,
	) -> String {
		let (id, time) = (message.id.to_string(), Self::time(message.sent));
		let mut held = vec![
			("id", id.as_str()),
			("time", time.as_str()),
			("text", message.text.as_str()),
		];
		match message.by {
			MockSide::Guest => {
				held.push(("received", ""));
				held.extend(guest.map(|guest| ("author", guest)));
			}
			MockSide::Host => {
				held.extend([("author", "You"), ("sent", "")]);
			}
			MockSide::Site => held.push(("notice", "")),
		}
		let file = message.file.as_ref().map(|file| format!("/photo/{file}"));
		if let Some(file) = &file {
			held.push(("file", file));
		}
		MockHtml::row(&self.pages.thread.messages, &held)
	}

	fn booking_row(&self, booking: &MockBooking, is_page: bool) -> String {
		let page = &self.pages.reservation;
		let day = |date: Date| {
			let (year, month, day) = date.civil();
			let month = Date::month_name(month).unwrap();
			format!("{day} {} {year}", &month[..3])
		};
		let link = page.path.url(&Url::ROOT, &booking.id).to_string();
		let thread = self.pages.thread.path.url(&Url::ROOT, &booking.thread);
		let thread = thread.to_string();
		let (arrives, leaves) = (
			day(booking.arrives),
			day(booking.arrives.add_days(booking.nights)),
		);
		let status = page
			.statuses
			.iter()
			.find(|(_, status)| *status == booking.status)
			.unwrap()
			.0;
		let held = [
			("status", status),
			("guest", &booking.guest),
			("party", "2 adults, 1 child"),
			("arrives", &arrives),
			("leaves", &leaves),
			("unit", "boathouse"),
			("link", &link),
			("phone", "+61 2 5550 0101"),
			("total", "Total (AUD) $640.00"),
			("thread", &thread),
		];
		// what is optional is not said of every one
		let held = match booking.thread.is_empty() {
			true => &held[..7],
			false => &held[..],
		};
		match is_page {
			true => MockHtml::row(&page.booking, held),
			false => MockHtml::row(&self.pages.reservations.bookings, held),
		}
	}

	/// A whole page holding `body`, its script told what it is.
	fn page(&self, body: String, held: serde_json::Value) -> Response {
		let names = serde_json::json!({
			"composer": MockHtml::selector(&self.pages.thread.composer),
			"send": MockHtml::selector(&self.pages.thread.send),
		});
		let style = "[data-mock-list]{height:120px;overflow:auto}\
			[data-mock-list]>*{display:block;height:80px}\
			textarea,[contenteditable]{display:block;min-height:40px;width:300px}\
			a,button{display:inline-block;min-width:20px;min-height:20px}";
		let script = include_str!("letting_mock.js");
		Response::ok_body(
			format!(
				"<!DOCTYPE html><meta charset=utf-8><title>Lets</title>\
				 <style>{style}</style><body>{body}\
				 <script>{script}({names}, {held})</script></body>"
			),
			MediaType::Html,
		)
	}

	fn absent(&self) -> Response {
		let page = MockHtml::named(&self.pages.absent, "There is nothing here");
		Response::from_status(StatusCode::NOT_FOUND)
			.with_header("content-type", "text/html")
			.with_body(format!("<!DOCTYPE html><body>{page}</body>"))
	}

	fn json(status: StatusCode, body: serde_json::Value) -> Result<Response> {
		let mut response = Response::with_json(&body)?;
		response.parts.status = status;
		response.xok()
	}

	fn count_of(parts: &RequestParts) -> Option<usize> {
		parts.get_param("mock-count")?.parse().ok()
	}

	fn inbox(&self, parts: &RequestParts) -> Result<Response> {
		let is_further =
			|skip: usize| self.state().threads.len() > skip + Self::THREADS;
		if parts.headers.first_raw(Self::LIVE).is_some() {
			return Response::ok_body(self.inbox_rows(0), MediaType::Html)
				.xok();
		}
		if let Some(skip) = Self::count_of(parts) {
			return Self::json(
				StatusCode::OK,
				serde_json::json!({
					"rows": self.inbox_rows(skip),
					"further": is_further(skip),
				}),
			);
		}
		let rows = self.inbox_rows(0);
		self.page(
			format!("<div data-mock-list>{rows}</div>"),
			serde_json::json!({ "further": is_further(0), "isLive": true }),
		)
		.xok()
	}

	fn thread(
		&self,
		id: &str,
		parts: &RequestParts,
		text: &str,
	) -> Result<Response> {
		let Some(guest) = self
			.state()
			.threads
			.iter()
			.find(|thread| thread.id == id)
			.map(|thread| thread.guest.clone())
		else {
			return self.absent().xok();
		};
		if let Some((from, to)) = &self.state().moved
			&& from == id
		{
			let to = self.pages.thread.path.url(&Url::ROOT, to).to_string();
			return Response::from_status(StatusCode::FOUND)
				.with_header("location", &to)
				.xok();
		}
		let names = &self.pages.thread;
		if *parts.method() == HttpMethod::Post {
			// no contact details, as these sites have it
			if text.contains('@') {
				return Self::json(
					StatusCode::UNPROCESSABLE_CONTENT,
					serde_json::json!({
						"refusal": MockHtml::named(&names.refusal, "Not sent"),
					}),
				);
			}
			let kept = text.replace("0400 000 000", "(hidden)");
			let message = self.say(id, MockSide::Host, &kept);
			// it says so where it left a part out, though it sent the rest
			let refusal = match kept == text {
				true => default(),
				false => MockHtml::named(&names.refusal, "A part was left out"),
			};
			return Self::json(
				StatusCode::OK,
				serde_json::json!({
					"row": self.message_row(Some(&guest), &message),
					"refusal": refusal,
				}),
			);
		}
		if let Some(skip) = Self::count_of(parts) {
			let (rows, further) = self.thread_rows(id, skip);
			return Self::json(
				StatusCode::OK,
				serde_json::json!({ "rows": rows, "further": further }),
			);
		}
		let (rows, further) = self.thread_rows(id, 0);
		let is_blank = self.state().blank.take_if(|blank| blank == id);
		let rows = is_blank.map_or(rows, |_| default());
		let drift = self.drift_of(id).map(|(moment, to)| {
			let (rows, _) = self.thread_rows(&to, 0);
			(moment, Self::drift_held(moment, &names.path, &to, &rows))
		});
		let rows = match &drift {
			Some((MockMoment::Loading, _)) => default(),
			_ => rows,
		};
		let unsent = MockHtml::row(&names.messages, &[
			("author", "You"),
			("sent", ""),
			("unsent", ""),
			("time", &Self::time(Timestamp::now())),
			("text", "MOCK_TEXT"),
		]);
		let selector = MockHtml::selector(&names.composer);
		let draft = MockHtml::escape(&self.state().draft);
		let (is_eager, reloads) = {
			let state = self.state();
			(state.is_eager, state.reloads)
		};
		let composer = match selector.contains("textarea") {
			true => MockHtml::element(selector, &[], &draft),
			false => MockHtml::element(
				selector,
				&[("contenteditable", "true")],
				&draft,
			),
		};
		let send = MockHtml::named(&names.send, "Send");
		self.page(
			format!(
				"<div data-mock-list>{rows}</div>{composer}{send}\
				 <div data-mock-refusal></div><textarea data-mock-note></textarea>"
			),
			serde_json::json!({
				"further": further,
				"fromEnd": true,
				"unsent": unsent,
				"isEager": is_eager,
				"reloads": reloads,
				"drift": drift.map(|(_, held)| held),
			}),
		)
		.xok()
	}

	/// A page of the bookings, the next a page of its own.
	fn reservations(&self, parts: &RequestParts) -> Result<Response> {
		let count = parts
			.get_param("mock-page")
			.and_then(|page| page.parse::<usize>().ok())
			.unwrap_or(0);
		let page = &self.pages.reservations;
		let state = self.state();
		let rows = state
			.bookings
			.iter()
			.skip(count * Self::BOOKINGS)
			.take(Self::BOOKINGS)
			.map(|booking| self.booking_row(booking, false))
			.collect::<String>();
		let is_last = state.bookings.len() <= (count + 1) * Self::BOOKINGS;
		// disabled until a moment after its rows show
		let (last, next) = match &page.more {
			SiteMore::Press { next, last } => (
				MockHtml::named(last, "Next"),
				(!is_last).then(|| {
					format!(
						"<div onclick=\"location.search='mock-page={}'\">{}</div>",
						count + 1,
						MockHtml::named(next, "Next")
					)
				}),
			),
			SiteMore::Scroll => default(),
		};
		// a row of a table is dropped anywhere else
		let rows = match page.bookings.selectors[0].starts_with("tr") {
			true => format!("<table><tbody>{rows}</tbody></table>"),
			false => rows,
		};
		self.page(
			format!("{rows}<div data-mock-pager>{last}</div>"),
			serde_json::json!({ "pager": next }),
		)
		.xok()
	}

	fn reservation(&self, id: &str, parts: &RequestParts) -> Result<Response> {
		let page = &self.pages.reservation;
		let drift = self.drift_of(id);
		let mut state = self.state();
		let drift = drift.and_then(|(moment, to)| {
			let other =
				state.bookings.iter().find(|booking| booking.id == to)?;
			let row = self.booking_row(other, true);
			(moment, Self::drift_held(moment, &page.path, &to, &row)).xsome()
		});
		let shows_answers = state.shows_answers;
		let Some(booking) =
			state.bookings.iter_mut().find(|booking| booking.id == id)
		else {
			return self.absent().xok();
		};
		if *parts.method() == HttpMethod::Post {
			booking.status = match parts.get_param("mock-answer") {
				Some("accept") => LettingStatus::Confirmed,
				_ => LettingStatus::Declined,
			};
			let booking = self.booking_row(booking, true);
			return Self::json(
				StatusCode::OK,
				serde_json::json!({ "booking": booking }),
			);
		}
		let steps = |names: &[SiteName]| {
			names
				.iter()
				.map(|name| MockHtml::named(name, name.name))
				.collect::<Vec<_>>()
		};
		let answers = match booking.status {
			LettingStatus::Requested => serde_json::json!({
				"accept": steps(&page.accept),
				"decline": steps(&page.decline),
			}),
			_ => serde_json::json!({}),
		};
		let row = match &drift {
			Some((MockMoment::Loading, _)) => default(),
			_ => self.booking_row(booking, true),
		};
		self.page(
			format!(
				"<div data-mock-booking>{row}</div><div data-mock-buttons></div>"
			),
			serde_json::json!({
				"answers": answers,
				"inPlace": shows_answers,
				"drift": drift.map(|(_, held)| held),
			}),
		)
		.xok()
	}

	async fn respond(&self, request: Request) -> Result<Response> {
		let (parts, body) = request.into_parts();
		let text = body.into_string().await?;
		if self.state().is_signed_out {
			let (gate, reason) = &self.pages.gates[0];
			return self
				.page(MockHtml::named(gate, reason), serde_json::json!({}))
				.xok();
		}
		// told apart by what the names say, the more particular first
		let link = parts.url().path_and_query();
		let path = parts.url().path();
		if path.first().is_some_and(|first| first == "photo") {
			return Response::ok_body(Self::PICTURE, MediaType::Png).xok();
		}
		if let Some(id) = self.pages.reservation.path.id_in(&link) {
			return self.reservation(&id, &parts);
		}
		if let Some(id) = self.pages.thread.path.id_in(&link) {
			return self.thread(&id, &parts, &text);
		}
		let is_at = |page: &SitePath| page.url(&Url::ROOT, "").path() == path;
		if is_at(&self.pages.reservations.path) {
			return self.reservations(&parts);
		}
		if is_at(&self.pages.inbox.path) {
			return self.inbox(&parts);
		}
		self.absent().xok()
	}
}

impl VendorMock for LettingMock {
	fn install(&self, app: &mut App) { (self.install)(app); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move { this.respond(request).await })
	}

	/// It has no key to lapse, no scope and no throttle that a page says of, its
	/// sign in being [`sign_out`](LettingMock::sign_out).
	fn refuse(
		&self,
		request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		match refusal {
			MockRefusal::NotFound => self.absent().xsome(),
			_ => {
				let _ = request;
				None
			}
		}
	}

	fn happen(&self, event: MockEvent) {
		if let MockEvent::Arrives { .. } = event {
			let count = self.state().messages;
			self.arrives("t-4", &format!("And day {count}?"));
		}
	}
}

impl LettingState {
	/// A thread written in after every other.
	fn thread(&mut self, id: &str, guest: &str, said: &[(MockSide, &str)]) {
		let messages = said
			.iter()
			.map(|(by, text)| {
				let mut message = self.message(*by, text);
				// all long before anybody watched
				message.sent =
					Timestamp::from_secs(1_790_000_000 + message.id * 60);
				message
			})
			.collect();
		self.threads.insert(0, MockThread {
			id: id.into(),
			guest: guest.into(),
			messages,
		});
	}

	fn message(&mut self, by: MockSide, text: &str) -> MockMessage {
		self.messages += 1;
		MockMessage {
			id: self.messages,
			by,
			text: text.into(),
			file: None,
			sent: Timestamp::now(),
		}
	}
}
