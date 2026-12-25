# Google Tasks

A person's task lists and what is on them, on the `tasks` contract. Status: mocked.

```html
<GoogleTasks account=$entity:office
	verbs=["tasks", "tasks/create", "tasks/set-done"] watch=["tasks"]/>
```

Enable the *Google Tasks API* in the project of your OAuth client. The account is a [`<GoogleAccount/>`](../../README.md). A board is a task list, its id as `tasks/boards` has it, and `@default` is the one each person begins with.

## Scopes

| Verb | Asks for |
|---|---|
| `tasks/boards`, `tasks/list`, `tasks/get`, watching `tasks` | `tasks.readonly` |
| every other, `tasks/statuses` asking nothing | `tasks` |

## Its own verbs

| Verb | What it does |
|---|---|
| `google_tasks/create-list` | make a list, named by `--title` |
| `google_tasks/move/:task` | put a task beneath `--parent`, straight after `--previous`, or on another `--list` |

Each of `move`'s names the id of a task or a list. With no `--parent` the task goes to the top level, and with no `--previous` it goes first. Its subtasks go with it, and a repeating task moved to another list takes its whole series. Google refuses either flag for one completed and cleared from its list, and may refuse to reorder any that is completed.

## What a task is here

- Its status is `needsAction` or `completed`, and `tasks/set-done` sets the same thing.
- Its due day is the day it is scheduled for. The deadline that Google keeps beside it is neither read nor written.
- A task beneath another is listed beside it, as a task of its own.
- One assigned to you in a document or a chat is listed with the rest. `tasks/remove` refuses it, since Google would remove the original from there too: unassign it there.
- One completed and since cleared from its list is still listed, and `--open-only` leaves it out. One reopened is open again, whether or not Google still hides it.

## Watching

Each list of `lists` is asked every five minutes for what changed, and `@default` where none is named. Google tells of a task in no other way. A removal is told. What a task moved to another list looks like to the one it left is not documented.

## What it lacks

- **Assigning.** A list is one person's own, and only a document or a chat assigns a task. So there is no `tasks/assignees` and no `tasks/set-assignees`.
- **A time of day.** Google's API neither tells nor takes one, though its own apps do.
- **A request key.** A reply lost while a task is created leaves its outcome unknown: look in the list.
- Whether a task repeats is not told. Google's MCP server documentation says a repeating one's day cannot be cleared.

## What it does not promise

- **Removing.** Google's documentation restores a removed task through its MCP server, unless it is shared or its whole series was removed. Of this API it says only that `deleted` is read-only on an assigned task, and nothing of restoring one.
- One page says a listing leaves out what is due after 2030 unless asked, and another that it leaves out nothing by its day.
- Google allows a project 50,000 requests in a day, and names no limit for a minute.
