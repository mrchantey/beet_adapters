//! What has changed in the shop of a [`ShopifyClient`], asked for by modified
//! time.
use crate::documents;
use crate::newsletter::*;
use crate::payments::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// What [`Shopify`] watches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShopifyResource {
	/// Each item a [`CatalogProductId`].
	Catalog,
	/// Each item an [`OrderId`].
	Orders,
	/// Each item a [`PaymentId`], told of again whenever its order changes.
	Payments,
	/// Each item a [`ContactId`].
	Contacts,
	/// Each a [`ChangedSubscription`], told of again whenever its customer
	/// changes.
	Subscriptions,
}

impl ShopifyResource {
	pub const ALL: [Self; 5] = [
		Self::Catalog,
		Self::Orders,
		Self::Payments,
		Self::Contacts,
		Self::Subscriptions,
	];

	pub fn as_str(&self) -> &'static str {
		match self {
			Self::Catalog => "catalog",
			Self::Orders => "orders",
			Self::Payments => "payments",
			Self::Contacts => "contacts",
			Self::Subscriptions => "subscriptions",
		}
	}
}

#[derive(Deserialize)]
struct WireChangedProducts {
	products: Connection<WireChanged>,
}

#[derive(Deserialize)]
struct WireChangedOrders {
	orders: Connection<WireChanged>,
}

#[derive(Deserialize)]
struct WireChangedPayments {
	orders: Connection<WireOrderSteps>,
}

#[derive(Deserialize)]
struct WireOrderSteps {
	#[serde(flatten)]
	order: WireChanged,
	transactions: Vec<WireStep>,
}

impl ShopifyClient {
	/// Twenty points or fewer for each resource, of the hundred a second that
	/// come back.
	const INTERVAL: Duration = Duration::from_secs(5 * 60);

	/// A feed of `resource`, `ask` answering a page of what changed.
	fn feed<T, F, A>(
		&self,
		resource: ShopifyResource,
		lists_all: bool,
		ask: F,
	) -> impl ChangeFeedProvider + use<T, F, A>
	where
		T: ModifiedEntry,
		F: 'static
			+ Clone
			+ Send
			+ Sync
			+ Fn(Self, Option<Timestamp>, Option<PageCursor>) -> A,
		A: 'static + Send + Future<Output = Result<Paged<T>>>,
	{
		let this = self.clone();
		ModifiedFeed {
			product: self.shared(),
			resource: resource.as_str().into(),
			scope: FeedScope::Account(self.account.clone()),
			interval: Self::INTERVAL,
			overlap: ModifiedFeed::<()>::OVERLAP,
			ask: move |since, page| {
				let asked = ask(this.clone(), since, page);
				Box::pin(async move {
					asked.await.map_err(|err| {
						// closed or unpaid, as its `402` says too
						WatchEnded::by(err, |failure| {
							failure.code == ShopifyReader::INACTIVE
						})
					})
				}) as Reply<_>
			},
			lists_all,
		}
	}

	/// The variables of a list by when its items changed.
	fn changed(
		query: impl Into<String>,
		since: Option<Timestamp>,
		page: Option<&PageCursor>,
	) -> Value {
		let query = query.into();
		value!({
			"query": match since {
				Some(since) => {
					format!("{query} {}", ShopifyQuery::since(since))
				}
				None => query,
			},
			"after": PageInfo::after(page),
		})
	}

	fn item(item: WireChanged) -> Result<ModifiedItem> {
		ModifiedItem {
			id: Gid::read(&item.id)?,
			modified: item.updated_at,
		}
		.xok()
	}

	/// The products, one removed being told by the hook alone.
	pub(crate) fn changed_products(&self) -> impl ChangeFeedProvider + use<> {
		self.feed(
			ShopifyResource::Catalog,
			true,
			|this: Self, since, page: Option<PageCursor>| async move {
				this.graph
					.read::<WireChangedProducts>(
						documents::LIST_CHANGED_PRODUCTS,
						Self::changed(Self::EVERY_STATUS, since, page.as_ref()),
					)
					.await?
					.products
					.paged(Self::item)
			},
		)
	}

	/// The orders the app may read, none made more than 60 days ago without
	/// [`EVERY_ORDER`](Self::EVERY_ORDER).
	pub(crate) fn changed_orders(&self) -> impl ChangeFeedProvider + use<> {
		self.feed(
			ShopifyResource::Orders,
			false,
			|this: Self, since, page: Option<PageCursor>| async move {
				this.graph
					.read::<WireChangedOrders>(
						documents::LIST_CHANGED_ORDERS,
						Self::changed("", since, page.as_ref()),
					)
					.await?
					.orders
					.paged(Self::item)
			},
		)
	}

	/// Every payment of each order that changed, a payment telling no time of
	/// its own.
	pub(crate) fn changed_payments(&self) -> impl ChangeFeedProvider + use<> {
		self.feed(
			ShopifyResource::Payments,
			false,
			|this: Self, since, page: Option<PageCursor>| async move {
				let orders = this
					.graph
					.read::<WireChangedPayments>(
						documents::LIST_CHANGED_PAYMENTS,
						Self::changed("", since, page.as_ref()),
					)
					.await?
					.orders;
				let next = orders.page_info.next();
				let mut items = Vec::new();
				for WireOrderSteps {
					order,
					transactions,
				} in orders.nodes
				{
					items.extend(
						Self::payment_ids(&order.id, &transactions)?
							.into_iter()
							.map(|payment| ModifiedItem {
								id: payment.as_str().into(),
								modified: order.updated_at,
							}),
					);
				}
				Paged { items, next }.xok()
			},
		)
	}

	/// The customers, one removed being told by the hook alone.
	pub(crate) fn changed_contacts(&self) -> impl ChangeFeedProvider + use<> {
		self.feed(
			ShopifyResource::Contacts,
			true,
			|this: Self, since, page: Option<PageCursor>| async move {
				let answer = this.changed_customers(page.as_ref()).await?;
				let page =
					Self::changed_since(since, answer.customers, |customer| {
						customer.updated_at
					});
				Paged {
					next: page.next,
					items: page
						.items
						.into_iter()
						.map(|customer| {
							ModifiedItem {
								id: Gid::read(customer.gid())?,
								modified: customer.updated_at,
							}
							.xok()
						})
						.collect::<Result<_>>()?,
				}
				.xok()
			},
		)
	}

	/// By when a customer changed, since their consent may be dated long
	/// before it was written.
	pub(crate) fn changed_subscriptions(
		&self,
	) -> impl ChangeFeedProvider + use<> {
		self.feed(
			ShopifyResource::Subscriptions,
			true,
			|this: Self, since, page: Option<PageCursor>| async move {
				let answer = this.changed_customers(page.as_ref()).await?;
				let audience = answer.audience()?;
				let page =
					Self::changed_since(since, answer.customers, |customer| {
						customer.updated_at
					});
				Paged {
					next: page.next,
					items: page
						.items
						.into_iter()
						.filter_map(|customer| {
							let changed = customer.updated_at;
							ChangedSubscription {
								audience: audience.clone(),
								email: customer.read()?.email,
								changed,
							}
							.xsome()
						})
						.collect(),
				}
				.xok()
			},
		)
	}

	/// A page of the customers, the last to change first.
	async fn changed_customers(
		&self,
		page: Option<&PageCursor>,
	) -> Result<WireSubscribers> {
		self.graph
			.read(
				documents::LIST_CHANGED_CUSTOMERS,
				value!({ "after": PageInfo::after(page) }),
			)
			.await
	}
}
