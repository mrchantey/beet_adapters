# beet_adapters_github

The repositories a GitHub account reaches: their issues and pull requests through the `tasks/` verbs, and their comments, labels and releases beside them. An independent project, neither made nor endorsed by GitHub.

State: `mocked`. Every verb is tested against a mock written from GitHub's published schemas, and none has been run against a real account.

```bsx
<GithubAccount bx:ref="github" name="octocat" secret="OCTOCAT_GITHUB"/>
<Github account=$entity:github verbs=["tasks", "tasks/create"]/>
```

A repository is a board, `octocat.Hello-World` for `octocat/Hello-World`, and a task is the number of an issue or a pull request in it, ie `octocat.Hello-World:1347`.

## Setup

1. In GitHub's settings, under Developer settings, [generate a fine-grained token](https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/managing-your-personal-access-tokens#creating-a-fine-grained-personal-access-token) for whoever owns the repositories, with those repositories and the permissions below. An organization may have to approve it.
2. Store it under the name in `secret`.

A fine-grained token lasts as long as it is made to, reaches the repositories of one owner, the user or an organization, and cannot be used where its user is only a collaborator or a visitor. For repositories of several organizations give each an account. For those of somebody else use a [classic token](https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/managing-your-personal-access-tokens#creating-a-personal-access-token-classic) with the scope `repo`, which reaches everything its user does, and with `due` the scopes `read:org` and `read:user`.

### Permissions

| verbs | permission |
|---|---|
| `tasks/boards`, `github/repository` | Metadata, read |
| `tasks/{list,get,assignees,description}`, `github/{comments,labels}`, `watch=["tasks"]` | Issues, read |
| `tasks/{create,set-title,set-status,set-done,set-due,set-assignees}`, `github/{comment,set-labels}` | Issues, write |
| `tasks/{set-title,set-status,set-done}` of a pull request | Issues, read, and Pull requests, write |
| `github/pull` | Pull requests, read |
| `github/releases` | Contents, read |
| `github/create-release` | Contents, write, and Workflows, write, where what it tags changes a workflow |
| `due` | Issue Fields, read, of the organization or of the account |
| `changes/register` | Webhooks, write |

GitHub does not say what a token was given, so one lacking a permission is told by the refusal of a call, which names it, or answers as if the repository were not there.

### When a task is due

An issue has no due day of its own. Where the owner of a repository has a date among its [issue fields](https://docs.github.com/en/issues/tracking-your-work-with-issues/using-issues/managing-issue-fields), name it:

```bsx
<Github account=$entity:github due="Target date" verbs=["tasks", "tasks/set-due"]/>
```

A person's own fields are listed to that person alone, so a day cannot be set in the repository of another.

### Webhooks

`watch=["tasks"]` polls each of `repositories` every minute, or as `every` says. To hear at once, serve `changes/hook/github` at a public address and run `changes/register`, which adds a webhook to each of them and takes an administrator's token. It is told of a deletion or a transfer, which a poll is not. Run `changes/unregister` before taking a repository out of `repositories`, or its webhook is left behind. GitHub signs no time, so an old delivery sent again is told by its change having landed already, and it does not itself send again one that failed, which the poll makes up for.

## Its own verbs

- `github/repository/<board>` is what a repository is, and how much is open in it.
- `github/pull/<task>` is a pull request: its branches, how much it changes, whether it can be merged.
- `github/comments/<task>` and `github/comment/<task> --text=..` read and write the comments on an issue, or on a pull request as a whole.
- `github/labels/<board>` lists the labels there are, and `github/set-labels/<task>` replaces those of an issue.
- `github/releases/<board>` lists the releases, and `github/create-release` makes one: a draft, unless it says `is_published`.

A comment, an issue and a published release notify whoever follows them, and anybody can read those of a public repository.

## Terms worth knowing

- An account has 5,000 requests an hour, among all its tokens. The adapter asks one thing at a time, as GitHub's [best practices](https://docs.github.com/en/rest/using-the-rest-api/best-practices-for-using-the-rest-api) have it, and no more than 60 a minute. A throttle of up to a minute is waited out, and a longer one, ie an allowance spent, is an error that says when to ask again.
- GitHub also takes no more than 500 issues, comments and other things made in [an hour](https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api#about-secondary-rate-limits), which nothing here counts.
- A token unused for a year is revoked.

## What it lacks

- `tasks/remove`: no call of the REST API deletes an issue. An administrator does in a browser, for good.
- A due time, a date field holding a day.
- Merging a pull request, reviewing one, and the comments on its lines.
- The issue statuses in GitHub's [preview](https://docs.github.com/en/issues/tracking-your-work-with-issues/learning-about-issues/about-issue-statuses). A status here is whether an issue is open, or why it was closed.
- GitHub Enterprise at a host of its own.

## What it does not promise

- GitHub documents no request key. A write whose reply is lost is an `OutcomeUnknown` error, never sent again, and an act asked for again with the token it was given is answered from its receipt.
- An issue closed for one reason is reopened before it is closed for another. One is made a duplicate, and a pull request merged, only at GitHub.
- `tasks/set-done` closes an issue as completed. A pull request is done by being merged or closed, so it asks for `tasks/set-status`.
- GitHub leaves out the assignees and the due day that a user without push access gives, without a word. The adapter reads what was kept and says so, by which time an issue has been made.
- A task's description is its text with the markdown dropped.
- Two changes to one issue within a second are one to a poll, which knows them by a time of whole seconds.
- A repository that was renamed is asked for by its present name.

## Where it runs

On native and on wasm. In a browser GitHub's answers do not say how long to wait or which permission is lacking, and an issue that was transferred reads as an error, not as gone.

## Examples

- [`issues.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/github/examples/issues.bsx), the issues and pull requests as commands
- [`releases.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/github/examples/releases.bsx), the releases as commands, and drafting one
- [`watch.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/github/examples/watch.bsx), what has changed in a repository

```sh
just cli --entry=crates/github/examples/issues.bsx tasks/boards
```
