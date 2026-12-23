# beet_adapters_notion

The databases of a Notion workspace as tables, through the `table/` verbs, and those with a status as task trackers, through the `tasks/` verbs. An independent project, neither made nor endorsed by Notion.

State: `mocked`. Every verb is tested against a mock written from [Notion's documentation](https://developers.notion.com/reference/intro), and none has been run against a real workspace.

```bsx
<NotionAccount bx:ref="notion" name="workshop" secret="WORKSHOP_NOTION"/>
<Notion account=$entity:notion verbs=["table", "tasks", "tasks/set-done"]/>
```

## Setup

1. Make an internal connection at [app.notion.com/developers/connections](https://app.notion.com/developers/connections), with the capabilities to read, update and insert content, and to read user information for the names of people.
2. Share each database with it: from its page, the menu `•••`, then Add connections.
3. Keep its token as the secret the account's `secret` names, in the environment or in the entry's secrets document by `secrets/set WORKSHOP_NOTION`. `accounts/check workshop` then says which connection it is.

A connection reaches the pages shared with it and those within them, and no other, so sharing is what holds an entry to a few databases. What is not shared is answered as if it were not there.

A [personal access token](https://developers.notion.com/guides/connections-and-tokens/personal-access-tokens) works as well. It reaches everything its user does, lasts a year at most, and may not list the workspace's users, so `tasks/assignees` is refused.

## Tables

What people call a database holds one or more [data sources](https://developers.notion.com/reference/data-source), and each is a table: a page of it is a row, and a property a column.

- `table/list` is every data source shared, by Notion's search. That is slow to come to a new one, so those named in `data_sources` are listed whatever it says.
- `table/columns` begins with the title and has the rest by name, Notion keeping no order that it tells.
- `table/rows` are in the order they were made. A row nobody has filled in is left out.
- `table/find` has Notion look, by the type of the column. What Notion cannot look for, ie the result of a rollup, is looked for by reading every row.
- `table/remove` puts a page in the trash, from which it can be restored.

| Property | Cell | Written |
|---|---|---|
| title, text, email, phone, url | text | yes |
| number | a number | yes, to 2^53 |
| checkbox | true or false | yes |
| select, status | one of its options | yes |
| multi-select | a list of its options | yes |
| date | a day or an instant, two with `/` between for a range | yes |
| people | a list of `{ id, name }` | yes, or by the ids alone |
| relation | a list of page ids | yes |
| files | a list of `{ name, url }` | yes, by address |
| place | `{ lat, lon, name, address }` | yes |
| formula, rollup | what it came to | no |
| id, created and edited time and by, verification, button | as it reads | no |

An option there is none of is refused. Notion would add it to the property, for everybody, without saying so.

Text is written plain. Writing over a cell drops its bold words, links and mentions.

## Tasks

A data source with a status property is a board, and each of its pages a task.

- `tasks/statuses` are the options of the status. Those of its group `Complete` say that a task is done.
- `tasks/set-done` gives a task the one status that says so. Where several do, ie `Not started` and `In progress` for one that is open, it names them and changes nothing: choose with `tasks/set-status`.
- `tasks/assignees` is everyone in the workspace. A guest is not told of, and a group of people neither: one already assigned reads as `group-<id>`, by which it can be assigned again.
- A task is due on a day or at a time. One that lasts some days is due as it ends.
- A description is the text of the page, a line for each block.
- `tasks/remove` puts the page in the trash.

Where a data source has one status, one people and one date property they are the ones read and written. Where it has several of a kind, one called `Status`, `Assignee` or `Assign`, and `Due date` or `Due` is taken, and else none is until the tag names it:

```bsx
<Notion account=$entity:notion status_property="Stage" people_property="Owner" due_property="Deadline"/>
```

## Changes

`watch=["tasks"]` tells of each task that changed in the data sources named in `data_sources`, and `watch=["table-rows"]` of each of those tables in which any row did. Each is polled every minute, or as `every` says.

Notion tells when a page was edited to the minute alone. Two edits within one are told apart by what the page holds, so an edit made and undone within a minute is told of as none, and so is a second within it to a page's text.

A page put in the trash is told of by no poll. `changes/resync` lists the tasks whole, and what is missing is gone.

### A webhook

With a server Notion can reach, a change is told of within about a minute without waiting for a poll, and so is a page put in the trash where a single data source is watched.

1. `changes/register` says which address to subscribe, and where: under Webhooks of the connection, to the page events.
2. Notion posts a token to it at once, which is kept as the secret named there. Read it with `secrets/get` and paste it into Notion's page.
3. Once Notion takes it, `changes/register` again. Deliveries are then proved by it, and none is believed before.

Only the first token is kept, since nothing proves who sent it. Should Notion refuse it, remove it with `secrets/rm` and have Notion send another.

## How often it may ask

180 times a minute for a connection, and 600 on the Business and Enterprise plans, by [request limits](https://developers.notion.com/reference/request-limits). The adapter keeps to 180 and waits as Notion says where it is refused. A page of rows is two requests for a hundred, one polled data source two a minute for each resource, and a change two or three. A row with a relation of more than 25 pages costs a request more for each of its formulas and rollups, which Notion may have worked out short.

## Terms worth knowing

By the [developer terms](https://notion.notion.site/Developer-Terms-ba4131408d0844e08330da2cbb225c20), read before relying on this:

- the right to use the API is limited, and may be neither sublicensed nor passed on
- section 3.1 says what may not be done with the API, and seems to forbid asking the users of a product for their tokens. It could not be read while this was written: read it before offering this to others. Here everybody keeps the token of a connection of their own, which nobody else is told

## What it lacks

- Done kept apart from a status: the status says it.
- A row made or updated in one step, and a row or a task made once for its token: Notion keeps no key for one.
- Making a database or changing its properties, comments, views and what is embedded in a page.
- Data sources of more than 100 properties, which is as many as Notion answers at once.
- Sign-in by OAuth, which needs a client secret that an open source binary cannot keep.

## What it does not promise

- A `table/append` or `tasks/create` whose answer was lost says that nobody knows, and is not asked again. Look among the newest pages before making another. Of several rows, it says which were written.
- Notion tells when a page was made to the minute alone, and not in which order it answers those of one minute. Rows made together may be read in another order than they were given.
- Notion answers 10,000 pages to a query, which the adapter reads past by the minute each was made. More than that made within a single minute, as by an import, is refused.
- Clearing a status gives it the option Notion has as its default, and clearing a checkbox unticks it.
- The address of a file Notion hosts ends after an hour, as its `expires` says.
- The [version](https://developers.notion.com/reference/versioning) asked for is `2026-12-01`.

## Where it runs

On native and on wasm. A token does not belong in a page.

## Examples

- [`tables.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/notion/examples/tables.bsx), the databases of a workspace as commands
- [`tasks.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/notion/examples/tasks.bsx), its boards as commands
- [`watch.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/notion/examples/watch.bsx), what has changed in one database

```sh
just cli --entry=crates/notion/examples/tables.bsx table/list
```
