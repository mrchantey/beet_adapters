//! What has changed: the catalog by when each item did, and all else by the
//! [events](https://developer.squareup.com/docs/events-api/overview) Square
//! keeps for its application.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;

/// One kind of thing that changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SquareResource {
	Catalog,
	Orders,
	Payments,
	Contacts,
	Bookings,
	Shifts,
	Timesheets,
}

impl SquareResource {
	pub const ALL: [Self; 7] = [
		Self::Catalog,
		Self::Orders,
		Self::Payments,
		Self::Contacts,
		Self::Bookings,
		Self::Shifts,
		Self::Timesheets,
	];

	/// Those whose events say what changed. The catalog's says only that
	/// something did.
	pub const TOLD: [Self; 6] = [
		Self::Orders,
		Self::Payments,
		Self::Contacts,
		Self::Bookings,
		Self::Shifts,
		Self::Timesheets,
	];

	pub fn as_str(&self) -> &'static str {
		match self {
			Self::Catalog => "catalog",
			Self::Orders => "orders",
			Self::Payments => "payments",
			Self::Contacts => "contacts",
			Self::Bookings => "bookings",
			Self::Shifts => "shifts",
			Self::Timesheets => "timesheets",
		}
	}

	/// The [events](https://developer.squareup.com/docs/webhooks/v2webhook-events-tech-ref)
	/// that change one. A field every application may see is told of whichever
	/// application's it is.
	pub fn event_types(&self) -> &'static [&'static str] {
		match self {
			Self::Catalog => &["catalog.version.updated"],
			Self::Orders => &[
				"order.created",
				"order.updated",
				"order.fulfillment.updated",
			],
			Self::Payments => &[
				"payment.created",
				"payment.updated",
				"refund.created",
				"refund.updated",
			],
			Self::Contacts => &[
				"customer.created",
				"customer.updated",
				"customer.deleted",
				"customer.custom_attribute.visible.updated",
				"customer.custom_attribute.visible.deleted",
			],
			Self::Bookings => &["booking.created", "booking.updated"],
			Self::Shifts => &[
				"labor.scheduled_shift.created",
				"labor.scheduled_shift.updated",
				"labor.scheduled_shift.published",
				"labor.scheduled_shift.deleted",
			],
			Self::Timesheets => &[
				"labor.timecard.created",
				"labor.timecard.updated",
				"labor.timecard.deleted",
			],
		}
	}

	/// What `kind` changes, `None` for an event of nothing watched.
	pub fn of(kind: &str) -> Option<Self> {
		Self::ALL
			.into_iter()
			.find(|resource| resource.event_types().contains(&kind))
	}
}

/// An [event](https://developer.squareup.com/reference/square/objects/Event),
/// the same whether it was found or delivered.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireEvent {
	pub event_id: SmolStr,
	#[serde(rename = "type")]
	pub kind: SmolStr,
	pub merchant_id: SmolStr,
	location_id: Option<SmolStr>,
	#[serde(default)]
	data: WireEventData,
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
struct WireEventData {
	id: SmolStr,
	deleted: bool,
	/// The thing itself, under a name of its own.
	object: Json,
}

impl WireEvent {
	/// Which location it is of, where it says.
	pub fn location(&self) -> Option<SmolStr> {
		let thing = self.thing();
		self.location_id.clone().or_else(|| {
			[
				&thing["location_id"],
				&thing["draft_shift_details"]["location_id"],
			]
			.into_iter()
			.find_map(Json::as_str)
			.map(SmolStr::new)
		})
	}

	fn thing(&self) -> &Json {
		self.data
			.object
			.as_object()
			.and_then(|object| object.values().find(|value| value.is_object()))
			.unwrap_or(&Json::Null)
	}

