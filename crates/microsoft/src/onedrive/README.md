# OneDrive

The files of a person's OneDrive, or of a SharePoint site, on the `files` contract. Status: mocked.

```html
<OneDrive account=$entity:office
	verbs=["files", "files/create", "files/replace"] watch=["files"]/>
```

The account is a [`<MicrosoftAccount/>`](../../README.md), of an organization or a personal one.

## A SharePoint site

`site` names one by its address, and the tag is then of the document library that site opens with.

```html
<MicrosoftAccount bx:ref="office" name="office" secret="OFFICE_MICROSOFT"
	client_id="00001111-aaaa-2222-bbbb-3333cccc4444"
	scopes=["Sites.ReadWrite.All"]/>
<OneDrive account=$entity:office verbs=["files"]
	site="https://contoso.sharepoint.com/sites/garden"/>
```

A site is not reached by the scopes below, so ask for `Sites.Read.All` or `Sites.ReadWrite.All` in the account's own `scopes`. Personal accounts have no sites.

## Scopes

The narrowest that does for a person's own files is asked for, and any wider one granted will do.

| Verb | Asks for |
|---|---|
| `files/get`, `files/list`, `files/find`, `files/search`, `files/read`, watching `files` | `Files.Read` |
| `files/create`, `files/create-folder`, `files/replace`, `files/trash`, `files/move` | `Files.ReadWrite` |

`changes/register` needs more of a work or school account: Microsoft takes a [subscription to such a drive](https://learn.microsoft.com/en-us/graph/api/subscription-post-subscriptions#permissions), a library among them, only with `Files.Read.All`, so ask for it in the account's own `scopes`. A personal drive takes `Files.Read`.

## Writing

- **A folder holds one item of a name**, `a.txt` and `A.txt` being the same. A create or a move to a name that is taken is refused.
- **A write that names a version** is made by Microsoft only while the file is still at it. A file over 250 MB goes up in parts, and its version is checked again before the last of them.
- **An answer that is lost** is asked for again. A file found under the name afterwards is taken as the one created where it is new and holds the same bytes, and a folder where it is new.
- Names may not hold `/ \ * < > ? : |`, nor on a work or school account or in a library `#` or `%`. No name begins with `~`, and no folder's ends with `.`.

## Watching

`watch=["files"]` tells what is added, changed, moved or put in the recycle bin anywhere in the drive, a folder being a file too.

OneDrive is asked every five minutes. A connection is held open beside that, over which it says at once that something changed, so no public address is needed. With the runtime at one, `changes/register` has Graph post the same. Microsoft advises an app that is told to ask by itself no more than once a day, so where many drives are watched set `every`, ie to a day.

## What is not promised

- `files/export` is not offered. Every Office document is a file with bytes of its own, read by `files/read`. A OneNote notebook is listed, and has no form Graph gives as one.
- A shortcut to a folder shared from another drive is listed and not followed.
- `files/search` goes by names, metadata and the text in files as Microsoft indexes them, and lags behind a write.
- SharePoint may write its own properties into an Office document it is given, so the file may change size and version just after it is put there.
- Of a site with several libraries, the default one alone is reached.
