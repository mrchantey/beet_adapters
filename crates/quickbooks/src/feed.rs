//! What has changed in a [`QuickBooksCompany`], by its
//! [change data capture](https://developer.intuit.com/app/developer/qbo/docs/learn/explore-the-quickbooks-online-api/change-data-capture).
use crate::prelude::*;
use crate::product::QuickBooksCompany;
use crate::query::Query;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

/// What [`QuickBooks`] watches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum QuickBooksResource {
	/// Both directions, each item an [`InvoiceRef`].
	Invoices,
	/// Customers and vendors, each item a [`ContactId`].
	Contacts,
}

impl QuickBooksResource {
	pub const ALL: [Self; 2] = [Self::Invoices, Self::Contacts];

	pub fn as_str(&self) -> &'static str {
		match self {
			Self::Invoices => "invoices",
			Self::Contacts => "contacts",
		}
	}

	/// Each list it is of, by its entity and what comes before an id of it.
	fn lists(&self) -> [(&'static str, &'static str); 2] {
		match self {
			Self::Invoices => {
				[InvoiceDirection::Receivable, InvoiceDirection::Payable]
					.map(|direction| (direction.entity(), direction.as_str()))
			}
			Self::Contacts => [ContactFamily::Customer, ContactFamily::Vendor]
				.map(|family| (family.entity(), family.as_str())),
		}
	}
}

/// The changes of one resource, asked for from the last time seen less an
/// overlap, those landed already being dropped.
pub(crate) struct QuickBooksFeed {
	pub company: QuickBooksCompany,
	pub resource: QuickBooksResource,
}

/// Each query's answer beneath the name of its entity.
#[derive(Deserialize)]
struct CaptureReply {
	#[serde(rename = "CDCResponse")]
	responses: Vec<Capture>,
}

#[derive(Deserialize)]
struct Capture {
	#[serde(rename = "QueryResponse")]
	queries: Vec<serde_json::Map<String, Json>>,
}

impl ProductProvider for QuickBooksFeed {
	fn id(&self) -> &'static str { self.company.id() }
	fn describe(&self) -> String { self.company.describe() }
}

impl QuickBooksFeed {
	/// The most records one answer holds, past which it leaves some out.
	const MOST: usize = 1_000;
	/// Intuit names no lag, so what any feed here allows for one.
	const OVERLAP: Duration = ModifiedFeed::<()>::OVERLAP;

	/// Read one changed record, an unreadable one parked beside its id.
	fn read(
		resource: QuickBooksResource,
		prefix: &str,
		record: Json,
	) -> Result<(Change, Option<Timestamp>)> {
		let item = record["Id"]
			.as_str()
			.map(|id| format!("{prefix}:{id}"))
			.ok_or_else(|| bevyhow!("a changed record has no id"))?;
		let held = match serde_json::from_value::<WireChanged>(record) {
			Ok(held) => held,
			Err(err) => {
				return (
					Change::unread(resource.as_str(), item, err.to_string()),
					None,
				)
					.xok();
			}
		};
		let updated = held.meta_data.last_updated_time.0;
		// times being kept by the second, its version tells two within one
		// apart
		let version = format!(
			"{}.{}",
			updated.millis(),
			held.sync_token.unwrap_or_default()
		);
		let mut change =
			Change::changed(resource.as_str(), item.clone(), version);
		if held.status.is_some_and(|status| status == "Deleted") {
			change.event = ChangeEvent::Removed { item: item.into() };
		}
		(change, Some(updated)).xok()
	}
}

