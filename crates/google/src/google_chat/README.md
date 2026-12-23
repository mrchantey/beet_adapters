# Google Chat

The spaces, group chats and direct messages of a person, read and written in as that person, on the `vendor-threads` contract. Status: mocked.

```html
<GoogleChat account=$entity:office
	verbs=["vendor-threads", "vendor-threads/send"] watch=["posts"]/>
```

Google gives the Chat API to Business and Enterprise accounts of Google Workspace alone. Enable the *Google Chat API* in the project of your OAuth client, and on its *Configuration* page give an app a name, a picture and a description, without which nothing may be sent. The account is a [`<GoogleAccount/>`](../../README.md).

What is sent is sent by the person, under their own name, with the app named beside it.

## Scopes

| Verb | Asks for |
|---|---|
| `vendor-threads/list` | `chat.spaces.readonly`, and `chat.memberships.readonly` to name who a direct message is with |
| `vendor-threads/history`, `vendor-threads/file` | `chat.messages.readonly` |
| `vendor-threads/actors` | `chat.memberships.readonly` |
| `vendor-threads/send` | `chat.messages.create`, and to quote a message `chat.messages.readonly` too |
| `vendor-threads/edit`, `vendor-threads/delete` | `chat.messages` |
| `vendor-threads/open` | `chat.spaces.create` |
| `vendor-threads/mark-read` | `chat.users.readstate` and `chat.messages.readonly` |
| watching `posts` | `chat.spaces.readonly` and `chat.messages.readonly` |

## Threads

- A space is a thread by the id in its address, ie `AAQA1b2`, and a thread beneath one of its messages is one of its own, `AAQA1b2:xYz`. A space's history leaves out what is said in those.
- A person is `google_chat:<id>`, and may be opened a thread with by address, ie `google_chat:robin~40example.com`.
- A text is Markdown both ways, up to 4 KB. A mention is only ever one written as one: a tag of Google's typed into a text rings nobody.
- A file sent from Google Drive is named and not read here, [`<GoogleDrive/>`](../google_drive/README.md) reading it.
- A message with answers beneath it is not deleted, since that would take what others said along.

## Watching

Every space the account is in is asked every minute, each a request, leaving out those where nothing was said for four weeks. Google tells at once only through a Pub/Sub topic you would run in your own project, which this does without. An edit and a deletion are told too.

Something is said to the account in a direct message, by a mention, by quoting it or in the thread beneath a message of its own. What a bot says, and the account itself, is never told.
