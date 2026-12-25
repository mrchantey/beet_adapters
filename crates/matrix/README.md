# beet_adapters_matrix

Matrix for Beet: the rooms, direct messages and threads of an account on any homeserver, as Element and Element X show them, on the `vendor-threads` contract.

This crate is not The Matrix.org Foundation's, nor endorsed by it. Matrix's name says what it works with.

| Feature | Product | Contracts | Status |
|---|---|---|---|
| `matrix` | Matrix | `vendor-threads` | mocked |

`mocked` means tested against a stand-in written from [the client-server API, version 1.20](https://spec.matrix.org/latest/client-server-api/), and never yet against a homeserver.

```html
<MatrixAccount bx:ref="garden" name="garden" homeserver="https://matrix.example.org" secret="GARDEN_MATRIX"/>
<Matrix account=$entity:garden
	verbs=["vendor-threads/send"] watch=["posts"] {PostArrivals}/>
```

**A room that is encrypted end to end is neither read nor written.** See [What is lacking](#what-is-lacking).

## Signing in

An account is signed in by an access token, and nothing has to be registered.

1. Make an account for the agent on the homeserver, as for a person. What it says is then said by it and not by you.
2. Find where the homeserver answers. It is the `m.homeserver.base_url` of `https://<server>/.well-known/matrix/client`, `<server>` being the host the account's id ends in, without any port, and that is the account's `homeserver`. A server that answers `404` there says nothing of it, so ask whoever runs it.
3. Ask it for a token, with a password that is the account's own:

```sh
curl https://matrix.example.org/_matrix/client/v3/login -d '{
	"type": "m.login.password",
	"identifier": { "type": "m.id.user", "user": "garden" },
	"password": "..",
	"initial_device_display_name": "beet"
}'
```

4. Keep the `access_token` it answers as the secret the account's `secret` names. Whoever has it is the account. Logging the device `beet` out, from any client, revokes it. A server may end a token by itself, and says when in `expires_in_ms` where it knows. This crate holds no refresh token, so sign in again.

`accounts/check garden` says whose token it is. A token has no scopes and reaches all its account does.

A server may sign in by OAuth 2.0 alone, and then refuses step 3. `matrix.org` [announced a move to such a sign-in](https://matrix.org/blog/2025/01/06/authentication-changes/) in 2025, and no page read for this says whether it still takes a password.

## Threads

| A thread | Its id |
|---|---|
| a room | the room's id, ie `~21beds~3Aexample.org` for `!beds:example.org` |
| a thread of a room | the room's and the event's it hangs from, ie `~21beds~3Aexample.org:~24abc` |

Each is escaped to be one part of a path, as `vendor-threads/list` writes it. A post's id is its event's, escaped the same.

A room is a direct one where the account has it among its conversations, a channel where people may join it without being asked, and a group elsewhere. Spaces are not listed, nor is a room that goes on as another the account is in. A send to one that does is refused with the other, whether or not the server would have taken it.

A person is shown by the name they give in the room, or by their id where they give none, with the id beside a name that another there has too.

## Rooms of its own

The account reads a room only once it has joined it, and an invitation waits until somebody does. No contract has a word for that, so the product has its own verbs:

| Verb | What it does |
|---|---|
| `matrix/invites` | the rooms the account is asked into, by whom, and whether as a conversation with them alone |
| `matrix/join` | joins one of them, or any that is open by its address, ie `#beds:example.org` |
| `matrix/leave` | leaves a room, or refuses an invitation |

A room no one of the homeserver is in, nor asked into, is joined by its address, since its id says nothing of where to find it.

## Watching

`watch=["posts"]` beneath a `<ChangeServer/>` holds a request open that the homeserver answers as something is said, so no public address is needed. Without a `<ChangeServer/>`, `changes/poll` asks once. It begins from now, and a runtime that was away is told of what it missed.

What is said to the account is sent to `changes/posts/matrix/<account>/<thread id>`: anything in a direct room, and elsewhere what mentions it. An `m.notice` is never told of, since Matrix has programs say those so that no other program answers.

Asking does not show the account as online.

## Examples

Each is a scene, run from the repository root with `just cli --entry=crates/matrix/examples/<name>.bsx` once `homeserver` is yours:

| example | what it shows |
| --- | --- |
| `chatbot.bsx` | a conversation per room and thread, each message a turn of an agent the scene authors |
| `rooms.bsx` | who asks the account into a room, joining it, reading it and saying something, as cli commands |

The chat bot also reads `OPENAI_API_KEY`.

## Worth knowing

- Each server sets its own pace and its own largest file. What it refuses for a while is waited for where that is a minute or less, and a file is held to the size it names before it is sent.
- A message is held to 12,000 bytes of Markdown. Matrix takes 65,536 for a whole event, which holds the words as text and as HTML, and an edit holds them twice.
- Bold, italic, strikethrough, code, quotes, links and mentions are marked as Matrix marks them. A heading, a list or a table arrives as its Markdown is written.
- Words beside a file are its caption, which clients show since version 1.10. Further files are messages of their own.
- Editing the caption of a file leaves the file, and rings only whom the words did not mention before.
- Deleting a post empties it and each of its edits for good. Servers that hold a copy are asked to do the same, and nothing makes them.
- What the account says is an ordinary message and not an `m.notice`, though Matrix means those for automated replies, since [the rules every account begins with](https://spec.matrix.org/latest/client-server-api/#default-override-rules) let a notice notify nobody, not even whom it mentions. So another program in a direct room may answer it, and be answered, without end: watch no room where one does.
- Reactions, stickers and polls are not told of. A location is read as words.
- A link of a scheme that Matrix clients do not follow, ie `tel:`, is sent as words with its address.
- Before each send the room is asked whether it is encrypted and whether it goes on as another, since either may be so from one day to the next.

A call with no verb is reached through `MatrixClient`, a component of the tag.

The [terms of the `matrix.org` homeserver](https://matrix.org/legal/terms-and-conditions/) want an account's holder to be 18 or older with an email address that is verified, and allow no bulk messages. Another homeserver has its own.

## What is lacking

- **Rooms encrypted end to end.** Their messages are read by a device holding the keys to them, which this is not. In a history each reads as a line saying so, the first a watched room is told of is listed by `changes/failed`, and a send is refused, never made in the clear. Turning encryption on for a room cannot be undone, so use one made without it.
- **Signing in by OAuth 2.0**, which wants the client registered with whichever server the account is on.
- **Being told by a webhook.** Only a server's administrator can have one, by registering an application service.

## What is not promised

- A room opened with somebody is made once for each time it is asked. Matrix takes no key for that, so one whose answer was lost is reported unknown.
- A send is made once under its token. How long a server knows a token is on no page, and ten minutes is assumed.
- A server that no longer knows the place a watch had reached begins it from now, and says it lost some. How it refuses one is on no page, so any refusal of the request as wrong is read as that.
- What was said in a thread and is taken back is told of as taken back in its room, since what is left of it no longer says which thread it was in.
- An edit that is taken back is told of as a post taken back, under the edit's own id, since what is left of it no longer says it was an edit.
- A room with no name is called after some of its people, who are told apart only from one another.

It wants a server of version 1.11 or later for files, and compiles for `wasm32`.
