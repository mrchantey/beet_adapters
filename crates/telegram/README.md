# beet_adapters_telegram

Telegram for Beet: what people write to a bot, in their own chats, in groups and in channels, on the `vendor-threads` contract.

This crate is not Telegram's, nor endorsed by it. Telegram's name says what it works with.

| Feature | Product | Contracts | Status |
|---|---|---|---|
| `telegram` | Telegram | `vendor-threads` | mocked |

`mocked` means tested against a stand-in written from [the Bot API's documentation](https://core.telegram.org/bots/api), and never yet against Telegram.

```html
<TelegramAccount bx:ref="garden" name="garden" secret="GARDEN_TELEGRAM"/>
<Telegram account=$entity:garden
	verbs=["vendor-threads/send"] watch=["posts"] {PostArrivals}/>
```

## Making a bot

1. Write `/newbot` to [@BotFather](https://t.me/botfather) and answer its questions.
2. Keep the token it gives, ie `123456:ABC-DEF1234ghIkl-zyx57W2v1u123ew11`, as the secret the account's `secret` names. Whoever has it is the bot, and `/revoke` replaces it.
3. Write to the bot, or add it to a group. A bot cannot write first to anybody.

`accounts/check garden` says which bot the token is. A token has no scopes: what a bot may do in a group or a channel is up to those who run it.

## Threads

| A thread | Its id |
|---|---|
| a person's chat with the bot, a group or a channel | the chat's number, ie `1111111` or `-1001234567890` |
| a topic of a chat that has them | the chat's number and the topic's, ie `-1001234567890:7` |
| a channel or a group with a username | that name, ie `beetmania_news`, to send to |

A group that becomes a supergroup has another number from then on. A send to the old one is refused with the new.

A post's id is its message's number, ending `-caption` where its words are beside a file, since those are edited by another method.

## Watching

`watch=["posts"]` beneath a `<ChangeServer/>` holds a request open that Telegram answers as something is said, so no public address is needed. Without a `<ChangeServer/>`, `changes/poll` asks once. Telegram keeps what was said for 24 hours, so a runtime away longer than that misses the rest. What waited before the bot was first watched is told too.

One runtime watches a bot: Telegram refuses a second while the first asks.

A runtime with a public address may have it posted there instead, with `changes/register`. While that stands nothing can be asked for, and `changes/unregister` goes back to asking. A bot has one such address, so one that is already told elsewhere is refused.

What is said to the bot is sent to `changes/posts/telegram/<account>/<thread id>`: anything in a person's own chat with it, and elsewhere a mention, a command and a reply to its words. Another bot is never answered.

By default a bot in a group is told only what is said to it. To hear the rest, turn off its [privacy mode](https://core.telegram.org/bots/features#privacy-mode) with `/setprivacy`, then add it to the group again, or make it an administrator.

## Examples

Each is a scene, run from the repository root with `just cli --entry=crates/telegram/examples/<name>.bsx`:

| example | what it shows |
| --- | --- |
| `chatbot.bsx` | a conversation per chat, group and topic, each message a turn of an agent the scene authors |
| `send.bsx` | saying something in a chat or a channel, changing it and taking it back, as cli commands |

The chat bot also reads `OPENAI_API_KEY`.

## Worth knowing

- Telegram asks for no more than one message a second in a chat, and twenty a minute in a group. It refuses more, saying how long to wait, which is waited where it is a minute or less.
- A message holds 4,096 characters, and the words beside a file 1,024. Longer words go before the file, and a longer message is refused.
- A file is sent up to 50 MB and read up to 20 MB. A picture Telegram will not show as one is sent as a document.
- Bold, italic, strikethrough, code, quotes, links and mentions are marked as Telegram marks them. A heading, a list or a table arrives as its Markdown is written.
- A location, a contact and a poll are read as words, and a message of headings and tables as its words alone. Stickers, reactions and notices are not told of.
- The pictures of an album are one post where they are asked for together. A webhook is told of each alone.
- Telegram's [terms for bot developers](https://telegram.org/tos/bot-developers) and for [content licensing and AI](https://telegram.org/tos/content-licensing) say what may be kept of what people write and what it may be used for. Read them before storing it or giving it to a model.

A method with no verb is reached through `TelegramClient`, a component of the tag.

## What is lacking

- **Listing threads and reading a history.** No method lists a bot's chats or reads one back. Each message is told of once, so what a conversation holds is what was kept as it came.
- **Listing the people of a thread.** Only a chat's administrators can be asked for.
- **Opening a thread with somebody.** A person writes first. Their own number is then the thread.
- **Marking as read.** A bot's chats show nothing read.
- **Answering a channel's direct messages.** A bot that may manage them hears them, and a send there needs a `direct_messages_topic_id` that no thread id holds, so Telegram refuses it.
- **A send made once.** `sendMessage` documents no key. One whose answer was lost is never repeated: its outcome is reported unknown.
- **Deletions.** An edit is told of, and a deletion never.

## What is not promised

- A message can be deleted for 48 hours after it was sent, by Telegram's rules.
- Telegram lists none of its refusals, so each is told by its status and its words.
- A mention by a person's number is sure to ring only somebody in the chat, or who has written to the bot.

It compiles for `wasm32`.
