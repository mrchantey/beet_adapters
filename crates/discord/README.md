# beet_adapters_discord

A Discord bot on Beet's `vendor-threads` contract: its channels, threads and direct messages, and the slash and `!` commands its router answers.

This crate is not Discord's, nor endorsed by it. Discord's name says what it works with.

| Feature | Product | Contracts | Status |
|---|---|---|---|
| `discord` | Discord | `vendor-threads` | mocked |

`mocked` means tested against a stand-in written from [Discord's documentation](https://docs.discord.com/developers), and never yet against Discord.

```html
<DiscordAccount bx:ref="bot" name="bot" secret="DISCORD_TOKEN"/>
<Discord account=$entity:bot
	verbs=["vendor-threads", "vendor-threads/send"] watch=["posts"] {PostArrivals}/>
```

## Registering a bot

1. Create an application in the [developer portal](https://discord.com/developers/applications).
2. Under *Bot*, reset its token. It is shown once: keep it as the secret the account's `secret` names, in the environment or the entry's secrets document.
3. There too, turn on the *Message Content* intent, without which the gateway is closed as it opens. `vendor-threads/actors` of a guild's channel or thread also needs *Server Members*.
4. Under *OAuth2*, invite it with the scopes `bot` and `applications.commands`, and the permissions below.

## Permissions

A bot is given permissions in each guild rather than scopes, and one that lacks any is answered `forbidden`.

| Verb | Needs |
|---|---|
| `vendor-threads/list`, `vendor-threads/history`, watching `posts` | View Channels, Read Message History, and Connect for a voice channel |
| `vendor-threads/actors` | View Channels, and the *Server Members* intent |
| `vendor-threads/send` | Send Messages, Send Messages in Threads, Attach Files for a file, Read Message History for a reply |
| `vendor-threads/edit`, `vendor-threads/delete` of its own posts, `vendor-threads/open` | none |

## Watching

`watch=["posts"]` beneath a `<ChangeServer/>` holds the bot's gateway open, landing each message, edit and deletion as it happens. A dropped connection is resumed where it left off, and once a minute whatever was said unheard is asked for. Without a `<ChangeServer/>`, `changes/poll` asks alone.

What is said to the bot is sent to `changes/posts/discord/<account>/<channel id>`: a direct message, a mention, a reply to it, and anything in a channel named after it. Another bot is never answered.

## Commands

`{DiscordCommands}` spread on the tag answers commands with the routes of the router above it. `!roll --sides=20` and `/roll sides:20` are both the request `roll --sides=20`, each route with a path of one segment being registered as a slash command. Anybody in a guild can give one, so each is a stranger's, and no verb answers it.

## Examples

Each is a scene, run from the repository root with `just cli --entry=crates/discord/examples/<name>.bsx`:

| example | what it shows |
| --- | --- |
| `command_demo.bsx` | routes as slash commands and `!` commands, their params the options |
| `chatbot.bsx` | a conversation per channel, each message a turn of a thread whose model the scene authors |
| `chatbot_deploy.bsx` | the chat bot deployed to Lightsail, its token and key the stack's secrets |
| `http_api.bsx` | the bot's channels as cli commands, no gateway |

The chat bot also reads `OPENAI_API_KEY`.

## Worth knowing

- Discord's terms let a bot be automated and not a person's own account, so there is no signing in as yourself.
- An application with over 10,000 users applies to Discord for the *Message Content* and *Server Members* intents.
- A bot may open a gateway session 1,000 times a day, so one that keeps failing pauses longer each time, up to fifteen minutes.

## What is lacking

- **Marking read.** A bot has no read state: no documented route acknowledges a message.

## What is not promised

- Discord lists no direct messages. Those `vendor-threads/list` shows, and those asked after a gap, are the ones opened or written in since the program started.
- An edit, a deletion or a command given while the gateway was closed past resuming is never told of, since a channel is asked only what was said.
- A send carries a nonce Discord holds unique for "the past few minutes". One whose answer was lost is repeated for two minutes, and one repeated later may be said twice.
- A message holds 2,000 characters. A longer text is refused, and an agent's answer is split.
- A file is 20 MiB at most, even in a guild boosted to more. Over ten files, or 24 MiB, go as several messages. That a message holds ten is what Discord's own app allows, its documentation giving no number.
- Whether a person can read a channel is worked out from their roles and the channel's overwrites, a thousand members at a time, so a page of `vendor-threads/actors` may be empty and not the last.
- `@everyone`, roles and a mention typed by hand ring nobody. Only a mention the text marks does.
- Stickers, embeds alone, polls and reactions are not told of.

It compiles for `wasm32`.
