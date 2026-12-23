# beet_adapters_squarespace

The store and the people of one Squarespace site: what it sells through the `catalog/` verbs, what was bought through `orders/`, what was paid through `payments/`, who it knows through `contacts/`, and who may be mailed through `newsletter/`. An independent project, neither made nor endorsed by Squarespace.

State: `mocked`. Every verb is tested against a mock written from the published reference of Squarespace's Commerce APIs. None has been run against a real site.

```bsx
<SquarespaceAccount bx:ref="site" name="site" secret="SITE_SQUARESPACE"/>
<Squarespace account=$entity:site verbs=["catalog", "orders", "payments"] watch=["orders"]/>
```

## Setup

1. The site is on a plan that has API keys. Squarespace's [pricing page](https://www.squarespace.com/pricing) says which do.
2. In the site, under Settings, Advanced, Developer API Keys, [generate a key](https://developers.squarespace.com/commerce-apis/authentication-and-permissions) with the permissions below. It is shown once, and what it may do is fixed as it is made.
3. Keep it as the secret the account's `secret` names.
4. `accounts/check site` reads the site with it.

### Permissions

Nothing tells what a key may do, so a check cannot either. A call it may not make is refused by name.

| verbs and feeds | permissions |
|---|---|
| `catalog/` | Products, Read Only |
| `squarespace/stock` | Inventory, Read Only |
| `orders/` | Orders, Read Only |
| `payments/` | Transactions and Orders, Read Only |
| `contacts/{list,get,find}`, `newsletter/{audiences,subscriptions,subscription}`, `subscriptions` | Contacts, Read Only |
| `contacts/{create,update}`, `newsletter/{subscribe,unsubscribe}` | Contacts, Read and Write |

### Changes

Squarespace refuses its webhooks to a key, so each feed is polled: `catalog`, `orders` and `payments` every five minutes, and `subscriptions` every hour, or as `every` says. What is removed is told by none of them.

- `subscriptions` reads every contact, a thousand of them being four calls, since only who joined can be asked for by when, and who left cannot.
- `contacts` has no feed: a contact says when it was made, and never when it changed.

## Its own verb

- `squarespace/stock/<variant>` is how many of a variant there are to sell, its `available` being `null` where it never runs out. It is `null` for what the site does not count, ie a gift card, a download or no such variant.

## Terms worth knowing

- A site is asked at most 300 times a minute, which this holds to, and one past it is refused for a minute. Another program with a key of the same site is counted beside it.
- Squarespace's [developer terms](https://developers.squarespace.com/commerce-apis/faq) want a published integration to say that Squarespace does not endorse it.

## What it lacks

- `payments/refund`: no call gives money back. A person does in the site's orders panel, and what they gave back there is read.
- `payments/create-link`: a link to pay is made in the site itself.
- `contacts/updated`, and a contact's custom fields, display name and company, which are refused rather than dropped.
- A repeated `contacts/create` that is known for one. An address is one contact's alone, so the repeat is refused as taken.
- `newsletter/campaigns` and `newsletter/campaign-report`: no API tells of Squarespace's email campaigns.
- Articles. No API reads or writes a page or a blog, and publishing by driving the site itself waits on Beet.

## What it does not promise

- A download is its own one variant, under the product's id. A product is offered where it is visible and the store page it is on is enabled.
- A price is what is paid now, the sale's while there is one.
- An order is `Refunded` once all of it was given back, and `PartlyRefunded` before, where Squarespace says the same of both.
- A payment is named by its document and itself, `<document>:<payment>`, since Squarespace reads one only through the order or donation it is of. One of a payment plan is there once it was taken, and one only held is not there at all.
- Whether a payment was a test is told by its order, which `payments/` reads for each. A donation has none, so one made in test mode is told from no other.
- A refund made in the payment gateway, and not in Squarespace, is not known to it.
- A donation is a payment and no order.
- `contacts/` holds everyone the site knows: who bought, gave, has an account or joined a mailing list. A phone number is read from the address they have things sent to, and is not written, since an address needs a country.
- One made without a name has a blank one, and speaks the site's language.
- The one audience is the site. Who joined and left stays left: `newsletter/subscribe` refuses to bring them back. Someone it adds is subscribed at once, whatever confirmation the site's own forms ask, and the site counts them apart from who joined there.

## Where it runs

On native and on wasm. A key is for a server: a page should never hold it.

## Examples

- [`store.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/squarespace/examples/store.bsx), what is sold, bought and paid, and what has changed
- [`people.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/squarespace/examples/people.bsx), the contacts and the newsletter as commands

```sh
just cli --entry=crates/squarespace/examples/store.bsx orders/list --since=2026-12-01
```
