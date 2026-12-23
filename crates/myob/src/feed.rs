//! What has changed in a [`MyobCompanyFile`], asked for by modified time.
use crate::product::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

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

	/// By the lists of every layout, which leave out the lines.
	async fn changed_invoices(
		&self,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Result<Paged<ModifiedItem>> {
		let sides = [&MyobLedger::SALES, &MyobLedger::PURCHASES];
		let filter = since.map(|since| Self::since(since, Some("Date")));
		let (page, at) = self
			.page::<WireInvoice>(
				"list changed invoices",
				&sides.map(|side| side.documents),
				filter.as_deref(),
				page,
			)
			.await?;
		let direction = sides[at].direction;
		Paged {
			items: page
				.items
				.into_iter()
				.map(|held| {
					ModifiedItem {
						modified: held.updated(),
						id: InvoiceRef {
							direction,
							id: InvoiceId::parse(&held.uid)?,
						}
						.to_string()
						.into(),
					}
					.xok()
				})
				.collect::<Result<Vec<_>>>()?,
			next: page.next,
		}
		.xok()
	}

	async fn changed_contacts(
		&self,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Result<Paged<ModifiedItem>> {
		let filter = since.map(|since| Self::since(since, None));
		let (page, _) = self
			.page::<WireContact>(
				"list changed contacts",
				&[MyobLedger::SALES.contacts],
				filter.as_deref(),
				page,
			)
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
