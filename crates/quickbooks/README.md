# beet_adapters_quickbooks

The books and contacts of a QuickBooks Online company: its invoices, bills and payments through the `accounting/` verbs, its customers and vendors through `contacts/`. An independent project, neither made nor endorsed by Intuit.

State: `mocked`. Every verb is tested against a mock written from Intuit's published guides, and none has been run against a real company.

```bsx
<QuickBooksAccount bx:ref="books" name="books" client_id="YOUR_CLIENT_ID" client_secret="QUICKBOOKS_APP" secret="BOOKS_QUICKBOOKS" sandbox/>
<QuickBooks account=$entity:books verbs=["accounting", "contacts"] watch=["invoices"]/>
```

## Setup

Each user registers an app of their own, which is free.

1. At [developer.intuit.com](https://developer.intuit.com), create an app with the `com.intuit.quickbooks.accounting` scope and OpenID Connect. It comes with a sandbox company.
2. Put its client id in the tag, and store its client secret under the name in `client_secret`. Development and production have a pair each.
3. For a sandbox, set `sandbox` and add the redirect uri `http://localhost:8742/callback` to the app's development settings.
4. For a real company, answer Intuit's questionnaire to be given production keys, then add an https redirect uri to the production settings and set the same text as `redirect`. Intuit sends a production sign in to no loopback address and to no bare IP.

`accounts/login books` asks which company to connect, and the grant is of that one alone. With a `redirect`, the browser lands on that address, which needs to serve nothing: paste where it landed back at the prompt.

A session lasts 100 days unused, and five years at most however often it is used. Every verb needs the one accounting scope, since Intuit has none narrower, not even to read alone.

### Webhooks

Both feeds are polled every five minutes, or as `every` says. To hear at once, name the app's webhook Verifier Token as the account's `hook_secret`, serve `changes/hook/quickbooks` at a public address, and paste that address into the app's Webhooks page with invoice, bill, payment, bill payment, customer and vendor ticked. Intuit has no call for it, so `changes/register` answers with the page. A delivery is only ever a reason to poll.

## Ids

A receivable is an invoice and a payable a bill, so `receivable:145` and `payable:145` are two records. A contact is `customer:42` or `vendor:42` for the same reason. `contacts/` lists, finds and creates customers, `accounting/contacts` lists either by its role, and `contacts/{get,update}` take both.

## Terms worth knowing

- An app's credentials may not be shared, so each user has an app of their own: Intuit's [developer terms](https://static.developer.intuit.com/output_html/tos/docs/tos.html), which also forbid automated harvesting and add conditions to using what the API answers with an AI model.
- An app may make 10 requests a second and 500 a minute of one company, and the free tier 500,000 reads a month over all of them. The adapter keeps to both, and where another tool of the app has spent them it waits the minute QuickBooks asks for. Contacts are created and updated one after another, as QuickBooks asks.

## What it lacks

- `accounting/void-invoice` for a bill: QuickBooks voids an invoice alone, so a bill is deleted.
- A receivable booked to an account: an invoice's line names an item, which QuickBooks books to the item's own income account. Name the item.
- Prices that hold their tax, for a company in the United States: tax is worked out there from the customer's address and added. Elsewhere they are kept.
- Custom fields: only the Advanced plan gives a contact any, and they are defined through a separate GraphQL API that the accounting scope does not reach.

## Tax

- In the United States a line is only taxed or not, so the tax codes are `TAX` and `NON`. A bill keeps no tax there: enter it untaxed, with the tax in its prices.
- Elsewhere the codes are the company's own. QuickBooks keeps a price without its tax, so one that holds it is taken apart by its code's rates before it is sent, each line to the cent, and read back as what it was with its tax. A code that taxes another tax is refused there, since it cannot be taken apart so.

## What it does not promise

- A line booked to an account keeps an amount, and neither a quantity nor a price, so where a bill has more than one of something both are written after its description, ie `Ribbon (2 x 12.5)`, and read back from there.
- A repeated write happens once as long as QuickBooks keeps its request id, for which it names no end. The adapter relies on an hour.
- An invoice with a payment is neither voided nor deleted, though QuickBooks would do either and leave the payment as credit. Remove the payment first.
- A void is told by the note QuickBooks leaves on the record beside its zeroed amounts. An invoice for nothing reads as paid.
- An invoice of several addresses is emailed to the address on it, else to its customer's.
- A payment QuickBooks keeps as credit, paying no invoice, is in no list.
- A change among 1,000 or more within one poll is found by going through everything again, since QuickBooks leaves the rest out and does not say so.
- A customer's name is shared with vendors and employees, so one taken by any is refused.
- A field is cleared by sending the whole contact back without it, which QuickBooks documents as the way, and is refused where somebody else changed it meanwhile.

## Where it runs

On native and on wasm. Intuit answers no other site's page, so in a browser it needs an extension's permission or a worker.

## Examples

- [`accounting.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/quickbooks/examples/accounting.bsx), the books as commands
- [`contacts.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/quickbooks/examples/contacts.bsx), the contacts as commands, and what has changed

```sh
just cli --entry=crates/quickbooks/examples/accounting.bsx accounts/login books
```
