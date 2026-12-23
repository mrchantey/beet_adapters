# Google Drive

The files of a person's Google Drive on the `files` contract. Status: mocked.

```html
<GoogleDrive account=$entity:office
	verbs=["files", "files/create", "files/replace"] watch=["files"]/>
```

Enable the *Google Drive API* in the project of your OAuth client. The account is a [`<GoogleAccount/>`](../../README.md). `files/list`, `files/find` and `files/search` cover every shared drive the person is a member of beside their own drive, and fail where Drive says it could not search them all.

## Scopes

The narrowest that shows a whole drive is asked for, and any wider one granted will do.

| Verb | Asks for |
|---|---|
| `files/get`, `files/list`, `files/find`, watching `files` | `drive.metadata.readonly` |
| `files/search`, `files/read`, `files/export` | `drive.readonly` |
| `files/create`, `files/create-folder`, `files/replace`, `files/trash`, `files/move` | `drive` |

`drive.file` does for each of them and reaches only the files this client made or the person opened with it. It is not one of Google's restricted scopes, so needs no security assessment.

## Two files of one name

Drive lets a folder hold them. `files/create` adds a second beside the first and never writes over it, `files/find` gives both, and a path means the oldest, then the lowest id.

## Writing at once

Drive has no way to write only while a file is at the version you read. So a write that names a version, and a lock asked for, first holds the file's folder: this adapter creates a small file there, `.beet-lock-link`, under an id Drive gives out once, which only one runtime can win. A marker, `.beet-lock`, stays in the folder and says which id is next. Neither is shown by any verb. Every write by this adapter to a folder with a marker waits its turn, up to ten minutes, and what a runtime that stopped was holding lapses after two minutes or as long as its upload was given.

- **A person, or another app, is not kept out.** What they save between the check and the write is written over, and stays among the file's versions, which Drive commonly keeps for thirty days.
- Two runtimes that lock a folder for the first time in the same moment may both hold it.
- A file whose folder this account cannot write to, ie one shared alone, is checked and not held.
- Within one runtime, whoever holds a folder and whoever else writes to it are not told apart.

## What is not promised

- `files/search` goes by whole words, in a name, a description or the text Drive found in the file, and lags behind a write.
- `files/export` gives ten megabytes at the most, Drive's own limit.
- A form, a map or a shortcut is listed, and neither read nor exported.
- `files/trash` puts a file in the trash, where Drive removes it after thirty days. In a person's own drive only its owner may, and in a shared drive only a content manager or a manager.

## Watching

`watch=["files"]` tells what is added, changed, put in the trash or no longer shared of all the account reaches, a folder being a file too. Inside a shared drive Drive tells only some changes here, keeping a log for each shared drive which is not read. It is asked every five minutes. Where the runtime has a public address, registering the hook has Google say at once that something changed, which is then asked for. A registration lasts a week and is renewed before that.
