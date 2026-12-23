# beet_adapters_asana

The projects of an Asana account as task trackers, through the `tasks/` verbs: a task is a task, and the section it is in is its status. An independent project, neither made nor endorsed by Asana.

State: `mocked`. Every verb is tested against a mock written from [Asana's documentation](https://developers.asana.com/docs/overview), and none has been run against a real account.

```bsx
<AsanaAccount bx:ref="asana" name="workshop" secret="WORKSHOP_ASANA"/>
<Asana account=$entity:asana verbs=["tasks", "tasks/set-done"]/>
```

## Setup

1. Make a personal access token in the [developer console](https://app.asana.com/0/my-apps). It is shown once.
2. Keep it as the secret the account's `secret` names, in the environment or in the entry's secrets document by `secrets/set WORKSHOP_ASANA`. `accounts/check workshop` then says whose it is.

**A token does whatever its user may**, in every workspace they are in, and has no scopes to hold it to less. The verbs mounted are all that hold an entry to less, and a user made for the purpose, invited to a few projects, is what holds the token to them.

## Tasks

- `tasks/boards` lists the projects of each workspace in turn, archived ones left out.
- `tasks/statuses` are the sections of a project in its order. A task says itself whether it is done, so moving one between sections never does.
- A task in several projects is one task, read with its section in the project asked for. A task within a task is listed only where it was added to the project itself.
- `tasks/assignees` is everyone in the project's workspace, which in a large one is a long list. A task has one assignee.
- A task made with no status goes in the project's first section.
- `tasks/remove` puts a task in the trash, where it can be brought back from for 30 days. It leaves every project it was in.
- A task is due on a day or at a time, each kept as it was given. A description is read and written without its formatting.

A write asks first whether the task is in the project it was named by, since Asana would otherwise change it where it is, or put it there.

## Changes

`watch=["tasks"]` polls each project named in `projects`, by the ids `tasks/boards` lists, every minute or as `every` says. A task deleted, or taken out of the project, is told of as removed. What happens to a task within a task is told of too, Asana not saying which it is, and `tasks/get` then answers `null` for it. Asana keeps its place for a day, and a project not polled for longer is listed again.

To hear sooner, serve `changes/hook/asana` at a public address and ask `changes/register`. Asana posts there before it answers, so register once it is served. No secret is to be copied: Asana makes one for each webhook, and it is kept beside the account's. A webhook whose deliveries fail for a day is removed by Asana, and registering makes it again. A delivery only wakes the poll, which goes on beside it, since Asana posts each event at most once.

## Terms worth knowing

By the [API terms](https://asana.com/terms/api-terms), read before relying on this:

- a token is its user's own, so it does not belong in a published entry
- the API may not be used to copy Asana or to compete with it
- a person's consent is needed before what is theirs is collected or shared

A token may ask 150 times a minute in a workspace that pays nothing, and 1,500 in one that does. Nothing says which a token is of, so the adapter asks no more than 150 times a minute, and waits as long as Asana says where it was too often.

## What it lacks

- A create that Asana itself does only once: no request key is documented, and only an OAuth app may give a task an id of its own.
- Several assignees: a task has one.
- Sign-in by OAuth, which needs a client secret that an open source binary cannot keep.
- Subtasks, comments, attachments, followers, tags, start dates, dependencies and custom fields, which no other tracker shares in one shape. Searching for a task needs a paid plan.

## What it does not promise

- A `tasks/create` whose reply was lost is never sent again and says its outcome is unknown: look in the project. Every other change is.
- An event may be lost, as Asana says of its own, and the next change to the task then tells of it.

## Where it runs

On native and on wasm. A token does not belong in a page.

## Examples

- [`tasks.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/asana/examples/tasks.bsx), the projects of an account as commands
- [`watch.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/asana/examples/watch.bsx), what has changed in one project

```sh
just cli --entry=crates/asana/examples/tasks.bsx tasks/boards
```
