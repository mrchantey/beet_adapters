//! [`FeedMock`], places that export a calendar as a file.
use crate::testing::*;
use beet::prelude::*;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::Mutex;

/// The calendar each place exports, by the host it is at.
#[derive(Clone, Default)]
pub(super) struct FeedMock(Arc<Mutex<BTreeMap<SmolStr, String>>>);

impl FeedMock {
	/// A transport over it, the secret `<PLACE>_CALENDAR` being the address of
	/// each of `places`.
	pub fn transport(&self, places: &[&str]) -> MockTransport {
		places.iter().fold(
			MockTransport::new(self.clone()),
			|transport, place| {
				let secret = MockTransport::CREDENTIAL;
				transport.with_secret(
					format!("{}_CALENDAR", place.to_uppercase()),
					format!(
						"webcal://{place}.example/export/{secret}house.ics\
						 ?s={secret}{place}"
					),
				)
			},
		)
	}

	/// `place` exports a calendar holding `events`, the lines of each.
	pub fn export(&self, place: &str, events: &[&str]) {
		let events = events
			.iter()
			.map(|event| format!("BEGIN:VEVENT\n{event}\nEND:VEVENT\n"))
			.collect::<String>();
		self.answer(
			place,
			&format!("BEGIN:VCALENDAR\nVERSION:2.0\n{events}END:VCALENDAR\n"),
		);
	}

	/// `place` answers `file`, whatever that is.
	pub fn answer(&self, place: &str, file: &str) {
		self.0
			.lock()
			.unwrap()
			.insert(format!("{place}.example").into(), file.into());
	}

	/// `place` answers nothing but that it is gone.
	pub fn remove(&self, place: &str) {
		self.0
			.lock()
			.unwrap()
			.remove(format!("{place}.example").as_str());
	}
}

impl VendorMock for FeedMock {
	fn install(&self, _: &mut App) {}

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let url = request.url();
		// the whole address, and by https though it was written `webcal`
		let is_whole = *url.scheme() == Scheme::Https
			&& url.path().len() == 2
			&& url.get_param("s").is_some();
		let file = url
			.host()
			.filter(|_| is_whole)
			.and_then(|host| self.0.lock().unwrap().get(host).cloned());
		Box::pin(async move {
			match file {
				Some(file) => Response::ok_body(
					file,
					MediaType::Other("text/calendar".into()),
				),
				None => Response::from_status(StatusCode::NOT_FOUND),
			}
			.xok()
		})
	}

	fn refuse(&self, _: &Request, _: MockRefusal) -> Option<Response> {
		Response::from_status(StatusCode::BAD_GATEWAY).xsome()
	}

	fn happen(&self, _: MockEvent) {}
}
