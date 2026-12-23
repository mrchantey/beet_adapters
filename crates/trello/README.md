# beet_adapters_trello

The boards of a Trello account as task trackers, through the `tasks/` verbs: a card is a task, and the list it is in is its status. An independent project, neither made nor endorsed by Trello or Atlassian.

State: `mocked`. Every verb is tested against a mock written from [Trello's documentation](https://developer.atlassian.com/cloud/trello/rest/), and none has been run against a real account.

```bsx
<TrelloAccount bx:ref="trello" name="workshop" api_key="YOURAPIKEY" secret="WORKSHOP_TRELLO"/>
<Trello account=$entity:trello time_zone="Australia/Sydney" verbs=["tasks", "tasks/set-done"]/>
```

## Setup

1. Make a Power-Up at [trello.com/apps/admin](https://trello.com/apps/admin) and generate its API key in the Trello Auth tab. The key is the account's `api_key`, and opens nothing by itself.
2. Allow it, with your key in place, at `https://trello.com/1/authorize?expiration=never&scope=read,write&response_type=token&name=beet&key=YOURAPIKEY`. The page then shows a token, once. `scope=read` allows no change, and an `expiration` of `1hour`, `1day` or `30days` ends the token by itself.
3. Keep the token as the secret the account's `secret` names, in the environment or in the entry's secrets document by `secrets/set WORKSHOP_TRELLO`. `accounts/check workshop` then says whose it is.

**A token reaches every board its member does.** Nothing at Trello holds one to a board, so the verbs mounted are all that hold an entry to less. It is revoked on the member's own account page.

## Tasks

- `tasks/statuses` are the lists of a board in its order, archived ones left out. A card says itself whether it is done, so moving one between lists never does.
- A task is what its board shows. An archived card is none, nor is one on an archived list, nor a separator or a mirror of another card.
- A card made with no status goes in the board's first list.
- `tasks/remove` archives a card, which a member can bring back. Nothing here deletes one.
- A description is Markdown at Trello. It is read with its marks dropped, and written as it is given.

**Trello has no due day, only a due time.** A task due on a day is written as due at 23:59 of it in the `time_zone` of the tag, or at noon in UTC where the tag has none, and a card due at just that minute reads back as due on the day. Every reader of a board should name the same zone.

## Changes

`watch=["tasks"]` polls each board named in `boards`, by the ids `tasks/boards` lists, every minute or as `every` says. A card archived, deleted or moved to another board is told of as removed. Archiving a list, or moving it between boards, names no card, so the whole board is listed again.

To hear at once, name the secret holding the Power-Up's own as the account's `hook_secret`, serve `changes/hook/trello` at a public address and ask `changes/register`. The secret is beside the API key. Trello asks whether the address is served before it makes a webhook, so register once it is. One whose deliveries have failed over 1,000 times across 30 days is stopped, and registering starts it again. Polling goes on beside it.

## Terms worth knowing

By the [developer terms](https://developer.atlassian.com/platform/marketplace/atlassian-developer-terms/) and Trello's own guides, read before relying on this:

- a key and a token are each user's own, so neither belongs in a published entry
- the API may not be used to compete with Trello
- what holds people's data for more than 14 days must poll Trello's compliance route for members who have asked to be forgotten, which this does not

A token may ask 100 times in ten seconds, and all the tokens of a key 300 times. The adapter asks no more than 600 times a minute, and waits and asks again where Trello says it was too often.

## What it lacks

- A create that Trello itself does only once: no request key is documented.
- Labels, checklists, comments, attachments, start dates and custom fields, which no other tracker shares in one shape.

## What it does not promise

- A `tasks/create` whose reply was lost is never sent again and says its outcome is unknown: look on the board. Every other change is.
- A token that may not do something is refused with the same `401` as one that is revoked, told apart only by Trello's message.
- More than a thousand cards made in one second, ie by copying a very large board, are refused rather than listed in part.

## Where it runs

On native and on wasm. A token does not belong in a page.

## Examples

- [`tasks.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/trello/examples/tasks.bsx), the boards of an account as commands
- [`watch.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/trello/examples/watch.bsx), what has changed on one board

```sh
just cli --entry=crates/trello/examples/tasks.bsx tasks/boards
```
