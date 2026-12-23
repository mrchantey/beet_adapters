//! What has changed in a [`XeroOrganization`], asked for by modified time.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// What [`Xero`] watches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum XeroResource {
	/// Both directions, each item an [`InvoiceRef`].
	Invoices,
	/// Each item a [`ContactId`].
	Contacts,
}

impl XeroResource {
	pub const ALL: [Self; 2] = [Self::Invoices, Self::Contacts];

	pub fn as_str(&self) -> &'static str {
		match self {
			Self::Invoices => "invoices",
			Self::Contacts => "contacts",
		}
	}
}

impl XeroOrganization {
	/// The changes of `resource`. A void and an archive are changes like any
	/// other, and nothing in Xero's books is ever gone.
	pub(crate) fn feed(
		&self,
		resource: XeroResource,
	) -> impl ChangeFeedProvider + use<> {
		let this = self.clone();
		ModifiedFeed {
			product: self.shared(),
			resource: resource.as_str().into(),
			scope: FeedScope::Tenant(self.tenant.clone()),
			// 48 calls a day for each, of the 1,000 an app has at least
			interval: Duration::from_secs(30 * 60),
			overlap: ModifiedFeed::<()>::OVERLAP,
			ask: move |since, page| {
				let this = this.clone();
				Box::pin(async move {
					match resource {
						XeroResource::Invoices => {
							this.changed_invoices(since, page).await
						}
						XeroResource::Contacts => {
							this.changed_contacts(since, page).await
						}
					}
				}) as Reply<_>
			},
			lists_all: true,
		}
	}

	async fn changed_invoices(
		&self,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Result<Paged<ModifiedItem>> {
		let request = Self::listing("Invoices", page.as_ref())
			.with_param("summaryOnly", "true");
		let request = Self::modified_since(request, since);
		let response = self
			.api
			.send("list changed invoices", request, Resend::Safe)
			.await?;
		WireReply::<WireChangedInvoice>::read(&response)?.paged(|held| {
			let Some(direction) = WireInvoice::direction(&held.kind) else {
				return None.xok();
			};
			let invoice = InvoiceRef {
				direction,
				id: InvoiceId::parse(&held.invoice_id)?,
			};
			ModifiedItem {
				id: invoice.to_string().into(),
				modified: held.updated.0,
			}
			.xsome()
			.xok()
		})
	}

	async fn changed_contacts(
		&self,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Result<Paged<ModifiedItem>> {
		let request = Self::listing("Contacts", page.as_ref())
			.with_param("includeArchived", "true")
			.with_param("summaryOnly", "true");
		let request = Self::modified_since(request, since);
		let response = self
			.api
			.send("list changed contacts", request, Resend::Safe)
			.await?;
		WireReply::<WireContact>::read(&response)?.paged(|held| {
			ModifiedItem {
				modified: held
					.updated
					.ok_or_else(|| {
						bevyhow!(
							"Xero dates every contact, and not one of these"
						)
					})?
					.0,
				id: held.contact_id.into(),
			}
			.xsome()
			.xok()
		})
	}
}
