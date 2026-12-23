# beet_adapters_jira

The projects of a Jira Cloud site as task trackers, through the `tasks/` verbs: an issue is a task, and its status is where its workflow has it. An independent project, neither made nor endorsed by Atlassian.

State: `mocked`. Every verb is tested against a mock written from [Jira's documentation](https://developer.atlassian.com/cloud/jira/platform/rest/v3/intro/), and none has been run against a real site.

```bsx
<JiraAccount bx:ref="jira" name="workshop" site="your-domain.atlassian.net" email="me@example.com" secret="WORKSHOP_JIRA"/>
<Jira account=$entity:jira verbs=["tasks", "tasks/set-status"]/>
```

## Setup

1. Make an [API token](https://id.atlassian.com/manage-profile/security/api-tokens). It is shown once, and lasts a year unless told otherwise.
2. Keep it as the secret the account's `secret` names, in the environment or in the entry's secrets document by `secrets/set WORKSHOP_JIRA`. `site` is the host the site is opened at, and `email` the address its user signs in to Atlassian with. `accounts/check workshop` then says whose it is.

**A token without scopes does whatever its user may**, at every site and in every Atlassian product they use. Atlassian recommends one with scopes: `read:jira-work` and `read:jira-user` to read, `write:jira-work` to change anything. Such a token is refused at the site and taken by Atlassian's gateway alone, so give the account the site's `cloud_id` as well, which `https://your-domain.atlassian.net/_edge/tenant_info` tells.

## Tasks

- `tasks/boards` lists the projects the user may see, archived ones left out, by their ids. A project's key may change, so it is not taken in place of the id.
- A task is named by the id of its issue or by the key people call it, `tasks/get/10000:GAR-12`, and is answered by its id. Every issue is one, an epic or a subtask among them. One moved to another project is no task of the first any more.
- `tasks/statuses` are those of every type of issue in the project, the open ones first, since Jira gives them no order. Each type may have a workflow of its own.
- `tasks/set-status` takes the one transition that leads there. Where the workflow has none it says where the task can go, and where the transition asks for a field it says which. It never goes by way of another status, for each move tells people and may run an automation.
- `tasks/set-done` moves a task to the one status of its type that means it, by the category of each. Where several do it names them, so opening a task again mostly asks which. `tasks/set-status` is the way then.
- A new task is a `Task` where the project has that type, else the project's first that stands by itself, or the type `issue_type` names. Where the project needs more of one than a title, the fields are named and nothing is made.
- A task made with a status is made where its workflow starts, then moved. Where it cannot be, the error says that it was made.
- A task has one assignee and is due on a day. `tasks/assignees` finds those among the first thousand users of the site, which is as far as its search for assignable users looks.
- A description is read and written without its formatting.

A list comes from Jira's search, which a change made a moment ago may not have reached. `tasks/get` always has.

## Changes

`watch=["tasks"]` polls each project named in `projects`, by the ids `tasks/boards` lists, every minute or as `every` says. A task deleted, or moved to another project, is not told of. `changes/resync` finds it.

## Terms worth knowing

- Atlassian says that apps which [collect API tokens](https://developer.atlassian.com/cloud/jira/platform/basic-auth-for-rest-apis/), or have customers make an OAuth app each, do not comply with its security requirements, and that a token is for scripts and calls of one's own. Here a token is its user's own and stays on their machine. A product that others sign in to needs an OAuth app of its own.
- By the [developer terms](https://developer.atlassian.com/platform/marketplace/atlassian-developer-terms/), read before relying on this, a credential belongs in no published entry, and the API may not be used to build something that copies Jira.
- A token unused for 90 days is revoked, from March 2027.

A site that pays nothing may be asked 12 times a second for the least of its endpoints, so the adapter asks no more often, and waits as long as Jira says where it was too often.

## What it lacks

- Removing a task: Jira's delete is for good, and archiving takes an administrator and a Premium plan.
- Done apart from the status, several assignees, and a time to be due at, which an issue has not got.
- A create that Jira itself does only once: no request key is documented.
- Hearing of a change at once: registering a webhook takes an administrator or an OAuth app.
- Sign-in by OAuth, which needs a client secret that an open source binary cannot keep.
- Comments, attachments, labels, priorities, sprints, links, custom fields and searching by JQL, which no other tracker shares in one shape.
- Jira Data Center, whose API is another.

## What it does not promise

A `tasks/create` whose reply was lost is never sent again and says its outcome is unknown: look in the project. A move whose reply was lost is looked for in the task before anything is said of it. Every other change is sent again, and lands the same.

## Where it runs

On native and on wasm. A token does not belong in a page.

## Examples

- [`tasks.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/jira/examples/tasks.bsx), the projects of a site as commands
- [`watch.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/jira/examples/watch.bsx), what has changed in one project

```sh
just cli --entry=crates/jira/examples/tasks.bsx tasks/boards
```
