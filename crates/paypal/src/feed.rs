//! [`PayPalFeed`], what has changed, by the
//! [events](https://developer.paypal.com/api/webhooks/v1/) of an app.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

/// What an event says changed, before whose payment it is of is known.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PayPalEvent {
	/// Of the payment of this id.
	Payment { event: SmolStr, payment: SmolStr },
	/// Of whichever payment this capture is of, a refund naming no other.
	Capture { event: SmolStr, capture: SmolStr },
	/// Of a payment, and it will not read.
	Unread { event: SmolStr, error: String },
}

impl PayPalEvent {
	/// The one resource there is.
	pub const RESOURCE: &'static str = "payments";

	/// The [events](https://developer.paypal.com/api/rest/webhooks/event-names/)
	/// that change a payment.
	pub const KINDS: [&'static str; 10] = [
		"PAYMENT.AUTHORIZATION.CREATED",
		"PAYMENT.AUTHORIZATION.VOIDED",
		"PAYMENT.CAPTURE.COMPLETED",
		"PAYMENT.CAPTURE.DECLINED",
		"PAYMENT.CAPTURE.DENIED",
		"PAYMENT.CAPTURE.PENDING",
		"PAYMENT.CAPTURE.REFUNDED",
		"PAYMENT.CAPTURE.REVERSED",
		"PAYMENT.REFUND.FAILED",
		"PAYMENT.REFUND.PENDING",
	];

	/// `None` for an event of nothing watched, ie a payout's.
	pub fn read(event: &Json) -> Option<Self> {
		let id = SmolStr::new(event["id"].as_str().unwrap_or("event"));
		let kind = event["event_type"].as_str().unwrap_or_default();
		if !Self::KINDS.contains(&kind) {
			return None;
		}
		let resource = &event["resource"];
		// a refund is told as a refund or as its capture's
		let refunded = resource["links"]
			.as_array()
			.map(|links| {
				links
					.iter()
					.filter_map(|link| WireLink::deserialize(link).ok())
					.collect::<Vec<_>>()
			})
			.and_then(|links| WireLink::above(&links, "captures"));
		if let Some(capture) = refunded {
			return Self::Capture { event: id, capture }.xsome();
		}
		if kind.starts_with("PAYMENT.REFUND.") {
			let error = "a refund that names no capture".into();
			return Self::Unread { event: id, error }.xsome();
		}
		match WirePayment::deserialize(resource) {
			Ok(part) => Self::Payment {
				event: id,
				payment: part.authorization().unwrap_or(part.id),
			},
			Err(err) => Self::Unread {
				event: id,
				error: format!("a {:?} error in an event", err.classify()),
			},
		}
		.xsome()
	}
}

impl PayPalClient {
	/// The change `event` tells, the same whether it was polled or delivered.
	pub(crate) async fn change(&self, event: PayPalEvent) -> Result<Change> {
		let (event, item) = match event {
			PayPalEvent::Payment { event, payment } => (event, payment),
			PayPalEvent::Capture { event, capture } => {
				(event, self.payment_of(capture).await?)
			}
			PayPalEvent::Unread { event, error } => {
				return Change::unread(PayPalEvent::RESOURCE, event, error)
					.xok();
			}
		};
		Change {
			id: event,
			resource: PayPalEvent::RESOURCE.into(),
			event: ChangeEvent::Changed { item },
			body: None,
		}
		.xok()
	}
}

/// The changes of the payments an app made.
#[derive(Clone)]
pub(crate) struct PayPalFeed {
	pub client: PayPalClient,
	pub scope: FeedScope,
}

/// Every event until `told` has been told, and none from before `began`,
/// written `1700000000@1690000000`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct PayPalCursor {
	told: Timestamp,
	began: Timestamp,
}

impl PayPalCursor {
	fn write(&self) -> ChangeCursor {
		ChangeCursor::new(format!("{}@{}", self.told.secs(), self.began.secs()))
	}

	fn read(cursor: &ChangeCursor) -> Result<Self> {
		let time = |text: &str| text.parse::<i64>().map(Timestamp::from_secs);
		match cursor
			.as_str()
			.split_once('@')
			.map(|(told, began)| (time(told), time(began)))
		{
			Some((Ok(told), Ok(began))) => Self { told, began }.xok(),
			_ => bevybail!("`{}` is no cursor of PayPal's", cursor.as_str()),
		}
	}
}

impl PayPalFeed {
	/// How far before a time to ask from, in case an event is listed late. One
	/// told twice lands once, by its id.
	const OVERLAP: Duration = Duration::from_secs(10 * 60);
	/// How much is asked for at once, so a feed long unread lands as it goes.
	const SPAN: Duration = Duration::from_secs(24 * 60 * 60);

