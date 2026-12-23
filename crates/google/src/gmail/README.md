# Gmail

A Gmail mailbox on the `mail` contract. Status: mocked.

```html
<Gmail account=$entity:office
	verbs=["mail", "mail/mark", "mail/send"] watch=["mail"]/>
```

Enable the *Gmail API* in the project of your OAuth client. The account is a [`<GoogleAccount/>`](../../README.md).

## Scopes

The narrowest that does is asked for, and any wider one granted will do.

| Verb | Asks for |
|---|---|
| `mail/folders`, `mail/list`, `mail/read`, `mail/attachment`, `mail/thread`, watching `mail` | `gmail.readonly` |
| `mail/mark`, `mail/move`, `mail/draft` | `gmail.modify` |
| `mail/send` | `gmail.send` |
| `mail/send-draft` | `gmail.compose` |

Answering a mail reads it first, so `mail/send` with a `reply` needs one of the reads mounted beside it.

## Folders

Gmail has labels, and a mail may have several. A folder here is a label that is a place: the inbox, Sent, Drafts, Spam, Trash and your own, nested as you nested them. `UNREAD` and `STARRED` are the marks `read` and `flagged`, and `IMPORTANT` and the inbox's tabs are not shown.

`Archive` is not a label but the want of one, ie mail that is in none of Gmail's own folders. Moving mail there takes it out of the folder it is moved from and no other, so a mail in the inbox and in `Projects` moved from `Projects` to the archive is still in the inbox.

Gmail alone puts mail in Sent and Drafts, so moving through either is refused before anything is asked.

## Watching

`watch=["mail"]` tells what arrives in the inbox and what leaves it, or in each of `folders`, ie `folders=["inbox", "id:Label_7"]`. A mark set or taken off is not told, nor a mail that came and went between two polls. A mail moved out and later back in is told again.

Telling of a mail may mean reading it, at 20 of the 6,000 [quota units](https://developers.google.com/workspace/gmail/api/reference/quota) a minute holds. After a few hundred at once a poll is answered as throttled, and a later one carries on from where it got to.

Gmail pushes only to a Cloud Pub/Sub topic of your own project, and advises an app on a person's machine to poll, so it is asked once a minute.

## What is not promised

- A list of mail holds ids alone, so each mail listed is another request: a page of 25 costs 505 of the 6,000 units a minute an account has. Once they are spent Gmail names no time to wait, so a call is tried a few times more within a second or two and then answered as throttled.
- `mail/send` answers the `Message-ID` it wrote. Whether Gmail keeps it has not been seen, no live mailbox having been tried. Were it replaced, the mail would be sent and `find` would not find it.
- Gmail takes no key that makes a call safe to repeat. A send whose answer was lost is reported as unknown, never sent again: look in Sent.
- What is searched for is matched as Gmail matches it, by whole words. `received` is exact.
- A page may be empty and not the last, where all on it arrived outside `received`.
- A mail over 36,700,160 bytes is refused before it is sent.
