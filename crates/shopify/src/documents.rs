//! What is asked of the
//! [GraphQL Admin API](https://shopify.dev/docs/api/admin-graphql/2026-10), a
//! document for each operation.
//!
//! A page is as large as keeps its cost well under the
//! [thousand points](https://shopify.dev/docs/apps/build/apis/graphql-admin/rate-limits)
//! one query may ask.

macro_rules! money {
	() => {
		" { presentmentMoney { amount currencyCode } }"
	};
}

macro_rules! page_info {
	() => {
		" pageInfo { hasNextPage endCursor }"
	};
}

// ---- the shop ----

pub const READ_SHOP: &str = "query ReadShop { shop { id name } }";

// ---- products ----

macro_rules! product_fields {
	() => {
		concat!(
			" fragment ProductFields on Product {
				id title status updatedAt hasOnlyDefaultVariant
				variants(first: 20) { nodes { ...VariantFields }",
			page_info!(),
			" } }",
			variant_fields!()
		)
	};
}

macro_rules! variant_fields {
	() => {
		" fragment VariantFields on ProductVariant { id title sku price }"
	};
}

pub const LIST_PRODUCTS: &str = concat!(
	"query ListProducts($query: String, $after: String) {
		shop { currencyCode }
		products(first: 50, after: $after, sortKey: UPDATED_AT, query: $query) {
			nodes { ...ProductFields }",
	page_info!(),
	" } }",
	product_fields!()
);

pub const GET_PRODUCT: &str = concat!(
	"query GetProduct($id: ID!) {
		shop { currencyCode }
		product(id: $id) { ...ProductFields }
	}",
	product_fields!()
);

pub const LIST_VARIANTS: &str = concat!(
	"query ListVariants($id: ID!, $after: String) {
		product(id: $id) {
			variants(first: 250, after: $after) { nodes { ...VariantFields }",
	page_info!(),
	" } } }",
	variant_fields!()
);

pub const LIST_CHANGED_PRODUCTS: &str = concat!(
	"query ListChangedProducts($query: String, $after: String) {
		products(first: 250, after: $after, sortKey: UPDATED_AT, query: $query) {
			nodes { id updatedAt }",
	page_info!(),
	" } }"
);

pub const READ_STOCK: &str = concat!(
	"query ReadStock($id: ID!, $after: String) {
		productVariant(id: $id) { inventoryItem {
			tracked
			inventoryLevels(first: 100, after: $after) {
				nodes {
					location { name }
					quantities(names: [\"available\"]) { quantity }
				}",
	page_info!(),
	" } } } }"
);

// ---- orders ----

macro_rules! line_fields {
	() => {
		" fragment LineFields on LineItem { name quantity variant { id } }"
	};
}

macro_rules! order_fields {
	() => {
		concat!(
			" fragment OrderFields on Order {
				id name createdAt updatedAt cancelledAt closedAt test email
				displayFinancialStatus
				totalPriceSet",
			money!(),
			" customer { id firstName lastName }
				lineItems(first: 20) { nodes { ...LineFields }",
			page_info!(),
			" } }",
			line_fields!()
		)
	};
}

pub const LIST_ORDERS: &str = concat!(
	"query ListOrders($query: String, $after: String) {
		orders(first: 50, after: $after, sortKey: UPDATED_AT, query: $query) {
			nodes { ...OrderFields }",
	page_info!(),
	" } }",
	order_fields!()
);

pub const GET_ORDER: &str = concat!(
	"query GetOrder($id: ID!) { order(id: $id) { ...OrderFields } }",
	order_fields!()
);

pub const LIST_LINES: &str = concat!(
	"query ListLines($id: ID!, $after: String) {
		order(id: $id) {
			lineItems(first: 250, after: $after) { nodes { ...LineFields }",
	page_info!(),
	" } } }",
	line_fields!()
);

pub const LIST_CHANGED_ORDERS: &str = concat!(
	"query ListChangedOrders($query: String, $after: String) {
		orders(first: 250, after: $after, sortKey: UPDATED_AT, query: $query) {
			nodes { id updatedAt }",
	page_info!(),
	" } }"
);

// ---- payments ----

/// Every transaction, since what it refunds may be any before it.
pub const GET_PAYMENTS: &str = concat!(
	"query GetPayments($id: ID!) {
		order(id: $id) {
			id email
			customer { id firstName lastName }
			transactions {
				id kind status createdAt gateway test
				amountSet",
	money!(),
	" parentTransaction { id }
			}
		}
	}"
);

pub const LIST_CHANGED_PAYMENTS: &str = concat!(
	"query ListChangedPayments($query: String, $after: String) {
		orders(first: 50, after: $after, sortKey: UPDATED_AT, query: $query) {
			nodes {
				id updatedAt
				transactions { id kind parentTransaction { id } }
			}",
	page_info!(),
	" } }"
);

macro_rules! refund_fields {
	() => {
		concat!(
			" fragment RefundFields on Refund {
				id
				totalRefundedSet",
			money!(),
			" transactions(first: 50) { nodes { status amountSet",
			money!(),
			" } } }"
		)
	};
}

/// The key is a day's, by
/// [idempotency](https://shopify.dev/docs/apps/build/apis/graphql-admin/implementing-idempotency).
pub const CREATE_REFUND: &str = concat!(
	"mutation CreateRefund($input: RefundInput!, $key: String!) {
		refundCreate(input: $input) @idempotent(key: $key) {
			refund { ...RefundFields }
			userErrors { field message }
		}
	}",
	refund_fields!()
);

pub const GET_REFUND: &str = concat!(
	"query GetRefund($id: ID!) { refund(id: $id) { ...RefundFields } }",
	refund_fields!()
);

// ---- customers ----

macro_rules! metafields {
	() => {
		concat!(
			" { nodes { namespace key type jsonValue }",
			page_info!(),
			" }"
		)
	};
}

macro_rules! customer_fields {
	() => {
		concat!(
			" fragment CustomerFields on Customer {
				id firstName lastName updatedAt
				defaultEmailAddress { emailAddress }
				defaultPhoneNumber { phoneNumber }
				metafields(first: 20)",
			metafields!(),
			" }"
		)
	};
}

pub const LIST_CUSTOMERS: &str = concat!(
	"query ListCustomers($after: String) {
		customers(first: 50, after: $after, sortKey: ID) {
			nodes { ...CustomerFields }",
	page_info!(),
	" } }",
	customer_fields!()
);

/// The last to change first, to be read as far back as is wanted: a filter by
/// `updated_at` is documented to match whole days.
pub const LIST_UPDATED_CUSTOMERS: &str = concat!(
	"query ListUpdatedCustomers($after: String) {
		customers(
			first: 50, after: $after, sortKey: UPDATED_AT, reverse: true
		) {
			nodes { ...CustomerFields }",
	page_info!(),
	" } }",
	customer_fields!()
);

pub const GET_CUSTOMER: &str = concat!(
	"query GetCustomer($id: ID!) { customer(id: $id) { ...CustomerFields } }",
	customer_fields!()
);

/// By the address as given, and by a search in any case, which may not know
/// one just made.
pub const FIND_CUSTOMERS: &str = concat!(
	"query FindCustomers($email: String!, $query: String!) {
		customerByIdentifier(identifier: { emailAddress: $email }) {
			...CustomerFields
		}
		customers(first: 10, query: $query) { nodes { ...CustomerFields } }
	}",
	customer_fields!()
);

pub const LIST_METAFIELDS: &str = concat!(
	"query ListMetafields($id: ID!, $after: String) {
		customer(id: $id) { metafields(first: 250, after: $after)",
	metafields!(),
	" } }"
);

/// The type each field already has, by a definition or by what holds it.
pub const READ_FIELD_TYPES: &str = concat!(
	"query ReadFieldTypes($after: String) {
		metafieldDefinitions(ownerType: CUSTOMER, first: 250, after: $after) {
			nodes { namespace key type { name } }",
	page_info!(),
	" } }"
);

pub const CREATE_CUSTOMER: &str = concat!(
	"mutation CreateCustomer($input: CustomerInput!) {
		customerCreate(input: $input) {
			customer { ...CustomerFields }
			userErrors { field message }
		}
	}",
	customer_fields!()
);

pub const UPDATE_CUSTOMER: &str = concat!(
	"mutation UpdateCustomer($input: CustomerInput!) {
		customerUpdate(input: $input) {
			customer { ...CustomerFields }
			userErrors { field message }
		}
	}",
	customer_fields!()
);

pub const DELETE_METAFIELDS: &str = "mutation DeleteMetafields(
		$metafields: [MetafieldIdentifierInput!]!
	) {
		metafieldsDelete(metafields: $metafields) {
			userErrors { field message }
		}
	}";

// ---- the newsletter ----

macro_rules! subscriber_fields {
	() => {
		" fragment SubscriberFields on Customer {
			id updatedAt
			defaultEmailAddress {
				emailAddress marketingState marketingUpdatedAt
			}
		}"
	};
}

pub const LIST_SUBSCRIBERS: &str = concat!(
	"query ListSubscribers($after: String) {
		shop { id }
		customers(first: 100, after: $after, sortKey: ID) {
			nodes { ...SubscriberFields }",
	page_info!(),
	" } }",
	subscriber_fields!()
);

pub const LIST_CHANGED_CUSTOMERS: &str = concat!(
	"query ListChangedCustomers($after: String) {
		shop { id }
		customers(
			first: 100, after: $after, sortKey: UPDATED_AT, reverse: true
		) {
			nodes { ...SubscriberFields }",
	page_info!(),
	" } }",
	subscriber_fields!()
);

/// As [`FIND_CUSTOMERS`].
pub const FIND_SUBSCRIBER: &str = concat!(
	"query FindSubscriber($email: String!, $query: String!) {
		shop { id }
		customerByIdentifier(identifier: { emailAddress: $email }) {
			...SubscriberFields
		}
		customers(first: 10, query: $query) { nodes { ...SubscriberFields } }
	}",
	subscriber_fields!()
);

pub const CREATE_SUBSCRIBER: &str = "mutation CreateSubscriber(
		$input: CustomerInput!
	) {
		customerCreate(input: $input) {
			customer { id }
			userErrors { field message }
		}
	}";

pub const UPDATE_CONSENT: &str = "mutation UpdateConsent(
		$input: CustomerEmailMarketingConsentUpdateInput!
	) {
		customerEmailMarketingConsentUpdate(input: $input) {
			customer { id }
			userErrors { field message }
		}
	}";

// ---- webhooks ----

pub const LIST_WEBHOOKS: &str = concat!(
	"query ListWebhooks($uri: String!, $after: String) {
		webhookSubscriptions(first: 100, after: $after, uri: $uri) {
			nodes { id topic uri }",
	page_info!(),
	" } }"
);

pub const CREATE_WEBHOOK: &str = "mutation CreateWebhook(
		$topic: WebhookSubscriptionTopic!
		$webhook: WebhookSubscriptionInput!
	) {
		webhookSubscriptionCreate(topic: $topic, webhookSubscription: $webhook) {
			webhookSubscription { id }
			userErrors { field message }
		}
	}";

pub const DELETE_WEBHOOK: &str = "mutation DeleteWebhook($id: ID!) {
		webhookSubscriptionDelete(id: $id) {
			deletedWebhookSubscriptionId
			userErrors { field message }
		}
	}";
