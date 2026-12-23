# beet_adapters_paypal

The payments of a PayPal business account: what an order was paid, refunds and payment links through the `payments/` verbs, and the account's own history. An independent project, neither made nor endorsed by PayPal.

State: `mocked`. Every verb is tested against a mock written from the schemas and guides PayPal publishes, and none has been run against a real account or its sandbox.

```bsx
<PayPalAccount bx:ref="shop" name="shop" client_id="YOUR_CLIENT_ID" secret="SHOP_PAYPAL" is_sandbox=true/>
<PayPal account=$entity:shop verbs=["payments"] watch=["payments"]/>
```

## Setup

1. In the [developer dashboard](https://developer.paypal.com/dashboard/applications), make an app, or use the one that is there. The sandbox and the live account have apps of their own, and the sandbox is where to begin.
2. Under its features, keep those the verbs need, by the table below. A live app needs a business account.
3. Name the app's client id in `<PayPalAccount/>`, and keep its client secret as the secret the account's `secret` names. For real money take `is_sandbox` away.
4. `accounts/check shop` signs in with it.

### Permissions

PayPal grants an app what its features allow, and says so in each token. Each begins `https://uri.paypal.com/services/`:

| verbs | scopes |
|---|---|
| `payments/{list,get}` | `payments/payment/authcapture` |
| `payments/refund` | that and `payments/refund` |
| `payments/create-link` | `checkout/payment-resources` |
| `paypal/transactions` | `reporting/search/read`, the feature called Transaction Search, which may take some hours to reach an app |
| `watch=["payments"]`, `changes/{register,unregister}` | `payments/payment/authcapture` and `applications/webhooks` |

A payment is read with its order, which PayPal files under a scope, `payments/payment`, that the tokens it shows do not name. It is refused by PayPal, and not here, where an app may not.

### Webhooks

The feed is polled every hour, or as `every` says. To hear at once, serve `changes/hook/paypal` at a public address and either:

- run `changes/register`, which makes the webhook, or has the one at that address told of all that is watched, and remembers its id. An app may have ten.
- or add the webhook in the dashboard for the events that begin `PAYMENT.AUTHORIZATION`, `PAYMENT.CAPTURE` and `PAYMENT.REFUND`, and name its id as the account's `webhook_id`. It is no secret.

Each delivery is proven by asking PayPal whether it sent it, so one is answered only while PayPal can be reached. PayPal's simulator sends what it will not vouch for, which is refused. What is both delivered and polled is told once.

## Its own verb

- `paypal/transactions --since=2026-07-01 --until=2026-07-31` is what came in and went out of the account, however it was made: its amount, PayPal's fee, who it was from and [what kind it is](https://developer.paypal.com/reports/reference/t-codes/). It shows 31 days at most at a time, and three years back. It is up to three hours behind, and `complete_until` says how far it reaches.

## What it lacks

- `payments/list --since`: PayPal lists payments by time only as rows of that history. A payment of the last three hours would be left out without a word, and an authorization is no row of the balance. Its events name what is recent, but only what the same app was paid. `paypal/transactions` shows the rows for what they are.

## What it does not promise

- A payment is a capture, or an authorization with whatever was captured of it, whose id it keeps from the moment it is held. The id of a capture finds it too. One that was made by an older integration, a subscription or an invoice may have no order, so its buyer is not known, and its events are not among those watched.
- What was refunded is read from the order. A payment PayPal took back, ie for a chargeback, is refunded whole. One it says is refunded in part, with no order to say how much, is an error and not a guess.
- What was held and then taken in parts is refunded from one part at a time, the first with enough left. More than any one has is refused, with nothing sent.
- A repeated write happens once for six hours, as long as PayPal keeps the key of a payment link. Those of a refund are kept for longer.
- A refund PayPal took may still fail, ie where an eCheck does. `watch=["payments"]` tells that its payment changed, and asked for again it is sent anew.
- Forints and new Taiwan dollars are paid in whole amounts alone, [as PayPal has them](https://developer.paypal.com/reference/currency-codes/). A part of one is refused here.
- A payment link may be paid any number of times. Its `reference` is the `product_id` of what it sells, of 50 characters at most.
- An event is taken to be listed for 30 days, PayPal not saying how long. A feed not polled for so long says that it lapsed.
- PayPal [publishes no limit](https://developer.paypal.com/reference/guidelines/rate-limiting/) to how often it is asked. It is asked ten times a second at most.

## Where it runs

On native and on wasm. The secret is for a server: a page should never hold it.

## Examples

- [`payments.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/paypal/examples/payments.bsx), payments, links, refunds and the history as commands, and what has changed

```sh
just cli --entry=crates/paypal/examples/payments.bsx payments/get/<capture id>
```