	/// The item it changed. One it does not name is an error that quotes
	/// nothing of it.
	fn item(&self) -> core::result::Result<SmolStr, &'static str> {
		// 1. another thing's
		let id = match self.kind.as_str() {
			"refund.created" | "refund.updated" => {
				self.thing()["payment_id"].as_str()
			}
			// ie `APPLICATION:businessEmail:CUSTOMER:TNQC0TYTWMRSFFQ157KK4V7MVR`
			kind if kind.starts_with("customer.custom_attribute.") => self
				.data
				.id
				.rsplit_once(":CUSTOMER:")
				.map(|(_, customer)| customer),
			// ie `zkras0xv0xwswx:1`, which is its version too
			kind if kind.starts_with("booking.") => {
				self.data.id.split(':').next()
			}
			_ => Some(self.data.id.as_str()),
		};
		// 2. and one there may be
		id.filter(|id| !id.is_empty())
			.map(SmolStr::new)
			.ok_or("it does not say what it changed")
	}

	pub fn change(&self, resource: SquareResource) -> Change {
		let item = match self.item() {
			Ok(item) => item,
			Err(error) => {
				return Change::unread(
					resource.as_str(),
					self.event_id.clone(),
					error,
				);
			}
		};
		// a field cleared is a customer changed
		let is_removed = self.kind.ends_with(".deleted")
			&& !self.kind.starts_with("customer.custom_attribute.")
			|| self.data.deleted && self.kind == "customer.deleted";
		Change {
			id: self.event_id.clone(),
			resource: resource.as_str().into(),
			event: match is_removed {
				true => ChangeEvent::Removed { item },
				false => ChangeEvent::Changed { item },
			},
			body: None,
		}
	}
}

impl SquareClient {
	/// Items by when they or a variation of them last changed, no event of the
	/// catalog's saying which did.
	pub(crate) fn changed_catalog(&self) -> impl ChangeFeedProvider + use<> {
		let this = self.clone();
		ModifiedFeed {
			product: Arc::new(self.clone()),
			resource: SquareResource::Catalog.as_str().into(),
			scope: FeedScope::Known(self.location.clone()),
			interval: Duration::from_secs(5 * 60),
			overlap: ModifiedFeed::<()>::OVERLAP,
			ask: move |since, page| {
				let this = this.clone();
				Box::pin(async move { this.modified_items(since, page).await })
					as Reply<_>
			},
			lists_all: true,
		}
	}

	async fn modified_items(
		&self,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Result<Paged<ModifiedItem>> {
		match since {
			Some(since) => self
				.changed_items(since)
				.await?
				.into_iter()
				.map(|(id, (modified, _))| ModifiedItem { id, modified })
				.collect::<Vec<_>>()
				.xmap(Paged::whole),
			None => self
				.page::<crate::catalog::WireObject>(
					&Self::every_item(),
					page.as_ref(),
				)
				.await?
				.map(|item| ModifiedItem {
					id: item.id,
					modified: item.updated_at.0,
				}),
		}
		.xok()
	}

	/// The seller the token is of, whose events are asked for: an application
	/// has those of each that let it in.
	pub(crate) async fn seller(&self) -> Result<SmolStr> {
		#[derive(Deserialize)]
		struct WireSeller {
			merchant: WireId,
		}
		self.read::<WireSeller>("read seller", Request::get("v2/merchants/me"))
			.await?
			.merchant
			.id
			.xok()
	}
}

/// An order named and no more.
#[derive(Deserialize)]
struct WireOrderEntry {
	order_id: SmolStr,
}

/// The changes of one kind of thing.
#[derive(Clone)]
pub(crate) struct SquareFeed {
	pub client: SquareClient,
	pub resource: SquareResource,
}

/// Every event until `told` has been told, and none from before `began`,
/// written `1700000000000@1690000000000@DM7VKY8Q63GNP`.
#[derive(Debug, Clone, PartialEq)]
struct SquareCursor {
	told: Timestamp,
	began: Timestamp,
	seller: SmolStr,
}

impl SquareCursor {
	fn write(&self) -> ChangeCursor {
		ChangeCursor::new(format!(
			"{}@{}@{}",
			self.told.millis(),
			self.began.millis(),
			self.seller
		))
	}

	fn read(cursor: &ChangeCursor) -> Result<Self> {
		let time = |text: &str| text.parse::<i64>().map(Timestamp::from_millis);
		if let [told, began, seller] =
			cursor.as_str().split('@').collect::<Vec<_>>().as_slice()
			&& let (Ok(told), Ok(began)) = (time(told), time(began))
		{
			return Self {
				told,
				began,
				seller: SmolStr::new(seller),
			}
			.xok();
		}
		bevybail!("`{}` is no cursor of Square's", cursor.as_str())
	}
}

impl SquareFeed {
	/// How far before a time to ask from, in case an event is listed late. One
	/// told twice lands once, by its id.
	const OVERLAP: Duration = Duration::from_secs(10 * 60);
	/// How much is asked for at once, so a feed long unread lands as it goes.
	const SPAN: Duration = Duration::from_secs(24 * 60 * 60);

