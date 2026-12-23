# beet_adapters_stripe

The payments, catalog and customers of a Stripe account: what was paid, refunds and payment links through the `payments/` verbs, its products and prices through `catalog/`, its customers through `contacts/`. An independent project, neither made nor endorsed by Stripe.

State: `mocked`. Every verb is tested against a mock written from Stripe's published reference and schema, and none has been run against a real account.

```bsx
<StripeAccount bx:ref="shop" name="shop" secret="SHOP_STRIPE"/>
<Stripe account=$entity:shop verbs=["payments", "catalog", "contacts"] watch=["payments"]/>
```

## Setup

1. At [dashboard.stripe.com/apikeys](https://dashboard.stripe.com/apikeys), create a restricted key with the permissions below for the verbs mounted, and no others. A sandbox has keys of its own, and is where to begin.
2. Keep it as the secret the account's `secret` names. It begins `rk_`. A key that may do anything, `sk_`, is refused before it is sent.
3. `accounts/check shop` says which account it is of, where the key may read that.

### Permissions

As the [permissions reference](https://docs.stripe.com/keys/permissions-reference) names them:

| verbs | permissions |
|---|---|
| `payments/{list,get}`, `stripe/payment` | `payment_intent_read` and `charge_read` |
| `payments/refund` | those and `charge_write` |
| `payments/create-link` | `payment_links_write` |
| `catalog/{list,get}` | `product_read` and `plan_read` |
| `contacts/{list,get,find}` | `customer_read` |
| `contacts/{create,update}` | `customer_write` |
| `watch=["payments"]` | `event_read` and `payment_intent_read` |
| `watch=["catalog"]` | `event_read` and `product_read` |
| `watch=["contacts"]` | `event_read` and `customer_read` |
| `changes/register` | `webhook_write` |

Stripe does not say what a key may do until it is used, so a missing permission is told by the first verb to need it.

### Webhooks

Each feed is polled every hour, or as `every` says. To hear at once, serve `changes/hook/stripe` at a public address and either:

- make an endpoint for that address in the Dashboard, choosing the events of the resources watched, and name its signing secret as the account's `hook_secret`. This is what Stripe recommends.
- or run `changes/register`, which makes the endpoint and keeps its secret. Its permission also reads every event of the account, whatever else the key may read.

What is both delivered and polled is told once.

## Its own verb

- `stripe/payment/<payment>` is one payment as Stripe has it: its method, its metadata and why it was declined. The `client_secret` its buyer pays by is left out.

A payment link's `reference` is kept as the metadata `reference` of the link and of each payment made through it, where this verb shows it.

## Terms worth knowing

- Stripe asks that software its users set up by hand take restricted keys alone, and say which permissions they need: [Migrate a plugin](https://docs.stripe.com/stripe-apps/plugins/decide-migration).
- A refund may need a reviewer's [approval](https://docs.stripe.com/account/approvals), as one asked with a key tagged for an AI agent does by default. It is then answered as of unknown outcome, and Stripe makes it once approved, so do not repay the buyer another way meanwhile. A request not approved in 14 days expires.
- An account may read at least 10,000 times a month, and more as it takes more payments: [rate limits](https://docs.stripe.com/rate-limits#api-read-request-allocations). Three feeds polled hourly are some 2,200 of them. `catalog/list` reads once for each product beside once a page.

## What it lacks

- `payments/list --order`: Stripe keeps no orders. Its search finds a payment by its metadata, but not one of the last minute, which would be left out without a word.
- `catalog/list --since`: a product is listed by when it was made, and never by when it changed. Watch the `catalog`.
- `contacts/updated`: likewise. Watch the `contacts`.
- A customer's given and family name: there is one `name`, which is the `display_name`. Neither is dropped without a word, each is refused.
- A custom field that is not text, metadata holding nothing else.

## What it does not promise

- A payment is a PaymentIntent. A charge made without one, by an older integration, is in no list, and its refund is no change.
- Money is told in the currencies [Stripe's table](https://docs.stripe.com/currencies) says how to write. One of three decimal places, ie the Kuwaiti dinar, is not among them, so a payment in it is refused and a price in it is `unknown`, neither guessed at.
- A price by the month, by the tier, by the package or of a part of a cent is `unknown`, with what it is in words, there being no one amount to pay. One the buyer chooses is entered at the sale.
- A repeated write happens once for a day, as long as Stripe keeps its key. One Stripe refused after it began on it is answered the same for as long, whatever was put right meanwhile, unless it is asked as a new act.
- A refund Stripe took may still fail, up to 30 days later, where the buyer's bank turns it away. `watch=["payments"]` tells that its payment changed. Asked for again it is sent anew, though the bank may do the same, and Stripe suggests repaying the buyer some other way.
- An event is listed for 30 days. A feed not polled for so long says that it lapsed, and lists what there is.
- `contacts/find` sees a customer made in the last minute only by the case its address was given in or by lower case. In India, where Stripe has no search, it is refused.

## Where it runs

On native and on wasm. The key is for a server: a page should never hold it.

## Examples

- [`payments.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/stripe/examples/payments.bsx), payments, links and refunds as commands
- [`catalog.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/stripe/examples/catalog.bsx), the products and prices as commands, and what has changed
- [`contacts.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/stripe/examples/contacts.bsx), the customers as commands, and what has changed

```sh
just cli --entry=crates/stripe/examples/payments.bsx payments/list --since=2026-07-01
```
