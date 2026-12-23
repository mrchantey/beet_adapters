//! [`MockWooCommerce`], one shop, and the suites run over it.
//!
//! Written from the
//! [reference](https://developer.woocommerce.com/docs/apis/rest-api/v3/) and
//! from the source it documents, which says what the reference leaves out, each
//! part below by the controller it is of:
//!
//! - what every listing and row has, by
//!   [`WC_REST_CRUD_Controller`](https://woocommerce.github.io/code-reference/classes/WC-REST-CRUD-Controller.html)
//! - orders by
//!   [`WC_REST_Orders_V2_Controller`](https://woocommerce.github.io/code-reference/classes/WC-REST-Orders-V2-Controller.html),
//!   and what gives money back,
//!   [`wc_create_refund`](https://woocommerce.github.io/code-reference/files/woocommerce-includes-wc-order-functions.html)
//! - customers by
//!   [`WC_REST_Customers_V1_Controller`](https://woocommerce.github.io/code-reference/classes/WC-REST-Customers-V1-Controller.html)
//!   and the one after it, which adds their meta data
//! - webhooks by
//!   [`WC_REST_Webhooks_V1_Controller`](https://woocommerce.github.io/code-reference/classes/WC-REST-Webhooks-V1-Controller.html),
//!   what they post by
//!   [`WC_Webhook`](https://woocommerce.github.io/code-reference/classes/WC-Webhook.html)
mod shop;
mod suites;