impl ChangeFeedProvider for QuickBooksFeed {
	fn lacks(&self, ability: ChangeAbility) -> Option<&'static str> {
		match ability {
			ChangeAbility::Removals
			| ChangeAbility::Lists
			| ChangeAbility::PollsBesideHook => None,
			ChangeAbility::Acknowledges | ChangeAbility::Waits => {
				Some("change data capture is only asked")
			}
		}
	}
	fn resource(&self) -> SmolStr { self.resource.as_str().into() }
	fn scope(&self) -> Reply<SmolStr> {
		FeedScope::Tenant(self.company.tenant.clone()).get()
	}
	/// 8,640 calls a month for each, of the 500,000 the free tier has.
	fn interval(&self) -> Duration { Duration::from_secs(5 * 60) }
	/// The 30 days QuickBooks looks back, less one.
	fn retention(&self) -> Option<Duration> {
		Some(Duration::from_secs(29 * 24 * 60 * 60))
	}

	fn start(&self) -> Reply<ChangeCursor> {
		Box::pin(async {
			ChangeCursor::new(Timestamp::now().millis().to_string()).xok()
		})
	}

	fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
		let (company, resource) = (self.company.clone(), self.resource);
		Box::pin(async move {
			// 1. everything since, less the overlap
			let seen = cursor
				.as_str()
				.parse::<i64>()
				.map(Timestamp::from_millis)
				.map_err(|_| bevyhow!("`{}` is no time", cursor.as_str()))?;
			let entities = resource.lists().map(|(entity, _)| entity).join(",");
			let request = Request::get("cdc")
				.with_param("entities", &entities)
				.with_param(
					"changedSince",
					&(seen - Self::OVERLAP).format_iso8601_secs(),
				)
				.with_param("minorversion", QuickBooks::MINOR_VERSION);
			let reply = company
				.api
				.send("list changes", request, Resend::Safe)
				.await?
				.json::<CaptureReply>()?;
			let records = reply
				.responses
				.into_iter()
				.flat_map(|response| response.queries)
				.flat_map(|mut query| {
					resource
						.lists()
						.into_iter()
						.filter_map(|(entity, prefix)| {
							Some((prefix, query.remove(entity)?))
						})
						.collect::<Vec<_>>()
				})
				.map(|(prefix, records)| {
					(prefix, serde_json::from_value::<Vec<Json>>(records)?)
						.xok()
				})
				.collect::<Result<Vec<_>>>()?;
			// 2. an answer that is full left some out, and says not which
			let count = records
				.iter()
				.map(|(_, records)| records.len())
				.sum::<usize>();
			if count >= Self::MOST {
				return ChangePoll::Expired.xok();
			}
			// 3. each change, and the newest time among them
			let mut newest = seen;
			let mut changes = Vec::with_capacity(count);
			for (prefix, records) in records {
				for record in records {
					let (change, updated) =
						Self::read(resource, prefix, record)?;
					newest = newest.max(updated.unwrap_or(newest));
					changes.push(change);
				}
			}
			// a clock that runs ahead would pass what comes next
			let newest = newest.min(Timestamp::now()).max(seen);
			ChangePoll::last(
				changes,
				ChangeCursor::new(newest.millis().to_string()),
			)
			.xok()
		})
	}

	/// One list after the other, a page naming the list it is of.
	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<SmolStr>> {
		let (company, resource) = (self.company.clone(), self.resource);
		Box::pin(async move {
			let lists = resource.lists();
			let (index, page) = match &page {
				None => (0, None),
				Some(page) => page
					.as_str()
					.split_once(':')
					.and_then(|(prefix, position)| {
						let index =
							lists.iter().position(|list| list.1 == prefix)?;
						Some((index, Some(PageCursor::new(position))))
					})
					.ok_or_else(|| {
						bevyhow!("`{}` names no list", page.as_str())
					})?,
			};
			let (entity, prefix) = lists[index];
			let query = match resource {
				QuickBooksResource::Invoices => Query::new(entity),
				QuickBooksResource::Contacts => {
					Query::new(entity).with_inactive()
				}
			};
			let held = company
				.query::<WireChanged>("list everything", &query, page)
				.await?;
			Paged {
				items: held
					.items
					.into_iter()
					.map(|held| format!("{prefix}:{}", held.id).into())
					.collect(),
				next: match held.next {
					Some(next) => Some(PageCursor::new(format!(
						"{prefix}:{}",
						next.as_str()
					))),
					None => lists.get(index + 1).map(|(_, prefix)| {
						PageCursor::new(format!("{prefix}:1"))
					}),
				},
			}
			.xok()
		})
	}
}
