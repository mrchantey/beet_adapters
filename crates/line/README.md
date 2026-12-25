# beet_adapters_line

LINE for Beet: what people write to a LINE Official Account, in their own chats and in groups, on the `vendor-threads` contract.

This crate is not LINE's, nor endorsed by it. LINE's name says what it works with.

| Feature | Product | Contracts | Status |
|---|---|---|---|
| `line` | LINE | `vendor-threads` | mocked |

`mocked` means tested against a stand-in written from [the Messaging API's documentation](https://developers.line.biz/en/docs/messaging-api/), and never yet against LINE.

```html
<LineAccount bx:ref="garden" name="garden" channel_id="1234567890" secret="GARDEN_LINE"/>
<Line account=$entity:garden
	verbs=["vendor-threads/send", "line/quota"] watch=["posts"] {PostArrivals}/>
```

An Official Account is a bot. Nothing here reads a person's own LINE.

## Making a channel

1. Make a LINE Official Account, then enable the Messaging API for it in LINE Official Account Manager, by [Get started with the Messaging API](https://developers.line.biz/en/docs/messaging-api/getting-started/). The provider chosen there can never be changed, and a person has another id under each provider.
2. On the channel's Basic settings tab in the [LINE Developers Console](https://developers.line.biz/console/), take the channel id as `channel_id` and keep the channel secret as the secret the account's `secret` names. It both asks for tokens and proves that a webhook is LINE's.
3. For groups, turn on "Allow bot to join group chats". A group holds one Official Account at a time.
4. To mark messages read, turn on Chat in the account's response settings. With it off, LINE marks everything read by itself.

`accounts/check garden` says which account the channel is. A token has no scopes: what an account may do is up to its kind and its plan.

## Threads

| A thread | Its id |
|---|---|
| a person's chat with the account | their user id, `U..` |
| a group | its group id, `C..` |
| a multi-person chat, of which LINE makes no more | its room id, `R..` |

These come with what is said, and are never the LINE ID people search for. A person's id is also what opens their chat, whether or not they ever wrote.

A post's id is its message's number.

## Watching

LINE only ever posts what is said: no call asks for it, so a runtime needs a public address. Serve a `<ChangeServer/>` there, ask `changes/register` with the address, and turn on "Use webhook" on the channel's Messaging API tab, which no call can. Until it is on, `changes/register` says so. Turn on "Webhook redelivery" beside it for LINE to try again where the runtime did not answer. One told again is landed once. LINE may stop posting to an address that fails to take what it is sent for a long time.

LINE may take a minute to show an address it was given, and `changes/register` says so: ask again. A channel has one such address. One in use elsewhere is never replaced, and `changes/unregister` asks for "Use webhook" to be turned off by hand.

What is said to the account is sent to `changes/posts/line/<account>/<thread id>`: anything in a person's own chat with it, and in a group whatever mentions it or quotes its words.

## What a message costs

A plan counts each person a push reaches, so one to a group of five is five. `line/quota` says how many a month the plan has and about how many are used, and one past them is refused.

An answer within a minute of something said may go as LINE's reply to it, which is counted nothing. `free_replies=true` sends what it can so, the first answer to each message, and pushes the rest. A reply takes no key that has it sent once, so where LINE's answer to one is lost the outcome is reported unknown and nothing is sent again. Without `free_replies` everything is a push, sent with a key LINE knows it by, so one whose answer is lost is asked for again and arrives once.

## Examples

Each is a scene, run from the repository root with `just cli --entry=crates/line/examples/<name>.bsx`:

| example | what it shows |
| --- | --- |
| `chatbot.bsx` | a conversation per person and group, each message a turn of an agent the scene authors |
| `send.bsx` | saying something to a person or a group, and what the month has left, as cli commands |

The chat bot also reads `OPENAI_API_KEY`.

## Worth knowing

- LINE documents no markup in a text. Bold, a list and the rest arrive as their words, and a link's address follows them. In a group a mention is LINE's own, twenty of them in a message at the most. Anywhere else it is a name, as is one of the account itself, since LINE has no bot mentioned.
- A message holds 5,000 characters, counted in UTF-16, and a longer one is refused.
- A message is quoted and marked read by tokens that come with it once. They are kept in the package's tables for as long as the tag's receipts, so a message from before the account was watched can be neither. A recording, a file and a location cannot be quoted, and an answer to one is sent unquoted.
- A message taken back is told of, and never told of again. What was kept of it here goes, and LINE asks that whoever else kept it no longer show or use it.
- An edit is told of in a group alone, as LINE does.
- A location and a sticker are read as words, and several pictures sent at once are a post each. A kind of message LINE adds later is a note that one came.
- A picture, a video, a recording and a file are read by `read_file`, until LINE deletes them, after how long it does not say. One still being made ready is waited for a little.
- Somebody using LINE on no phone has no id, so in a group they are known by the group's, and what they write in a chat of their own names no thread and lands as unread.
- Typing is shown in one person's chat, for twenty seconds or until something is sent.
- LINE's [terms and policies](https://developers.line.biz/en/terms-and-policies/), its User Data Policy among them, bind what is done with what people write. Read them before storing it or giving it to a model.

A call with no verb, ie leaving a group, is reached through `LineClient`, a component of the tag.

## What is lacking

- **Listing threads and reading a history.** No call lists an account's chats or reads a message back. Each is told of once, so what a conversation holds is what was kept as it came.
- **Changing a message or taking one back.** No call does either.
- **Sending a file.** A picture, a video or a recording is sent as a public HTTPS address that LINE reads it from, and no call takes the bytes. There is no message for any other file. Send a link.
- **Listing the people of a group** is for verified and premium accounts, and refused any other. It leaves out whoever uses LINE on no phone.

## What is not promised

- A push to somebody who blocked the account or is gone answers as any other does, and reaches nobody. So does one to somebody who is no friend of it, but for seven days after they write to it in a chat of their own.
- LINE answers `Failed to send messages` for a thread that is not there and for other reasons, all told as not found.
- Where a mention is in a message received is taken to be counted as in one sent, in UTF-16, which LINE does not say.

It compiles for `wasm32`.
