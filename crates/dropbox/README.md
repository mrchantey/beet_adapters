# beet_adapters_dropbox

The files of a Dropbox, through the `files/` verbs, and what changes among them. An independent project, neither made nor endorsed by Dropbox.

State: `mocked`. Every verb is tested against a mock written from [Dropbox's documentation](https://docs.dropboxapi.com/dropbox-api/docs/overview), and none has been run against a real account.

```bsx
<DropboxAccount bx:ref="office" name="office" client_id="YOUR_APP_KEY" secret="OFFICE_DROPBOX"/>
<Dropbox account=$entity:office verbs=["files", "files/create"] watch=["files"]/>
```

## Setup

No app of anybody's is shipped here, so register your own. The API costs nothing.

1. In the [Developer Console](https://www.dropbox.com/developers/console/apps) create an app with *Scoped access*, then choose *Full Dropbox*, or *App folder* for one folder made for it and nothing else.
2. On its *Permissions* tab turn on the scopes of the verbs mounted, listed below, and submit.
3. On its *Settings* tab add the redirect URI `http://localhost:8742/callback`, exactly. Where that port is taken, register another and name it, `redirect_port=8743`.
4. Put the *App key* in the tag as `client_id`, and run `accounts/login office`. The secret beside the key is not needed.

Turning on another scope later needs `accounts/login` again.

Dropbox asks a developer [not to have each user register an app](https://docs.dropboxapi.com/dropbox-api/docs/oauth), but to register one for them all. Whoever gives a runtime to others registers theirs and puts its key in the scene. An app that fifty people have linked [needs Dropbox's approval](https://docs.dropboxapi.com/dropbox-api/docs/developer-resources/developer-guide) for more.

| Verbs | Scopes |
|---|---|
| `accounts/check` | `account_info.read` |
| `files/get`, `files/list`, `files/find`, `files/search`, `watch=["files"]` | `files.metadata.read` |
| `files/read` | `files.content.read` |
| `files/export` | `files.metadata.read` and `files.content.read` |
| `files/create`, `files/create-folder`, `files/replace`, `files/move`, `files/trash` | `files.metadata.read` and `files.content.write` |

Signing out forgets the session here. The app is disconnected under *Connected apps* in Dropbox's own settings.

## A team's space

Some teams keep one space in which each member has a folder of their own. The files are then those of that folder, and `team_space=true` begins at the space instead, so the team's folders are listed beside it.

```bsx
<Dropbox account=$entity:office verbs=["files"] team_space=true/>
```

An app registered with *App folder* sees its folder either way.

## Files

- A folder holds one item of a name, `a.txt` and `A.txt` being the same. A create or a move to a name that is taken is refused.
- A write that names a version is made by Dropbox only while the file is still at it.
- A file over 16 MiB goes up in parts, and is there once the last of them is.
- An answer that is lost is looked for before anything is written again. A file under the name afterwards is taken as the one created where it is new and holds the same bytes.
- Dropbox cannot change a name in case alone, so `files/move` goes by way of another name, which is seen for a moment.
- What is deleted can be had back at Dropbox for as long as the plan keeps it.
- A Paper document has no bytes of its own. `files/export` gives it as one of the formats its entry lists, ie Markdown.

## Changes

`watch=["files"]` tells what is added, changed, moved or deleted anywhere the app may see, a folder being a file too.

With a runtime serving, a request is held open at Dropbox that ends when something changes, so changes are heard within moments and no public address is needed. Else they are asked for every five minutes, or as `every` says.

**A folder deleted is not told of**, nor is what was in it. Dropbox says only the path where something was, and by no id. A file is found again by its revisions, and a folder has none. A file deleted whose name was taken by another before the next poll is missed in the same way. For a copy that must match, run `changes/resync`, which lists all there is.

## What it lacks

- When a file or folder was made, or a folder changed, which Dropbox does not say.
- A link to a file, which would be made by sharing it.
- Dropbox's webhook. It is set up by hand for an app and all who use it, and the request held open tells as soon.

## What it does not promise

- `files/search` finds what Dropbox has indexed, behind a write, 10,000 at most, and may give one file on two pages.
- A folder made in one that is deleted at the same moment brings that one back, empty.
- A team on some plans has a number of uploads a month for all its apps together, and is refused past it.

## Where it runs

On native and on wasm. Signing in needs a loopback address, so in a browser it is a server that signs in.

## Example

[`files.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/dropbox/examples/files.bsx), the files as commands and what has changed among them

```sh
just cli --entry=crates/dropbox/examples/files.bsx accounts/login office
```
