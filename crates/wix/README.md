# beet_adapters_wix

One Wix site: its blog through the `articles/` verbs, what its forms were sent through `forms/`, what it sells through `catalog/`, what was bought through `orders/`, what was paid and given back through `payments/`, and who it knows through `contacts/`. An independent project, neither made nor endorsed by Wix.

State: `mocked`. Every verb is tested against a mock written from the published reference of Wix's REST APIs. None has been run against a real site.

```bsx
<WixAccount bx:ref="site" name="site" secret="SITE_WIX" site="6f3a1c52-0d4e-4b8a-9c71-2e5d8f60ab14"/>
<Wix account=$entity:site verbs=["articles", "orders", "payments"] watch=["orders"]/>
```

## Setup

1. As the owner of the account the site is in, open its [API keys](https://manage.wix.com/account/api-keys) and make one with the permissions below, for this site alone. Wix asks for a second factor, and shows the key once.
2. Keep it as the secret the account's `secret` names.
3. Give the account the site's id as its `site`, the part of its dashboard's address after `/dashboard/`.
4. `accounts/check site` reads the site with it.

### Permissions

Nothing tells what a key may do, so a check cannot either. A call it may not make is refused by name.

| verbs and feeds | permissions |
|---|---|
| `accounts/check` | Manage Your App |
| `articles/{list,get}`, `articles` | Read Blog, Read Draft Blog Posts |
| `articles/`, the rest | those, Manage Blog and Manage Ricos Document, with Manage Media Manager for pictures |
| `forms/{list,get}` | View Forms |
| `forms/{responses,response}`, `form-responses` | those and Manage form submissions |
| `catalog/`, on the older of Wix's catalogs | Read v3 catalog, Read Products, and Manage Products for hidden ones |
| `catalog/`, on the newer | Read v3 catalog, Read products in v3 catalog, and Product v3 read admin for hidden ones |
| `orders/`, `payments/` | Read Orders |
| `payments/refund` | Manage Orders |
| `contacts/`, `contacts` | Read Contacts, and Manage Contacts to write |

### Changes

Wix sends its webhooks to an app and not to a key, so each feed is polled every five minutes, or as `every` says: `articles`, `form-responses`, `catalog`, `orders`, `payments` and `contacts`. What is removed is told by none of them.

- `form-responses` is of every form of the site, each item named `<form>:<response>`.
- `payments` tells each payment of an order that changed, whatever changed of it.

## Articles

- A slug is lowercase letters, digits and dashes between words, at most 100 of them. Wix does not say what it makes of any other, so one is refused rather than changed.
- A slug a published post is at is refused as taken. One a draft is waiting with cannot be asked for, and Wix numbers the later of the two as it is published.
- A body is HTML of at most 30,000 characters, which Wix turns into its own rich text. What its editor has no part for is dropped by it unsaid.
- Changing a published article changes it for its readers at once, along with whatever was changed in the editor and not yet published.
- `articles/publish` of one already out changes nothing. Giving one that is out a later time is refused, since its readers would lose it until then.
- `articles/remove` moves it to the blog's trash, a published one first being taken from its readers.
- `author` on the tag is the id of the site's member an article is by. Wix's reference asks it of an app alone, so leave it out until the site refuses an article without one.

## Terms worth knowing

- A site is asked at most 200 times a minute, which this holds to, and one past it is refused for a minute. Another program asking of the same site is counted beside it.
- Wix's [terms for developers](https://dev.wix.com/docs/build-apps/launch-your-app/legal-and-security/wix-terms-of-use-policy) are written of an app, and want one to use what it reads of people only as it needs, and not to substantially replicate Wix's own products.

## What it lacks

- `payments/create-link`: a link to pay is of an order there is already, and none is made of a price alone.
- A repeated `payments/refund` that is known for one. Where the answer to a refund was lost, read the payment before sending it again.
- A repeated `contacts/create` that is known for one. An address or a number is one contact's alone, so the repeat is refused as taken.
- A contact's custom fields and display name, which are refused rather than dropped.
- Newsletters. An address can be marked subscribed as its contact is made, and no call this could find changes the mark after.

## What it does not promise

- A form's response is there once it is confirmed. One that waits for a person or a payment is not.
- A choice is answered by its label. An answer to a question the form no longer asks is kept as it came, under the question's own name.
- How Wix writes an uploaded file in a response is not in its reference. One with an address is read as a file, and any other is left as it came.
- A price is what is paid now, the sale's while there is one. A variant is `<product>:<variant>`, or on the older catalog the product's id where it has no options.
- A line of an order names its variant where the store's own catalog sold it. A booking's or a ticket's names none.
- An order is `Completed` once it is fulfilled or archived, and `Unplaced` while its buyer has not finished paying.
- `orders/list` tells an order by when it last changed, and `payments/list` finds a payment by its order's changes, so both reach back as far as the site does.
- A payment is named by its order and itself, `<order>:<payment>`. One made with a membership or a package moved no money, so it is not there.
- `payments/refund` gives back what Wix can give back itself. Cash and the like is refused, with where to give it back by hand, and a gift card is given back whole or not at all. The buyer is not mailed.
- Clearing a contact's email or phone sends it as nothing, which is how Wix clears a field elsewhere and is not said of these.

## Where it runs

On native and on wasm. A key is for a server: a page should never hold it.

## Examples

- [`site.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/wix/examples/site.bsx), the blog and the forms as commands, and what has changed
- [`store.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/wix/examples/store.bsx), what is sold, bought and paid, and who by

```sh
just cli --entry=crates/wix/examples/store.bsx orders/list --since=2026-12-01
```
