# beet_adapters_imap

Any mailbox that speaks IMAP on the `mail` contract, whoever hosts it, sending by SMTP.

State: `mocked`. Every verb is tested against a mock written from the protocols' own documents, [IMAP](https://www.rfc-editor.org/rfc/rfc9051.html) and [SMTP](https://www.rfc-editor.org/rfc/rfc5321.html), and none has been run against a mailbox somebody uses.

```bsx
<ImapAccount bx:ref="home" name="home" secret="HOME_MAIL"
	user="ann@example.com" host="imap.example.com" smtp="smtp.example.com"/>
<Imap account=$entity:home verbs=["mail", "mail/send"] watch=["mail"]/>
```

## Setup

1. Find the names of your host's IMAP and SMTP servers, which its help pages list for setting up a mail program.
2. Keep the mailbox's password as the secret the account's `secret` names, in the environment or in the entry's secrets document by `secrets/set HOME_MAIL`. A host with a second step at sign in gives an app password for this, and refuses the other.
3. `accounts/check home` then says whose it is.

**The password does everything the mailbox can.** IMAP has no scopes, so only `verbs` says what a runtime does with it.

A connection is encrypted before anything is said on it, a certificate no authority signed being refused.

| Written | Means |
|---|---|
| `host="imap.example.com"` | TLS on port 993 |
| `host="imap://imap.example.com"` | `STARTTLS` on port 143 |
| `smtp="smtp.example.com"` | TLS on port 465 |
| `smtp="smtp://smtp.example.com"` | `STARTTLS` on port 587 |
| `pin="sha256//.."` | the public key both servers must hold, for a certificate of your own |

A server on this same machine named by `imap://` or `smtp://` with no `pin` is spoken to in the clear.

Without `smtp` the account reads, marks, moves and drafts, and sends nothing.

### Google and Microsoft

A [`<GoogleAccount/>`](https://github.com/mrchantey/beet_adapters/blob/main/crates/google/README.md) may stand in for `<ImapAccount/>`. It then asks for `https://mail.google.com/`, all of a mailbox, the only scope Google's IMAP takes, so [`<Gmail/>`](https://github.com/mrchantey/beet_adapters/blob/main/crates/google/README.md) is the better choice wherever it will do.

A Microsoft account is read by [`<Outlook/>`](https://github.com/mrchantey/beet_adapters/blob/main/crates/microsoft/src/outlook/README.md). It signs in for Microsoft Graph, whose tokens its IMAP servers refuse, and they take no password.

## Folders

A mail is in one folder. The inbox, Archive, Drafts, Sent, Junk and Trash are known by what the server says each is for, or where it says nothing by their usual English names. Any other is named by its id, ie `id:Garden`, as `mail/folders` lists it.

A mail's id changes when it moves, and `mail/move` answers the new one. Moving through Sent or Drafts is refused.

A search of every folder leaves out Junk and Trash, and tells of a mail once though it be in two.

## Watching

`watch=["mail"]` tells what arrives in the inbox and what leaves it, or in each of `folders`, ie `folders=["inbox", "id:Garden"]`. A mark set or taken off is not told.

The server is waited on where it says it can tell of a mail as it comes, and otherwise asked once a minute, or as `every` says. A folder the server numbers anew is listed again whole.

## What is not promised

- A `mail/send` whose answer was lost is reported as unknown, never sent again, SMTP having no key that makes it safe to repeat.
- A mail is sent to all it names or to none: one address refused at the time sends nothing. An address refused later comes back as a mail.
- A copy of what is sent is put in Sent, and names whoever was in its `Bcc`, as mail programs do. A host that puts one there by itself, and slowly, may leave two.
- Where a server cannot move a mail it is copied and the first marked as deleted. One that cannot clear away a single mail keeps it so marked until a mail program empties the folder, and nothing here lists it.
- A thread is every mail that names the same first mail in its headers. One whose program left them out begins its own.
- A search for words is the server's own, whether of whole words or of parts.
- An address to send to is in plain ASCII. A name beside it is in any script.
- A mail that comes in the moment before the server is waited on may be told up to a minute late.

A host limits what is sent in a day and how many connections a mailbox may have, and this holds two or fewer beside one for each folder watched.

## Where it runs

On native alone. A browser or a worker opens no connection of this kind, so on wasm every verb says that nothing was sent.

## Examples

- [`imap_mail.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/imap/examples/imap_mail.bsx), a mailbox as commands, and what has changed

```sh
just cli --entry=crates/imap/examples/imap_mail.bsx mail/list
```
