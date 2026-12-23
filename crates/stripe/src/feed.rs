//! [`StripeFeed`], what has changed, by Stripe's
//! [events](https://docs.stripe.com/api/events).
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

/// What [`Stripe`] watches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StripeResource {
	/// Each item a [`PaymentId`], a refund being a change of its payment.
	Payments,
	/// Each item a [`CatalogProductId`], a price being a change of its product.
	Catalog,
	/// Each item a [`ContactId`].
	Contacts,
}

impl StripeResource {
	pub const ALL: [Self; 3] = [Self::Payments, Self::Catalog, Self::Contacts];

	pub fn as_str(&self) -> &'static str {
		match self {
			Self::Payments => "payments",
			Self::Catalog => "catalog",
			Self::Contacts => "contacts",
		}
	}

	/// The [types of event](https://docs.stripe.com/api/events/types) that
	/// change it.
	pub fn event_types(&self) -> &'static [&'static str] {
		match self {
			Self::Payments => &[
				"payment_intent.amount_capturable_updated",
				"payment_intent.canceled",
				"payment_intent.created",
				"payment_intent.partially_funded",
				"payment_intent.payment_failed",
				"payment_intent.processing",
				"payment_intent.requires_action",
				"payment_intent.succeeded",
				"refund.created",
				"refund.failed",
				"refund.updated",
			],
			Self::Catalog => &[
				"price.created",
				"price.deleted",
				"price.updated",
				"product.created",
				"product.deleted",
				"product.updated",
			],
			Self::Contacts => {
				&["customer.created", "customer.deleted", "customer.updated"]
			}
		}
	}

	/// Where all of it is listed.
	fn path(&self) -> &'static str {
		match self {
			Self::Payments => "payment_intents",
			Self::Catalog => "products",
			Self::Contacts => "customers",
		}
	}

	/// The change `event` tells, the same whether it was polled or delivered.
	/// `None` for one of nothing watched, ie a refund of a charge no
	/// PaymentIntent made.
	pub fn change(event: Json) -> Option<Change> {
		let id = SmolStr::new(event["id"].as_str().unwrap_or("event"));
		let kind = event["type"].as_str().unwrap_or_default();
		let resource = Self::ALL
			.into_iter()
			.find(|resource| resource.event_types().contains(&kind))?;
		let event = match serde_json::from_value::<WireEvent>(event) {
			Ok(event) => event,
			Err(err) => {
				return Change::unread(
					resource.as_str(),
					id,
					format!("a {:?} error in an event", err.classify()),
				)
				.xsome();
			}
		};
		let object = event.data.object;
		let item = match event.r#type.split('.').next() {
			Some("refund") => object.payment_intent.map(Linked::into_id)?,
			Some("price") => object.product.map(Linked::into_id)?,
			_ => object.id,
		};
		Change {
			id,
			resource: resource.as_str().into(),
			event: match event.r#type.as_str() {
				"product.deleted" | "customer.deleted" => {
					ChangeEvent::Removed { item }
				}
				_ => ChangeEvent::Changed { item },
			},
			body: None,
		}
		.xsome()
	}
}

/// The changes of one resource of an account.
#[derive(Clone)]
pub(crate) struct StripeFeed {
	pub client: StripeClient,
	pub account: VendorAccount,
	pub resource: StripeResource,
}

/// The last event told, and when it was asked for, written `evt_1@1700000000`.
/// The time alone serves where there was no event, or Stripe has let go of the
/// last.
#[derive(Debug)]
struct StripeCursor {
	after: Option<SmolStr>,
	asked: Timestamp,
}

impl StripeCursor {
	fn write(&self) -> ChangeCursor {
		let after = self.after.as_deref().unwrap_or_default();
		ChangeCursor::new(format!("{after}@{}", self.asked.secs()))
	}

	fn read(cursor: &ChangeCursor) -> Result<Self> {
		let parts = cursor.as_str().rsplit_once('@');
		let Some((after, Ok(asked))) =
			parts.map(|(after, asked)| (after, asked.parse::<i64>()))
		else {
			bevybail!("`{}` is no cursor of Stripe's", cursor.as_str());
		};
		Self {
			after: (!after.is_empty()).then(|| after.into()),
			asked: Timestamp::from_secs(asked),
		}
		.xok()
	}
}

impl StripeFeed {
	/// How far before a time to ask from, in case an event is listed late. One
	/// told twice lands once, by its id.
	const OVERLAP: Duration = Duration::from_secs(5 * 60);

	/// The events of this resource, the newest first.
	fn events(&self, limit: usize) -> Request {
		self.resource.event_types().iter().fold(
			Request::get("events").with_param("limit", &limit.to_string()),
			|request, kind| request.with_param("types[]", kind),
		)
	}

	async fn ask(&self, request: Request) -> Result<WireList<Json>> {
		self.client.list("list events", request).await
	}

	fn id(event: &Json) -> Option<SmolStr> {
		event["id"].as_str().map(SmolStr::new)
	}

	/// The change of each event, the oldest first.
	fn changes(events: Vec<Json>) -> Vec<Change> {
		events
			.into_iter()
			.rev()
			.filter_map(StripeResource::change)
			.collect()
	}

	/// The page after the event `after`, `None` where Stripe has let go of it.
	async fn after(
		&self,
		after: &SmolStr,
		asked: Timestamp,
	) -> Result<Option<ChangePoll>> {
		let request = self.events(100).with_param("ending_before", after);
		let page = match self.ask(request).await {
			Ok(page) => page,
			Err(err)
				if StripeClient::is_failure(&err, ApiFailureKind::NotFound) =>
			{
				return None.xok();
			}
			Err(err) => return Err(err),
		};
		let newest = page.data.first().and_then(Self::id);
		ChangePoll::Changes {
			cursor: StripeCursor {
				after: newest.or_else(|| after.clone().xsome()),
				asked,
			}
			.write(),
			more: page.has_more,
			changes: Self::changes(page.data),
		}
		.xsome()
		.xok()
	}

