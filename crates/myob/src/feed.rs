//! What has changed in a [`MyobCompanyFile`], asked for by modified time.
use crate::product::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

/// What [`Myob`](crate::prelude::Myob) watches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MyobResource {
	/// Both directions, each item an [`InvoiceRef`].
	Invoices,
	/// The customers, each item a [`ContactId`].
	Contacts,
}

impl MyobResource {
	pub const ALL: [Self; 2] = [Self::Invoices, Self::Contacts];

	pub fn as_str(&self) -> &'static str {
		match self {
			Self::Invoices => "invoices",
			Self::Contacts => "contacts",
		}
	}
}

impl MyobCompanyFile {
	/// The changes of `resource`. One deleted is in no list and so is never
	/// told.
	pub(crate) fn feed(
		&self,
		resource: MyobResource,
	) -> impl ChangeFeedProvider + use<> {
		let this = self.clone();
		ModifiedFeed {
			product: self.shared(),
			resource: resource.as_str().into(),
			scope: FeedScope::Tenant(self.tenant.clone()),
			interval: Duration::from_secs(15 * 60),
			overlap: ModifiedFeed::<()>::OVERLAP,
			ask: move |since, page| {
				let this = this.clone();
				Box::pin(async move {
					match resource {
						MyobResource::Invoices => {
							this.changed_invoices(since, page).await
						}
						MyobResource::Contacts => {
							this.changed_contacts(since, page).await
						}
					}
				}) as Reply<_>
			},
			lists_all: true,
		}
	}

	/// By the lists of every layout, which leave out the lines. MYOB dates no
	/// change to a bill, so those `since` are the ones the journal has entered.
	async fn changed_invoices(
		&self,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Result<Paged<ModifiedItem>> {
		let sides = [&MyobLedger::SALES, &MyobLedger::PURCHASES];
		let lists = match since {
			None => sides.map(|side| MyobList::new(side.documents)),
			Some(since) => [
				MyobList::new(MyobLedger::SALES.documents)
					.with_filter(Self::since("LastModified", since)),
				MyobList::new("GeneralLedger/JournalTransaction").with_filter(
					format!(
						"JournalType eq 'Purchase' and {}",
						Self::since("DatePosted", since)
					),
				),
			],
		};
		let (page, index) = self
			.page::<Json>("list changed invoices", &lists, page)
			.await?;
		let direction = sides[index].direction;
		let mut items = Vec::with_capacity(page.items.len());
		for held in page.items {
			let (uid, modified) = match (direction, since) {
				(InvoiceDirection::Payable, Some(_)) => {
					let entry = serde_json::from_value::<WireJournal>(held)?;
					if entry.source_transaction.kind.as_deref() != Some("Bill")
					{
						continue;
					}
					(entry.source_transaction.uid, entry.date_posted.0)
				}
				_ => {
					let held = serde_json::from_value::<WireInvoice>(held)?;
					let updated = held.updated();
					(held.uid.into(), updated)
				}
			};
			items.push(ModifiedItem {
				modified,
				id: InvoiceRef {
					direction,
					id: InvoiceId::parse(&uid)?,
				}
				.to_string()
				.into(),
			});
		}
		Paged {
			items,
			next: page.next,
		}
		.xok()
	}

	async fn changed_contacts(
		&self,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Result<Paged<ModifiedItem>> {
		let list = MyobList {
			path: MyobLedger::SALES.contacts,
			filter: since.map(|since| Self::since("LastModified", since)),
		};
		let (page, _) = self
			.page::<WireContact>("list changed contacts", &[list], page)
			.await?;
		Paged {
			items: page
				.items
				.into_iter()
				.map(|held| ModifiedItem {
					id: MyobLedger::SALES.contact_id(&held.uid).into(),
					// a file upgraded holds some dated by nobody, which a poll
					// never answers
					modified: held
						.modified()
						.unwrap_or(Timestamp::from_millis(0)),
				})
				.collect(),
			next: page.next,
		}
		.xok()
	}
}