	/// Every event from `since` until `until`, the oldest first, read to the
	/// last page since PayPal does not say which way they are listed.
	async fn events(
		&self,
		since: Timestamp,
		until: Timestamp,
	) -> Result<Vec<Json>> {
		const PATH: &str = "v1/notifications/webhooks-events";
		let mut events = Vec::<Json>::new();
		let mut asked = Vec::<String>::new();
		let mut request = Request::get(PATH)
			.with_param("page_size", "100")
			.with_param("start_time", &since.format_iso8601_secs())
			.with_param("end_time", &until.format_iso8601_secs());
		loop {
			let page = self
				.client
				.read::<WireEvents>("list events", request)
				.await?;
			events.extend(page.events);
			// the next page by its parameters alone, wherever its link leads
			let Some(next) =
				page.links.into_iter().find(|link| link.rel == "next")
			else {
				break;
			};
			let params = Url::parse(&next.href)?.params().clone();
			let query = params.to_query();
			if asked.contains(&query) {
				bevybail!("PayPal's pages of events never end");
			}
			asked.push(query);
			request =
				params.iter().fold(Request::get(PATH), |request, entry| {
					request.with_param(
						&entry.key,
						params.get(&entry.key).unwrap_or_default(),
					)
				});
		}
		events.sort_by_key(|event| {
			event["create_time"].as_str().and_then(WireTime::parse)
		});
		events.xok()
	}
}

impl ProductProvider for PayPalFeed {
	fn id(&self) -> &'static str { PayPal::ID }
	fn describe(&self) -> String { "paypal payments".into() }
}

impl ChangeFeedProvider for PayPalFeed {
	fn lacks(&self, ability: ChangeAbility) -> Option<&'static str> {
		match ability {
			ChangeAbility::Acknowledges => Some("a time is all it keeps"),
			ChangeAbility::Waits => {
				Some("it answers at once, and posts to a webhook")
			}
			ChangeAbility::Lists => Some(
				"PayPal lists no payments but as rows of its account's \
				 history, which leave out the last three hours",
			),
			ChangeAbility::Removals | ChangeAbility::PollsBesideHook => None,
		}
	}
	fn resource(&self) -> SmolStr { PayPalEvent::RESOURCE.into() }
	fn scope(&self) -> Reply<SmolStr> { self.scope.get() }
	fn interval(&self) -> Duration { Duration::from_secs(60 * 60) }
	/// A guess, PayPal not saying how long an event is listed.
	fn retention(&self) -> Option<Duration> {
		Some(Duration::from_secs(30 * 24 * 60 * 60))
	}

	fn start(&self) -> Reply<ChangeCursor> {
		let now = Timestamp::now();
		let cursor = PayPalCursor {
			told: now,
			began: now,
		};
		Box::pin(async move { cursor.write().xok() })
	}

	fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
		let this = self.clone();
		Box::pin(async move {
			let PayPalCursor { told, began } = PayPalCursor::read(&cursor)?;
			let now = Timestamp::now();
			let until = now.min(told + Self::SPAN);
			let since = began.max(told - Self::OVERLAP);
			let events = this.events(since, until).await?;
			let changes = async_ext::try_join_all_bounded(
				3,
				events
					.iter()
					.filter_map(PayPalEvent::read)
					.map(|event| this.client.change(event)),
			)
			.await?;
			ChangePoll::Changes {
				changes,
				cursor: PayPalCursor { told: until, began }.write(),
				more: until < now,
			}
			.xok()
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::json;

	fn read(kind: &str, resource: Json) -> Option<PayPalEvent> {
		PayPalEvent::read(&json!({
			"id": "WH-MOCK",
			"event_type": kind,
			"resource": resource,
		}))
	}

	fn part(id: &str, up: &str) -> Json {
		json!({
			"id": id,
			"status": "COMPLETED",
			"amount": { "currency_code": "USD", "value": "5.00" },
			"links": [{
				"href": format!("https://api-m.paypal.com/v2/{up}"),
				"rel": "up",
				"method": "GET",
			}],
		})
	}

	/// A capture is told as the payment that was held.
	#[beet::test]
	fn tells_a_part_as_its_whole() {
		let payment = |payment: &str| {
			Some(PayPalEvent::Payment {
				event: "WH-MOCK".into(),
				payment: payment.into(),
			})
		};
		read(
			"PAYMENT.CAPTURE.COMPLETED",
			part("CAPTURE", "checkout/orders/ORDER"),
		)
		.xpect_eq(payment("CAPTURE"));
		read(
			"PAYMENT.CAPTURE.COMPLETED",
			part("CAPTURE", "payments/authorizations/HELD"),
		)
		.xpect_eq(payment("HELD"));
		read(
			"PAYMENT.CAPTURE.REFUNDED",
			part("REFUND", "payments/captures/CAPTURE"),
		)
		.xpect_eq(Some(PayPalEvent::Capture {
			event: "WH-MOCK".into(),
			capture: "CAPTURE".into(),
		}));
		read("PAYMENT.PAYOUTSBATCH.SUCCESS", json!({})).xpect_none();
	}

	/// One that will not read stops no other, and is not quoted.
	#[beet::test]
	fn parks_what_will_not_read() {
		for (kind, resource) in [
			("PAYMENT.CAPTURE.COMPLETED", json!("Dear Wren")),
			("PAYMENT.REFUND.FAILED", json!({ "id": "Dear Wren" })),
		] {
			let Some(PayPalEvent::Unread { error, .. }) = read(kind, resource)
			else {
				panic!("it read");
			};
			error.contains("Wren").xpect_false();
		}
	}

	#[beet::test]
	fn reads_its_own_cursor() {
		let cursor = ChangeCursor::new("1700000000@1690000000");
		PayPalCursor::read(&cursor)
			.unwrap()
			.write()
			.xpect_eq(cursor);
		PayPalCursor::read(&ChangeCursor::new("1700000000")).xpect_err();
	}
}