	/// Every event since a time, read to its last page since the newest is
	/// first.
	async fn since(
		&self,
		since: Timestamp,
		asked: Timestamp,
	) -> Result<ChangePoll> {
		let from = (since - Self::OVERLAP).secs().to_string();
		let mut events = Vec::<Json>::new();
		loop {
			let mut request =
				self.events(100).with_param("created[gte]", &from);
			if let Some(last) = events.last().and_then(Self::id) {
				request = request.with_param("starting_after", &last);
			}
			let page = self.ask(request).await?;
			let is_last = !page.has_more || page.data.is_empty();
			events.extend(page.data);
			if is_last {
				break;
			}
		}
		let cursor = StripeCursor {
			after: events.first().and_then(Self::id),
			asked,
		};
		ChangePoll::last(Self::changes(events), cursor.write()).xok()
	}
}

impl ProductProvider for StripeFeed {
	fn id(&self) -> &'static str { Stripe::ID }
	fn describe(&self) -> String {
		format!("stripe {}", self.resource.as_str())
	}
}

impl ChangeFeedProvider for StripeFeed {
	fn lacks(&self, ability: ChangeAbility) -> Option<&'static str> {
		match ability {
			ChangeAbility::Acknowledges => Some("a cursor is all it keeps"),
			ChangeAbility::Waits => {
				Some("it answers at once, and posts to a webhook")
			}
			ChangeAbility::Removals
			| ChangeAbility::Lists
			| ChangeAbility::PollsBesideHook => None,
		}
	}
	fn resource(&self) -> SmolStr { self.resource.as_str().into() }
	fn scope(&self) -> Reply<SmolStr> {
		FeedScope::Account(self.account.clone()).get()
	}
	/// An hour, so three feeds spend 2,200 of the 10,000 reads a month that
	/// [every account has](https://docs.stripe.com/rate-limits#api-read-request-allocations).
	fn interval(&self) -> Duration { Duration::from_secs(60 * 60) }
	/// The [30 days](https://docs.stripe.com/api/events/list) an event is
	/// listed.
	fn retention(&self) -> Option<Duration> {
		Some(Duration::from_secs(30 * 24 * 60 * 60))
	}

	fn start(&self) -> Reply<ChangeCursor> {
		let this = self.clone();
		Box::pin(async move {
			let asked = Timestamp::now();
			let newest = this.ask(this.events(1)).await?;
			StripeCursor {
				after: newest.data.first().and_then(Self::id),
				asked,
			}
			.write()
			.xok()
		})
	}

	fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
		let this = self.clone();
		Box::pin(async move {
			let cursor = StripeCursor::read(&cursor)?;
			let asked = Timestamp::now();
			if let Some(after) = &cursor.after
				&& let Some(poll) = this.after(after, asked).await?
			{
				return poll.xok();
			}
			// nothing happened for a month, so the last to happen is gone
			this.since(cursor.asked, asked).await
		})
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<SmolStr>> {
		let this = self.clone();
		Box::pin(async move {
			let request =
				StripeClient::listing(this.resource.path(), page.as_ref());
			this.client
				.list::<WireId>("list ids", request)
				.await?
				.paged(|item| item.id.xok())
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::json;

	fn change(kind: &str, object: Json) -> Option<Change> {
		StripeResource::change(json!({
			"id": "evt_mock",
			"object": "event",
			"type": kind,
			"data": { "object": object },
		}))
	}

	/// What is told is what the contract reads, never the part that changed.
	#[beet::test]
	fn tells_a_part_as_its_whole() {
		for (kind, object, resource, item) in [
			(
				"refund.created",
				json!({"id": "re_mock", "payment_intent": "pi_mock"}),
				"payments",
				"pi_mock",
			),
			(
				"price.updated",
				json!({"id": "price_mock", "product": {"id": "prod_mock"}}),
				"catalog",
				"prod_mock",
			),
			(
				"customer.created",
				json!({"id": "cus_mock"}),
				"contacts",
				"cus_mock",
			),
		] {
			change(kind, object).xpect_eq(Some(Change {
				id: "evt_mock".into(),
				resource: resource.into(),
				event: ChangeEvent::Changed { item: item.into() },
				body: None,
			}));
		}
		// of a charge no PaymentIntent made, and of nothing watched
		change("refund.created", json!({"id": "re_mock"})).xpect_none();
		change("invoice.paid", json!({"id": "in_mock"})).xpect_none();
		// gone for good
		matches!(
			change("product.deleted", json!({"id": "prod_mock"}))
				.unwrap()
				.event,
			ChangeEvent::Removed { .. }
		)
		.xpect_true();
	}

	/// One that will not read stops no other, and is not quoted.
	#[beet::test]
	fn parks_what_will_not_read() {
		let change = change("customer.created", json!("Dear Ann")).unwrap();
		let ChangeEvent::Unread { item, error } = change.event else {
			panic!("it read");
		};
		item.as_str().xpect_eq("evt_mock");
		error.contains("Ann").xpect_false();
	}

	#[beet::test]
	fn reads_its_own_cursor() {
		for text in ["evt_mock@1700000000", "@1700000000"] {
			let cursor = ChangeCursor::new(text);
			StripeCursor::read(&cursor)
				.unwrap()
				.write()
				.xpect_eq(cursor);
		}
		StripeCursor::read(&ChangeCursor::new("evt_mock")).xpect_err();
	}
}