	/// A page of every one there is.
	async fn listed(&self, page: Option<PageCursor>) -> Result<Paged<SmolStr>> {
		let client = &self.client;
		// further back than there is anything, a year being the default
		let begin = "2009-01-01T00:00:00Z";
		let listing = match self.resource {
			SquareResource::Catalog => SquareClient::every_item(),
			SquareResource::Orders => {
				let listing = Listing::search(
					"list orders",
					"v2/orders/search",
					json!({
						"location_ids": [client.location],
						"limit": 500,
						"return_entries": true,
					}),
				);
				return client
					.page::<WireOrderEntry>(&listing, page.as_ref())
					.await?
					.map(|order| order.order_id)
					.xok();
			}
			SquareResource::Payments => {
				Listing::get("list payments", "v2/payments")
					.with("location_id", &client.location)
					.with("begin_time", begin)
					.with("sort_order", "ASC")
					.with("limit", 100)
			}
			SquareResource::Contacts => SquareClient::every_customer(),
			SquareResource::Bookings => {
				return Unsupported::reply(self, ChangeAbility::Lists).await;
			}
			SquareResource::Shifts => client.every_shift(json!({})),
			SquareResource::Timesheets => client.every_timecard(json!({})),
		};
		client
			.page::<WireId>(&listing, page.as_ref())
			.await?
			.map(|item| item.id)
			.xok()
	}
}

impl ProductProvider for SquareFeed {
	fn id(&self) -> &'static str { Square::ID }
	fn describe(&self) -> String {
		format!("square {}", self.resource.as_str())
	}
}

impl ChangeFeedProvider for SquareFeed {
	fn lacks(&self, ability: ChangeAbility) -> Option<&'static str> {
		match ability {
			ChangeAbility::Acknowledges => Some("a time is all it keeps"),
			ChangeAbility::Waits => {
				Some("it answers at once, and posts to a webhook")
			}
			ChangeAbility::Lists => (self.resource == SquareResource::Bookings)
				.then_some(
					"Square lists the bookings of 31 days at most, and has no \
					 first day of them all to start from",
				),
			ChangeAbility::Removals | ChangeAbility::PollsBesideHook => None,
		}
	}
	fn resource(&self) -> SmolStr { self.resource.as_str().into() }
	fn scope(&self) -> Reply<SmolStr> {
		FeedScope::Known(self.client.location.clone()).get()
	}
	fn interval(&self) -> Duration { Duration::from_secs(5 * 60) }
	/// As long as Square keeps an event.
	fn retention(&self) -> Option<Duration> {
		Some(Duration::from_secs(28 * 24 * 60 * 60))
	}

	/// Square keeps no event until it is
	/// [asked to](https://developer.squareup.com/reference/square/events-api/enable-events),
	/// and asking again changes nothing.
	fn start(&self) -> Reply<ChangeCursor> {
		let client = self.client.clone();
		Box::pin(async move {
			client
				.read::<Json>(
					"keep events",
					Request::put("v2/events/enable")
						.with_json_body(&json!({}))?,
				)
				.await?;
			let now = Timestamp::now();
			SquareCursor {
				told: now,
				began: now,
				seller: client.seller().await?,
			}
			.write()
			.xok()
		})
	}

	fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
		let this = self.clone();
		Box::pin(async move {
			// 1. a day of them at most
			let SquareCursor {
				told,
				began,
				seller,
			} = SquareCursor::read(&cursor)?;
			let now = Timestamp::now();
			let until = now.min(told + Self::SPAN);
			let since = began.max(told - Self::OVERLAP);
			let listing = Listing::search(
				"list events",
				"v2/events",
				json!({
					"limit": 100,
					"query": {
						"filter": {
							"event_types": this.resource.event_types(),
							"merchant_ids": [seller],
							"created_at": {
								"start_at": since.format_iso8601(),
								"end_at": until.format_iso8601(),
							},
						},
						"sort": { "field": "DEFAULT", "order": "ASC" },
					},
				}),
			);
			// 2. each read by itself, so one that will not stops no other
			let mut changes = Vec::new();
			for event in this.client.all::<Json>(&listing).await? {
				let resource = this.resource;
				let event = match WireEvent::deserialize(&event) {
					Ok(event) => event,
					Err(err) => {
						changes.push(Change::unread(
							resource.as_str(),
							SmolStr::new(
								event["event_id"].as_str().unwrap_or("event"),
							),
							format!("a {:?} error in an event", err.classify()),
						));
						continue;
					}
				};
				if resource.event_types().contains(&event.kind.as_str())
					&& this.client.is_here(event.location().as_ref())
				{
					changes.push(event.change(resource));
				}
			}
			ChangePoll::Changes {
				changes,
				cursor: SquareCursor {
					told: until,
					began,
					seller,
				}
				.write(),
				more: until < now,
			}
			.xok()
		})
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<SmolStr>> {
		let this = self.clone();
		Box::pin(async move { this.listed(page).await })
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn change(event: Json) -> Change {
		let event = serde_json::from_value::<WireEvent>(event).unwrap();
		event.change(SquareResource::of(&event.kind).unwrap())
	}

	fn event(kind: &str, data: Json) -> Json {
		json!({
			"merchant_id": "6SSW7HV8K2ST5",
			"event_id": "116038d5",
			"type": kind,
			"created_at": "2026-12-01T00:00:00Z",
			"data": data,
		})
	}

	/// Those of the references of each event.
	#[beet::test]
	fn tells_what_an_event_changed() {
		let changed = |resource: &str, item: &str| Change {
			id: "116038d5".into(),
			resource: resource.into(),
			event: ChangeEvent::Changed { item: item.into() },
			body: None,
		};
		change(event(
			"refund.updated",
			json!({
				"id": "KkAkhdMsgzn59SM8A89WgKwekxLZY_ptnnhZnM",
				"object": { "refund": {
					"payment_id": "KkAkhdMsgzn59SM8A89WgKwekxLZY",
				}},
			}),
		))
		.xpect_eq(changed("payments", "KkAkhdMsgzn59SM8A89WgKwekxLZY"));
		change(event(
			"customer.custom_attribute.visible.deleted",
			json!({
				"id": "sq0idp-APP:businessEmail:CUSTOMER:TNQC0TYTWMRSFFQ157KK4V7MVR",
			}),
		))
		.xpect_eq(changed("contacts", "TNQC0TYTWMRSFFQ157KK4V7MVR"));
		change(event(
			"booking.updated",
			json!({ "id": "zkras0xv0xwswx:1" }),
		))
		.xpect_eq(changed("bookings", "zkras0xv0xwswx"));
		change(event(
			"labor.scheduled_shift.deleted",
			json!({ "id": "K0YH4CV5462JB", "deleted": true }),
		))
		.event
		.xpect_eq(ChangeEvent::Removed {
			item: "K0YH4CV5462JB".into(),
		});
		let unread = change(event("refund.updated", json!({})));
		matches!(unread.event, ChangeEvent::Unread { .. }).xpect_true();
	}

	/// Of the event or of the thing it is of, a shift saying it of its plan.
	#[beet::test]
	fn says_which_location() {
		let location = |event: Json| {
			serde_json::from_value::<WireEvent>(event)
				.unwrap()
				.location()
		};
		for object in [
			json!({ "payment": { "location_id": "HERE" } }),
			json!({ "scheduled_shift": {
				"draft_shift_details": { "location_id": "HERE" },
			}}),
		] {
			location(event("payment.updated", json!({ "object": object })))
				.xpect_eq(Some("HERE".into()));
		}
		location(event("customer.updated", json!({}))).xpect_none();
	}

	#[beet::test]
	fn reads_its_own_cursor() {
		let cursor = ChangeCursor::new("1700000000000@1690000000000@SELLER");
		SquareCursor::read(&cursor)
			.unwrap()
			.write()
			.xpect_eq(cursor);
		SquareCursor::read(&ChangeCursor::new("1700000000")).xpect_err();
	}
}
