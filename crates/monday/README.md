# beet_adapters_monday

The boards of a monday.com account as task trackers, through the `tasks/` verbs: an item is a task, and the label of its status column is its status. An independent project, neither made nor endorsed by monday.com.

State: `mocked`. Every verb is tested against a mock written from [monday's documentation](https://developer.monday.com/api-reference), and none has been run against a real account.

```bsx
<MondayAccount bx:ref="monday" name="workshop" secret="WORKSHOP_MONDAY"/>
<Monday account=$entity:monday verbs=["tasks", "tasks/set-done"]/>
```

## Setup

1. Copy your personal API token, by [authentication](https://developer.monday.com/api-reference/docs/authentication): your picture, then Developers, then API token.
2. Keep it as the secret the account's `secret` names, in the environment or in the entry's secrets document by `secrets/set WORKSHOP_MONDAY`. `accounts/check workshop` then says whose it is.

**A token does whatever its user may**, on every board they reach, and has no scopes to hold it to less. The verbs mounted are all that hold an entry to less, and a user made for the purpose, invited to a few boards, is what holds the token to them. A user has one token, so making it again ends the last everywhere it is used.

## Tasks

- `tasks/boards` lists the active boards. A document is no board of tasks and is left out, and so is a multi-level board, whose items take their status from those within them and ignore a write of it.
- `tasks/statuses` are the labels of the status column in its order. Whether a task is done is said by its label, each being marked done or not in the column's own settings.
- `tasks/set-done` gives a task the one label that says so. Where several do, ie `Working on it` and `Stuck` for one not done, it names them and changes nothing: choose with `tasks/set-status`.
- `tasks/assignees` is everyone in the account, then its teams as `team-331` and its agents as `agent-331`. A task may have several.
- A task made with no status has no label, and goes in the board's first group.
- `tasks/remove` archives a task, which its board's archive keeps until somebody restores it.
- A task is due on a day or at a time, each kept as it was given.
- A description is written as Markdown, and read as its text alone, a line for each paragraph.

A board may have several columns of a kind, and each of its own is titled as its people like. The first status, people and date column is read and written, but where one is named by its title or its id:

```bsx
<Monday account=$entity:monday status_column="Stage" due_column="Deadline"/>
```

A board with no column of a kind reads without it, and says so when one is written.

A write asks first whether the task is on the board it was named by, since monday takes an item by its id alone.

## Changes

`watch=["tasks"]` polls each board named in `boards`, by the ids `tasks/boards` lists, every ten minutes or as `every` says. A poll is one call, asking for the newest of each group, since monday sorts within a group, and going on only while what it reads is new.

A task archived or deleted is told of by nothing. `changes/resync` lists the board whole, and what is missing from it is gone.

## How often it may ask

monday counts the calls of each [day](https://developer.monday.com/api-reference/docs/rate-limits): 200 on a free account, 1,000 on Basic and Standard, 10,000 on Pro and 25,000 on Enterprise, until midnight UTC. One board polled every ten minutes takes 144 of them, and every minute 1,440. Reading a page of tasks takes a call, and another for the names of whoever they are assigned to. A change takes two or three. Once they are spent, a verb says when to ask again.

## Terms worth knowing

By the [terms of service](https://monday.com/l/legal/tos/) and the [developer terms](https://monday.com/l/legal/developer-terms/), read before relying on this:

- a token is its user's own, so it does not belong in a published entry
- an account is for the internal business of whoever holds it
- the API may not be used to compete with monday.com, nor be sublicensed, and the developer terms call it confidential, saying nothing of open source clients: ask monday.com before offering one to others

## What it lacks

- Done kept apart from a status: the label says it.
- A webhook. monday signs what it posts only for an app's token, and lists webhooks without the address of any, so one could neither be believed nor ended with certainty.
- Multi-level boards, subitems, groups, updates, files, and columns of any other kind.
- Sign-in by OAuth, which needs a client secret that an open source binary cannot keep.

## What it does not promise

- A `tasks/create` whose reply was lost is asked again under the same key, which monday keeps for half an hour, and happens once.
- Where a task is made and its description is refused, asking again with the same token within that half hour writes the description and makes no second task.
- monday tells when a task changed to the second, so two changes within one may be told of as one.
- How much of a long description is answered at once is not documented, so the end of one may be missing.
- The [version](https://developer.monday.com/api-reference/docs/api-versioning) asked for, `2026-10`, is monday's current one until the middle of January 2027 and is kept for a while after.

## Where it runs

On native and on wasm. A token does not belong in a page.

## Examples

- [`tasks.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/monday/examples/tasks.bsx), the boards of an account as commands
- [`watch.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/monday/examples/watch.bsx), what has changed on one board

```sh
just cli --entry=crates/monday/examples/tasks.bsx tasks/boards
```
