# beet_adapters_airtable

The tables of one Airtable base, through the `table/` verbs: what they hold, rows found, added, changed and removed, and what has changed since. An independent project, neither made nor endorsed by Airtable.

State: `mocked`. Every verb is tested against a mock written from Airtable's published reference, and none has been run against a real account.

```bsx
<AirtableAccount bx:ref="studio" name="studio" secret="STUDIO_AIRTABLE"/>
<Airtable account=$entity:studio tenant="Pottery" verbs=["table"] watch=["table-rows"]/>
```

## Setup

1. On [Airtable's token page](https://airtable.com/create/tokens), create a personal access token.
2. Give it the scopes your verbs use, and only the bases they are for.
3. `accounts/login studio` asks for it.

| To | Scopes |
|---|---|
| list tables and columns | `schema.bases:read` |
| read and find rows | the same, and `data.records:read` |
| append, update, upsert and remove | those, and `data.records:write` |
| watch `table-rows` | `schema.bases:read`, `data.records:read` and `webhook:manage`, by somebody who may create in the base |

`tenant` is the base, by name or id, and may be left out where the token reaches one. `accounts/tenants/studio` says which there are. The token acts as you do, so keep it as you would your password. Airtable asks whoever offers an integration to other people to have them sign in by OAuth, never to ask for their tokens, so this is for your own bases.

### Webhooks

Changes are polled every hour, or as `every` says. To hear at once, serve `changes/hook/airtable` at a public `https` address and run `changes/register`, which adds a webhook to the base and keeps the key Airtable signs it by. It lapses in a week and is renewed before then.

## Cells

| Column | Read and written as |
|---|---|
| single line, long and rich text, email, url, phone | text, rich text as its markdown |
| number, currency, percent, rating, duration | a number, a whole percent being 1 and a duration its seconds |
| checkbox | true or false |
| single select | one of its choices |
| multiple select | a list of them |
| date | `2027-03-01` |
| date and time | `2027-03-01T09:30:00.000Z` |
| link to another table | a list of the ids of its rows |
| collaborator, attachment, barcode | as [Airtable writes them](https://airtable.com/developers/web/api/field-model) |
| formula, rollup, lookup, count, autonumber, created and last modified, button | what it comes to, and never written |

A value its column does not hold is refused before anything is written, and so is a choice the column does not have: none is added. A cell with nothing in it reads as null, as does a formula or rollup that comes to an error. A row where nobody has written anything is left out.

## What it does not promise

- That rows come in the order a view shows them. Airtable promises none, and these come as it gives them.
- That an append of more than ten rows is all or nothing. Airtable takes ten at a time, so one that fails after the first ten says which rows were written.
- That a repeated append is known to Airtable, which takes no idempotency key. It is answered from its receipt, and one whose reply was lost says so, and where to look.
- That two upserts at once by an email, a url or another column Airtable does not merge on make one row. By text, a number, a day or a choice they do.
- A quick `table/find` by a day, a list, a checkbox or a null: it reads every row, refusing past 10,000. By text, a number or a choice Airtable looks.
- That the address of an attachment lasts, which Airtable ends after about two hours.

Airtable allows a base five requests a second, and refuses everything for half a minute after one more, so calls are spaced to four. It allows a workspace on its free plan 1,000 calls a month, of which polling every hour spends about 700: a webhook or a longer `every` spends fewer.

## Where it runs

On native and on wasm.

## Examples

- [`tables.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/airtable/examples/tables.bsx), what a base holds, a row added or changed, and what has changed

```sh
just cli --entry=crates/airtable/examples/tables.bsx accounts/login studio
```
