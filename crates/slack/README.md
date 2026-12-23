# beet_adapters_slack

Slack for Beet: the channels, threads and direct messages of a workspace's app, on the `vendor-threads` contract.

This crate is not Slack's, nor endorsed by it. Slack's name says what it works with.

| Feature | Product | Contracts | Status |
|---|---|---|---|
| `slack` | Slack | `vendor-threads` | mocked |

`mocked` means tested against a stand-in written from [Slack's documentation](https://docs.slack.dev), and never yet against Slack.

```html
<SlackAccount bx:ref="work" name="work" secret="SLACK_BOT_TOKEN" app_token="SLACK_APP_TOKEN"/>
<Slack account=$entity:work
	verbs=["vendor-threads", "vendor-threads/send"] watch=["posts"] {PostArrivals}/>
```

## Registering an app

1. [Create an app](https://api.slack.com/apps?new_app=1) from the manifest below, in the workspace it is for.
2. Under *Basic Information*, generate an app-level token with the scope `connections:write`. It begins `xapp-`: keep it as the secret the account's `app_token` names. An account without one never holds a connection open, and asks for what is said instead.
3. Under *Install App*, install it and copy the *Bot User OAuth Token*. It begins `xoxb-`: keep it as the secret the account's `secret` names.
4. Invite the app to each channel it is for, with `/invite @beet`. It sees no other.

```yaml
display_information:
  name: Beet
features:
  app_home:
    messages_tab_enabled: true
    messages_tab_read_only_enabled: false
  bot_user:
    display_name: beet
oauth_config:
  scopes:
    bot:
      - channels:read
      - channels:history
      - channels:manage
      - groups:read
      - groups:history
      - groups:write
      - im:read
      - im:history
      - im:write
      - mpim:read
      - mpim:history
      - mpim:write
      - chat:write
      - users:read
      - files:read
      - files:write
settings:
  event_subscriptions:
    bot_events:
      - message.channels
      - message.groups
      - message.im
      - message.mpim
  socket_mode_enabled: true
```

## Scopes

A bot's token does not say what it may do, so a scope it lacks is found out when it is refused, the refusal naming it. Leave out of the manifest those of the verbs you do not mount.

| Verb | Scopes |
|---|---|
| `vendor-threads/list`, `vendor-threads/actors` | `channels:read`, `groups:read`, `im:read`, `mpim:read`, `users:read` |
| `vendor-threads/history` | `channels:history`, `groups:history`, `im:history`, `mpim:history`, `users:read` |
| watching `posts` | those of both |
| `vendor-threads/file` | `files:read` |
| `vendor-threads/send` | `chat:write`, and `files:write` and `files:read` for a file |
| `vendor-threads/edit`, `vendor-threads/delete`, of its own posts | `chat:write` |
| `vendor-threads/open` | `im:write`, `users:read` |
| `vendor-threads/mark-read` | `channels:manage`, `groups:write`, `im:write`, `mpim:write` |

## Threads

A thread's id is its channel's, ie `C123ABC456`. The thread beneath a message is one of its own, its id the channel's and that message's, ie `C123ABC456:1503435956.000247`, so answering in it is sending to it. A post with one says so in its `thread`.

## Watching

`watch=["posts"]` beneath a `<ChangeServer/>` holds a [Socket Mode](https://docs.slack.dev/apis/events-api/using-socket-mode) connection open, landing each message, edit and deletion as it happens, with no public address. Slack closes one every few hours and another takes its place. Whatever was said unheard is asked for as each opens and every five minutes, or by the minute with no `app_token`. Without a `<ChangeServer/>`, `changes/poll` asks alone.

What is said to the app is sent to `changes/posts/slack/<account>/<thread id>`: a direct message, a mention, an answer beneath its own words, anything in a channel named after it, and in a thread it is already in. Another app is never answered.

## Examples

Each is a scene, run from the repository root with `just cli --entry=crates/slack/examples/<name>.bsx`:

| example | what it shows |
| --- | --- |
| `chatbot.bsx` | a conversation per channel and thread, each message a turn of an agent the scene authors |
| `threads.bsx` | the workspace's channels as cli commands, no connection held |

The chat bot also reads `OPENAI_API_KEY`.

## Worth knowing

- Make an app of your own in each workspace. Slack holds one that is distributed without its approval to a single `conversations.history` and `conversations.replies` a minute, fifteen messages at a time, which is too few to watch with.
- An app using Socket Mode cannot be listed in Slack's Marketplace.
- [Slack's API terms](https://slack.com/terms-of-service/api) say what may be kept of a workspace's messages and what they may be used for. Read them before storing or sending on what is said.
- A free workspace shows ninety days of messages, so a history ends there.
- Slack asks for no more than a message a second in a channel.
- Text goes as Slack's `mrkdwn`: bold, italic, strikethrough, code, quotes, links and mentions. A heading, a list or a table arrives as its Markdown is written, and a code block loses its language.

A method with no verb is reached through `SlackClient`, a component of the tag.

## What is lacking

- **Quoting a post.** Slack answers one in the thread beneath it, which is a thread to send to. `reply_to` is refused.
- **Showing typing.** A bot has no typing indicator. `assistant.threads.setStatus` shows a status only in a thread, and only of an app with Slack's AI features.
- **A send made once.** `chat.postMessage` documents no key. One whose answer was lost is never repeated: its outcome is reported unknown.

## What is not promised

- An edit or a deletion while no connection was open is never told of, since a channel is asked only what was said.
- What was said in a thread while no connection was open is found where the message it hangs from is on its channel's newest page, a hundred messages, or was said since.
- A message holds 4,000 characters by Slack's advice. A longer text is refused, and an agent's answer is split.
- The message holding a file is made after Slack has answered for it. It is asked after for ten seconds, and one not there by then, or that could not be asked for, is reported as an outcome unknown.
- How far a thread is read is not kept by Slack, only a channel, so `vendor-threads/mark-read` refuses one.
- The history of a thread is read whole, on one page.
- `@here`, `@channel` and a mention typed by hand ring nobody. Only a mention the text marks does.
- Messages of blocks alone, reactions, and files kept somewhere other than Slack are not told of or read.

It compiles for `wasm32`.
