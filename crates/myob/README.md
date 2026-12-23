# beet_adapters_myob

The books and contacts of a MYOB company file: its invoices, bills and payments through the `accounting/` verbs, its customers through `contacts/`. An independent project, neither made nor endorsed by MYOB.

State: `mocked`. Every verb is tested against a mock written from MYOB's published documentation and its recorded answers, and none has been run against a real company file.

```bsx
<MyobAccount bx:ref="books" name="books" client_id="YOUR_CLIENT_ID" secret="BOOKS_MYOB" client_secret="MYOB_CLIENT_SECRET"/>
<Myob account=$entity:books currency="AUD" verbs=["accounting", "contacts"] watch=["invoices"]/>
```

## Setup

Each user registers an app of their own, which takes a paid membership of MYOB's [developer program](https://developer.myob.com/program/levels/).

1. Ask for access at [developer.myob.com](https://developer.myob.com/), then register an app for an API key and an API secret.
2. Give it the redirect uri `http://localhost:8742/callback`. Another port is set as `redirect_port` too.
3. Put the key in the tag as `client_id`, and store the secret under the name `client_secret` gives. `accounts/login books` then asks for the scopes of the verbs mounted.
4. An administrator of the company file signs in and chooses it. The sign in reaches that one file, so another file is another account.
5. Name the currency the file is kept in, `AUD` or `NZD`, which MYOB says in no answer.

A company file with users of its own takes a login too. Store it as `user:password` and name it as the account's `file_login`.

### Scopes

| verbs | scope |
|---|---|
| `accounting/{invoices,invoice,find-invoice,delete-invoice}` | `sme-sales` and `sme-purchases` |
| `accounting/{payments,record-payment,remove-payment}` | `sme-sales` and `sme-purchases` |
| `accounting/create-invoice`, `watch=["invoices"]` | `sme-sales`, `sme-purchases` and `sme-general-ledger` |
| `accounting/invoice-pdf` | `sme-sales` |
| `accounting/email-invoice` | `sme-sales` and `sme-company-settings` |
| `accounting/{accounts,tax-codes}` | `sme-general-ledger` |
| `accounting/items` | `sme-inventory` |
| `accounting/contacts` | `sme-contacts-customer` and `sme-contacts-supplier` |
| `contacts/{list,updated,get,find,update}`, `watch=["contacts"]` | `sme-contacts-customer` |
| `contacts/create` | `sme-contacts-customer` and `sme-company-settings` |

`sme-company-file` is always asked for. MYOB has no scope that only reads, so what a verb may do is held by the verbs mounted alone. An act refused for a locked period names the day only where `sme-company-settings` was granted, and is otherwise MYOB's own message.

## Terms worth knowing

- MYOB's [terms](https://developer.myob.com/program/terms/business-api/) forbid an MCP server, or any other layer that passes its API to agents or applications outside your own as generic tools. They also forbid training or tuning a model on what it answers, and sharing a key outside your organization.
- MYOB limits a key by the second and by the day and publishes neither number. The first is waited out, and the second answers `QuotaSpent`.

## How the books are read

- MYOB keeps an invoice under one of its layouts. One whose lines are booked to accounts is made as a `Service`, and to items as an `Item`. All five are read.
- Every line needs a tax code. An untaxed invoice is written with the code `N-T`, or the one `untaxed_code` names, and one whose lines all have it reads as untaxed.
- A bill goes by its supplier's number where it has one, else by MYOB's own.
- The id of a contact is `customer:<uid>` or `supplier:<uid>`, as MYOB keeps the two apart. `contacts/list` is of customers, and `accounting/contacts` of either. A supplier's card can be read and updated by its id.
- A contact is a person, with a given and a family name, or a company, with a company name.

## What it lacks

- `accounting/void-invoice`: MYOB deletes an invoice, which `accounting/delete-invoice` does, or reverses it by hand. A file set to have its transactions reversed refuses both.
- `accounting/email-invoice`, unless the tag names a form as `form_template="Pre-Printed Invoice"`. The sender, subject and message are those of the file's own preferences, and the pdf is then on that form too.
- `accounting/invoice-pdf` in a company file that is not AccountRight's, and of a `Miscellaneous` invoice: MYOB prints neither. Emailing needs an online file set up to email from AccountRight.
- Custom fields: MYOB has three for a contact, and none is read yet.
- A contact's `display_name`, and a company name beside a person's: each is refused and never dropped.
- A new invoice in another currency than the file's. One made elsewhere is read and paid in its own.

## What it does not promise

- MYOB honors no key against a repeat. An act whose reply was lost answers `OutcomeUnknown` and is not sent again, so look before asking anew.
- A change is told by the time MYOB last changed the record itself. A payment may not change its invoice's, and nothing says that a record was deleted.
- MYOB says no such time of a bill or a payment. A bill is told once, when the journal has it entered, and a later change to one is not told. A list of either `since` a time goes by its own date.
- MYOB names no time zone, and its times are read as UTC.
- Freight and discounts are in an invoice's totals, and in no line.
- An invoice brought from an older file is found by its id or number with no lines, and is in no list.
- A payment of an order or of a purged invoice is in no list, and one of undeposited funds or by electronic payment is read and never made.
- `contacts/find` reads every customer, since MYOB does not say whether its own filter tells upper case from lower.

## Where it runs

On native and on wasm. Its app has a secret, so it is no fit for a page.

## Examples

- [`accounting.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/myob/examples/accounting.bsx), the books as commands
- [`contacts.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/myob/examples/contacts.bsx), the customers as commands, and what has changed

```sh
just cli --entry=crates/myob/examples/accounting.bsx accounts/login books
```
