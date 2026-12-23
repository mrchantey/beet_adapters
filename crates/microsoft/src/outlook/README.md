# Outlook

The mail of a Microsoft account on the `mail` contract, through Microsoft Graph. Status: mocked.

```html
<Outlook account=$entity:office
	verbs=["mail", "mail/mark", "mail/send"] watch=["mail"]/>
```

The account is a [`<MicrosoftAccount/>`](../../README.md).

## Scopes

The narrowest that does is asked for, and any wider one granted will do.

| Verb | Asks for |
|---|---|
| `mail/folders`, watching `mail` | `Mail.ReadBasic` |
| `mail/list`, `mail/read`, `mail/attachment`, `mail/thread` | `Mail.Read` |
| `mail/mark`, `mail/move`, `mail/draft` | `Mail.ReadWrite` |
| `mail/send` | `Mail.Send` |
| `mail/send-draft` | `Mail.Send` and `Mail.ReadBasic` |

Answering a mail reads it first, so `mail/send` with a `reply` needs one of the reads mounted beside it.

## Folders

A mail is in one folder. The inbox, Archive, Drafts, Sent, Junk and Trash are known by their role in whatever language the mailbox is, and may be written by Graph's own names too, ie `id:deleteditems`.

A mail is moved only out of the folder it is in: from any other it is refused as not found. Outlook alone puts mail in Sent and Drafts, so moving through either is refused.

A search of every folder leaves out Junk, Trash and what is within them.

An id stays the same when a mail moves, since Graph's immutable ids are asked for.

## Watching

`watch=["mail"]` tells what arrives in the inbox and what leaves it, or in each of `folders`, ie `folders=["inbox", "id:AQMkAG"]`. A mail moved out and later back in is told again. A mark set or taken off is not told. Outlook may answer one as it does an arrival, by which a mail already in the folder when watching began can be told once.

Each folder is asked once a minute, by two requests. The first pass reads the id of every mail in the folder, a thousand at a time, since Graph has no other way to begin from now.

With the runtime at a public address, `changes/register` has Graph post when something changes, which has the folder asked at once. A registration lasts just under seven days and is renewed before it ends. Graph allows one for each app, mailbox and folder, so a second machine watching the same is refused it and goes on asking once a minute.

## What is not promised

- `mail/send` answers the `Message-ID` it wrote. Whether Outlook keeps it has not been seen, no live mailbox having been tried. Were it replaced, the mail would be sent and `find` would not find it.
- An answer is threaded by its `In-Reply-To` and `References`. Graph's own reply takes MIME only to send it to whoever wrote the mail, and not to those you name.
- Outlook takes no key that makes a call safe to repeat. A send whose answer was lost is reported as unknown, never sent again: look in Sent.
- A mail sent is in Sent some time after, not at once.
- A search for words goes by Outlook's own index: whole words, no more than 1,000 mails, and one just arrived may not be in it yet. `unread` and `received` are exact, and a page may be empty and not the last.
- `mail/send` refuses a mail over 3,145,728 bytes, the most one request holds. A draft may be larger: its files are then put on it one by one, each up to 150 MB, so send a large mail as a draft and then `mail/send-draft`. Were a file to fail, the draft is removed again.
