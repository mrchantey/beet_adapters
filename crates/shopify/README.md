# beet_adapters_shopify

The products, orders, payments and customers of a Shopify shop, and who of them agreed to its newsletter: what it sells through the `catalog/` verbs, what was bought through `orders/`, what was paid and refunds through `payments/`, its customers through `contacts/` and their consent through `newsletter/`. An independent project, neither made nor endorsed by Shopify.

State: `mocked`. Every verb is tested against a mock written from Shopify's published reference, and every query and mutation was checked against its published schema. None has been run against a real shop.

```bsx
<ShopifyAccount bx:ref="shop" name="shop" shop="wren-hill" client_id="your-client-id" secret="SHOP_SHOPIFY"/>
<Shopify account=$entity:shop verbs=["catalog", "orders", "payments"] watch=["orders"]/>
```

## Setup

1. In the [Dev Dashboard](https://shopify.dev/docs/apps/build/dev-dashboard/create-apps-using-dev-dashboard), of the organization the shop belongs to, create an app with the scopes below for the verbs mounted, and no others. Release it, then install it on the shop.
2. Name the shop as it stands before `.myshopify.com`, and the app's client id, in `<ShopifyAccount/>`.
3. Keep the app's client secret as the secret the account's `secret` names. A token is traded for it each day, and it proves each webhook.
4. `accounts/check shop` says which shop it is.
5. Orders, payments, customers and the newsletter are [protected customer data](https://shopify.dev/docs/apps/launch/protected-customer-data), so ask for access to it in the Dev Dashboard. To read a customer or an order's buyer, ask for each of name, email and phone by itself too.

Where no token is given, Shopify's reason is one of these:

- `shop_not_permitted`: the app and the shop are in different organizations. An app trades its secret for a token in its own organization's shops alone.
- `app_not_installed`: the app is not installed on this shop.
- `application_cannot_be_found`: no app has this client id.

### Scopes

As [Shopify names them](https://shopify.dev/docs/api/usage/access-scopes). A `write_` scope reads too.

| verbs | scopes |
|---|---|
| `catalog/{list,get}`, `watch=["catalog"]` | `read_products` |
| `shopify/stock` | `read_products`, `read_inventory` and `read_locations` |
| `orders/{list,get}`, `watch=["orders"]` | `read_orders` |
| `payments/{list,get}`, `watch=["payments"]` | `read_orders` |
| `payments/refund` | `write_orders` |
| `contacts/{list,get,find,updated}`, `newsletter/{audiences,subscription,subscriptions}` | `read_customers` |
| `watch=["contacts", "subscriptions"]` | `read_customers` |
| `contacts/{create,update}`, `newsletter/{subscribe,unsubscribe}` | `write_customers` |

An order made more than 60 days ago is answered only to an app with `read_all_orders` beside `read_orders`, which Shopify grants on request.

### Webhooks

Each feed is polled every five minutes, or as `every` says. To hear at once, serve `changes/hook/shopify` at a public address and run `changes/register`, which subscribes to the resources watched and asks for ids and times alone, never a name or an address. A delivery wakes its feed, which reads what changed. A product or a customer that was deleted is told by its webhook and by nothing else.

## Its own verb

- `shopify/stock/<variant>` is how many of a variant each location has to sell, which is below zero where it was oversold. It is `null` for no such variant, and an error for one the shop does not count.

## Terms worth knowing

- What the API answers may not train a model without consent: [API terms](https://www.shopify.com/legal/api-terms).
- Reads are metered by [points](https://shopify.dev/docs/apps/build/apis/graphql-admin/rate-limits), 100 a second on a standard plan and more on a larger one. The dearest page here takes some 100.
- The API's version is pinned, `2026-10`. Shopify keeps one for a year, then answers with the oldest it still has, which is warned of.

## What it lacks

- `payments/list` by time: Shopify lists a payment beneath its order alone. Ask by `--order`, or watch the `payments`.
- `payments/create-link`: it has no link to be paid at but a draft order's invoice, which is an order.
- `newsletter/campaigns` and `newsletter/campaign-report`: the API answers only what an app recorded of its own marketing, and nothing of what Shopify Messaging mailed.
- A repeated `contacts/create` that is known for one. The address and the number are each one customer's alone, so the repeat is refused as taken, and a customer with neither may be made twice.
- A customer's display name and company, which Shopify works out for itself. Each is refused.

## What it does not promise

- An order's total is in the money its buyer was shown, which may be another than the shop's.
- An authorization and what was captured of it are one payment, its amount what was captured, less any change given in cash. An order nothing was paid for has none.
- A refund that names no payment, as some imports have, is counted where the order has one payment and left out where it has several.
- `payments/refund` returns money. It restocks nothing and mails nobody. Of a payment captured in parts it is taken from the first of them first, and where Shopify takes only some of it, the answer is what was taken.
- An order older than 60 days that changes is in no feed without `read_all_orders`, and Shopify does not say so.
- A buyer's name and address are unknown where the app is not allowed them. A customer's are an error instead.
- Custom fields are metafields, named `<namespace>.<key>`. One that has no value and no definition yet is made of the kind its value is: text, a whole number, a decimal, true or false, or JSON.
- `newsletter/subscribe` claims a single opt in, and Shopify mails no confirmation. Whether the shop asks for a double one at its checkout is not told.
- Shopify's search may be a few seconds behind. `contacts/find` and the newsletter read an address directly instead.

## Where it runs

On native and on wasm. The client secret is for a server: a page should never hold it.

## Examples

- [`catalog.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/shopify/examples/catalog.bsx), what is sold and how many of it there are, and what has changed
- [`orders.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/shopify/examples/orders.bsx), orders, how each was paid, and refunds as commands
- [`customers.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/shopify/examples/customers.bsx), the customers as commands, and who agreed to the newsletter

```sh
just cli --entry=crates/shopify/examples/orders.bsx orders/list --since=2026-12-01
```
