//! What has changed in a [`WooCommerceShop`].
use crate::contacts::*;
use crate::listing::*;
use crate::orders::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// What [`WooCommerce`] watches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WooCommerceResource {
	/// Each item a [`CatalogProductId`].
	Catalog,
	/// Each item an [`OrderId`].
	Orders,
	/// Each item a [`PaymentId`], told of whenever its order changes.
	Payments,
	/// Each item a [`ContactId`].
	Contacts,
}

impl WooCommerceResource {
	pub const ALL: [Self; 4] =
		[Self::Catalog, Self::Orders, Self::Payments, Self::Contacts];

	pub fn as_str(&self) -> &'static str {
		match self {
			Self::Catalog => "catalog",
			Self::Orders => "orders",
			Self::Payments => "payments",
			Self::Contacts => "contacts",
		}
	}
}

/// A product as a feed reads it.
#[derive(Deserialize)]
struct WireChangedProduct {
	id: u64,
	date_modified_gmt: WireTime,
}

impl TimedRow for WireChangedProduct {
	fn id(&self) -> u64 { self.id }
	fn time(&self, _: ListTime) -> Timestamp { self.date_modified_gmt.0 }
}

/// An order as a feed reads it.
#[derive(Deserialize)]
struct WireChangedOrder {
	id: u64,
	status: SmolStr,
	date_modified_gmt: WireTime,
	total: Decimal,
}

impl TimedRow for WireChangedOrder {
	fn id(&self) -> u64 { self.id }
	fn time(&self, _: ListTime) -> Timestamp { self.date_modified_gmt.0 }
}

impl WooCommerceShop {
	const INTERVAL: Duration = Duration::from_secs(5 * 60);
	/// Longer, a poll reading every customer there is.
	const CONTACTS_INTERVAL: Duration = Duration::from_secs(60 * 60);

	/// A feed of `resource`, `ask` answering a page of what changed. All of
	/// them list everything there is, what is in the trash being gone.
	fn feed<F, A>(
		&self,
		resource: WooCommerceResource,
		interval: Duration,
		ask: F,
	) -> impl ChangeFeedProvider + use<F, A>
	where
		F: 'static
			+ Clone
			+ Send
			+ Sync
			+ Fn(Self, Option<Timestamp>, Option<PageCursor>) -> A,
		A: 'static + Send + Future<Output = Result<Paged<ModifiedItem>>>,
	{
		let this = self.clone();
		ModifiedFeed {
			product: self.shared(),
			resource: resource.as_str().into(),
			scope: FeedScope::Known(self.site.clone()),
			interval,
			overlap: ModifiedFeed::<()>::OVERLAP,
			ask: move |since, page| {
				Box::pin(ask(this.clone(), since, page)) as Reply<_>
			},
			lists_all: true,
		}
	}

	/// The products, one whose variation alone changed being told by the hook.
	pub(crate) fn changed_products(&self) -> impl ChangeFeedProvider + use<> {
		self.feed(
			WooCommerceResource::Catalog,
			Self::INTERVAL,
			|this: Self, since, page: Option<PageCursor>| async move {
				this.by_time::<WireChangedProduct>(
					"list changed products",
					Request::get("products")
						.with_param("_fields", "id,date_modified_gmt")
						.with_param("status", "any"),
					ListTime::Changed,
					since,
					None,
					page.as_ref(),
				)
				.await?
				.map(|product| ModifiedItem {
					id: product.id.to_string().into(),
					modified: product.date_modified_gmt.0,
				})
				.xok()
			},
		)
	}

	pub(crate) fn changed_orders(&self) -> impl ChangeFeedProvider + use<> {
		self.feed(
			WooCommerceResource::Orders,
			Self::INTERVAL,
			|this: Self, since, page| {
				this.changed_orders_page(since, page, false)
			},
		)
	}

	pub(crate) fn changed_payments(&self) -> impl ChangeFeedProvider + use<> {
		self.feed(
			WooCommerceResource::Payments,
			Self::INTERVAL,
			|this: Self, since, page| {
				this.changed_orders_page(since, page, true)
			},
		)
	}

	/// Orders that changed, those with something to pay alone where
	/// `is_payments`.
	async fn changed_orders_page(
		self,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
		is_payments: bool,
	) -> Result<Paged<ModifiedItem>> {
		let orders = self
			.by_time::<WireChangedOrder>(
				"list changed orders",
				Request::get("orders")
					.with_param("_fields", "id,status,date_modified_gmt,total")
					.with_param("status", "any"),
				ListTime::Changed,
				since,
				None,
				page.as_ref(),
			)
			.await?;
		Paged {
			items: orders
				.items
				.into_iter()
				.filter(|order| {
					!is_payments
						|| WireOrder::is_owed(&order.status, order.total)
				})
				.map(|order| ModifiedItem {
					id: order.id.to_string().into(),
					modified: order.date_modified_gmt.0,
				})
				.collect(),
			next: orders.next,
		}
		.xok()
	}

	/// Every customer read, and those kept that changed, since no listing is
	/// by when.
	pub(crate) fn changed_contacts(&self) -> impl ChangeFeedProvider + use<> {
		self.feed(
			WooCommerceResource::Contacts,
			Self::CONTACTS_INTERVAL,
			|this: Self, since: Option<Timestamp>, page: Option<PageCursor>| async move {
				let page = Self::read_page(page.as_ref())?;
				let request = Request::get("customers")
					.with_param("_fields", WireChangedCustomer::FIELDS);
				let (customers, next) = this
					.by_number::<WireChangedCustomer>(
						"list changed customers",
						request,
						page,
					)
					.await?;
				Paged {
					items: customers
						.into_iter()
						.filter(|customer| {
							since
								.is_none_or(|since| customer.changed() >= since)
						})
						.map(|customer| ModifiedItem {
							id: customer.id.to_string().into(),
							modified: customer.changed(),
						})
						.collect(),
					next: next.map(Self::write_page),
				}
				.xok()
			},
		)
	}
}
