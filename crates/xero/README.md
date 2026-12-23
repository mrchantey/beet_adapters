# beet_adapters_xero

The books and contacts of a Xero organization: its invoices, bills and payments through the `accounting/` verbs, its customers and suppliers through `contacts/`. An independent project, neither made nor endorsed by Xero.

State: `mocked`. Every verb is tested against a mock written from Xero's published schemas, and none has been run against a real organization.

```bsx
<XeroAccount bx:ref="books" name="books" client_id="YOUR_CLIENT_ID" secret="BOOKS_XERO"/>
<Xero account=$entity:books verbs=["accounting", "contacts"] watch=["invoices"]/>
```

## Setup

Each user registers an app of their own, which is free for a few organizations.

1. At [developer.xero.com/app/manage](https://developer.xero.com/app/manage), add an app of the type `Mobile or desktop app`, which has no secret. A `Web app` works too, its secret stored and named by `client_secret`.
2. Give it the redirect uri `http://localhost:8742/callback`. Xero compares it as text, so another port is set as `redirect_port` too.
3. Put its client id in the tag. `accounts/login books` then asks for the scopes of the verbs mounted, and Xero asks which organization to connect.
4. Where several are connected, name one as `tenant="Maple Florists Ltd"`. `accounts/tenants books` lists them.

A session lasts 60 days unused, and is renewed by any use.

### Scopes

| verbs | scope |
|---|---|
| `accounting/{invoices,invoice,find-invoice}` | `accounting.invoices.read` and `accounting.settings.read` |
| `accounting/invoice-pdf`, `watch=["invoices"]` | `accounting.invoices.read` |
| `accounting/{email-invoice,void-invoice}` | `accounting.invoices` |
| `accounting/create-invoice`, `xero/{draft-invoice,approve-invoice}` | `accounting.invoices` and `accounting.settings.read` |
| `accounting/payments` | `accounting.payments.read` |
| `accounting/record-payment` | `accounting.payments` and `accounting.invoices.read` |
| `accounting/remove-payment` | `accounting.payments` |
| `accounting/{accounts,tax-codes,items}` | `accounting.settings.read` |
| `accounting/contacts`, `contacts/{list,updated,get,find}`, `watch=["contacts"]` | `accounting.contacts.read` |
| `contacts/{create,update}` | `accounting.contacts` |

`offline_access` is always asked for. An invoice needs the settings because Xero takes the account of a line by its code, and may answer it by that alone, while a verb names an account by its id. An act refused for a closed period says so only where `accounting.settings.read` was granted, and is otherwise Xero's own message.

### Webhooks

Both feeds are polled every half hour, or as `every` says. To hear at once, name the app's webhook signing key as the account's `hook_secret`, serve `changes/hook/xero` at a public address, and paste that address into the app's Webhooks page with contacts and invoices ticked. Xero has no call for it, so `changes/register` answers with the page. A delivery is only ever a reason to poll, and Xero signs no time, so an old one sent again does no more than that.

## Its own verbs

- `xero/draft-invoice` writes an invoice as a draft, owed by nobody.
- `xero/approve-invoice/<invoice>` enters it in the books.

`accounting/create-invoice` does both at once.

## Terms worth knowing

- Xero forbids training or tuning any model on what its API answers, and passing that to a third party without the user's consent: its [developer terms](https://developer.xero.com/xero-developer-platform-terms-conditions).
- An organization allows an app 5 requests at once, 60 a minute, and 1,000 or 5,000 a day by its plan. The adapter keeps to the first two and answers `QuotaSpent` for the last.
- An organization also sends 1,000 invoice emails a day, 20 on a trial and none for the demo company. Past that `accounting/email-invoice` answers `QuotaSpent`.

## What it lacks

- `accounting/delete-invoice`: Xero deletes a draft alone. `accounting/void-invoice` cancels an approved one, and deletes a draft, both keeping the record.
- Custom fields: a contact has none.
- A contact's `company_name`: Xero gives a contact one name, a person's or a company's, so a company name is refused and never dropped. `display_name` is required, and two active contacts cannot share one.

## What it does not promise

- A repeated write happens once for six minutes, as long as Xero keeps its key. Past that `accounting/create-invoice`, `accounting/record-payment` and `contacts/create` are answered from their receipt, and `xero/draft-invoice` would write a second draft.
- An act Xero refused is answered the same for those six minutes if asked again with the same token, whatever was put right meanwhile. A new token is a new act.
- A line is booked only to an account with a code, which a bank account may lack.
- A feed is not told of everything: by Xero's own account a new due date on an invoice partly paid, and whether a contact is a customer or a supplier, change no modified time.
- A price or quantity finer than four places is refused, never rounded.
- A payment is recorded in the currency of its invoice, and payments of credit notes, prepayments and overpayments are in no list.
- A phone is the contact's default number. Its country and area codes are joined to it as it reads, and one written is kept whole in the number.
- A name or an address is found by Xero's own text search, then held to the whole of it.

## Where it runs

On native and on wasm. Xero answers no other site's page, so in a browser it needs an extension's permission or a worker.

## Examples

- [`accounting.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/xero/examples/accounting.bsx), the books as commands
- [`contacts.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/xero/examples/contacts.bsx), the contacts as commands, and what has changed

```sh
just cli --entry=crates/xero/examples/accounting.bsx accounts/login books
```
