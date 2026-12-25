# beet_adapters_twitch

A Twitch account's chat rooms on the `vendor-threads` contract, and its channel, its schedule, its clips and what there is to watch through verbs of its own. An independent project, neither made nor endorsed by Twitch.

State: `mocked`. Every verb is tested against a mock written from [Twitch's documentation](https://dev.twitch.tv/docs/api/reference), and none has been run against a real account.

```bsx
<TwitchAccount bx:ref="stage" name="stage" client_id="AppClientId" secret="STAGE_TWITCH"/>
<Twitch account=$entity:stage chats=["beetmania"]
	verbs=["twitch", "vendor-threads/send"] watch=["posts"] {PostArrivals}/>
```

## Setup

1. [Register an application](https://dev.twitch.tv/docs/authentication/register-app) in Twitch's developer console, which takes an account with two factor sign-in. Its client type is `Public`, so there is no client secret, and its redirect address is `http://localhost:8742/callback`. For another port, name it as the account's `redirect_port` too.
2. Put its client id as the account's `client_id`, then `accounts/login stage`. The session is kept in the secret that `secret` names.

A session lasts while it is used once in [30 days](https://dev.twitch.tv/docs/authentication/refresh-tokens), and ends when the user changes their password or disconnects the application. `accounts/logout` revokes its token at Twitch.

A bot is an account of its own, signed in the same way. For it to send faster, announce and see who is there, its channel's owner makes it a moderator.

| For | Scopes |
| --- | --- |
| `twitch/channel`, `streams`, `search`, `categories`, `schedule`, `videos`, `clips`, `clip` | none |
| `vendor-threads/send` | `user:write:chat` |
| `vendor-threads/actors` | `moderator:read:chatters` |
| `watch=["posts"]` | `user:read:chat` |
| `twitch/live`, `twitch/following`, `watch=["live"]` | `user:read:follows` |
| `twitch/followers`, `watch=["followers"]` | `moderator:read:followers` |
| `twitch/update-channel`, `twitch/mark-stream` | `channel:manage:broadcast` |
| `twitch/markers` | `user:read:broadcast` or `channel:manage:broadcast` |
| `twitch/schedule-stream`, `reschedule-stream`, `cancel-stream`, `unschedule-stream` | `channel:manage:schedule` |
| `twitch/create-clip` | `clips:edit` |
| `twitch/announce` | `moderator:manage:announcements` |
| `twitch/delete-message` | `moderator:manage:chat_messages` |

## Chat

A thread is a channel's chat room, by its channel's id. The account is in its own and in those `chats` names, by what their addresses end with.

- `vendor-threads/send` says one line of at most 500 characters, with no formatting. A line break is said as a space, and a longer message is refused, or split where a caller asks for that. A message Twitch took and then dropped is an error saying why, ie `followers_only_mode`.
- `vendor-threads/actors` lists who is there, for the room's owner and its moderators.
- `twitch/announce` and `twitch/delete-message` are for them too. Twitch cuts short an announcement of more than 500 characters, so one is refused here. A message can be deleted for six hours, and neither the owner's nor another moderator's.

## Its own verbs

A channel is named by its login, what its address ends with, and is the account's own where it is left out.

What there is to watch:

- `twitch/live` is who is live of those the user follows, and `twitch/streams` who is live of anybody, by channel, category or language.
- `twitch/channel` is a channel's title, category and tags, and its stream while it is live. `null` where there is none.
- `twitch/following` and `twitch/followers` list each with since when.
- `twitch/search` finds channels and `twitch/categories` finds categories. A category is named by its exact name in every other verb.
- `twitch/videos`, `twitch/clips` and `twitch/clip` are what may be watched later. Clips are the most watched first, about a thousand at the most.

The user's own channel:

- `twitch/update-channel` changes what is given and leaves the rest. `--category=` with nothing clears it, and `--untag` takes every tag away.
- `twitch/create-clip` clips what a live channel has just shown, for anybody to watch. Twitch then makes it, and one `twitch/clip` does not find a minute later failed.
- `twitch/mark-stream` marks this moment of a stream, and `twitch/markers` lists the marks.

The streams to come:

- `twitch/schedule` lists what a channel has to come, a stream that recurs once for each week. One that starts during the channel's vacation stays on the schedule, marked `in_vacation`.
- `twitch/schedule-stream` adds one that recurs every week, or with `--once` one that does not, which Twitch lets partners and affiliates add alone. Its `start` has an offset, ie `2027-01-09T19:00:00+11:00`, and its `zone` is the one the week is kept in, ie `Australia/Sydney`. Of one that recurs only the weekday and time of `start` count, [Twitch starting it](https://dev.twitch.tv/docs/api/schedule) the next time they come, however far off the date named.
- `twitch/reschedule-stream` changes **every week** of one that recurs, whose start Twitch lets nobody move.
- `twitch/cancel-stream` cancels one week, the next alone, since Twitch cancels the next whichever is named. Any other is refused here.
- `twitch/unschedule-stream` takes **every week** away.

## Changes

`watch=["posts"]` beneath a `<ChangeServer/>` holds a connection open that tells of each message said in each room, and of each deleted, so no public address is needed. `{PostArrivals}` answers what mentions the account or replies to it and nothing else, in the account's own room as in any other. What the account itself says is passed over, whoever typed it.

Twitch has no request that reads a chat back, so what was said while the connection was closed is lost. Once it is open again a `Lost` change says since when.

`watch=["live"]` asks every two minutes who of those followed went live, and `watch=["followers"]` every five who started to follow the user, or as `every` says. Neither tells of a stream's end nor of who stopped following.

## Limits

- Twitch lets a user say [one message a second in a room and 20 in any 30 seconds](https://dev.twitch.tv/docs/chat), and ignores one that says more for an hour, but in the rooms it owns, moderates or is a VIP of, which allow more. The adapter holds every room together to one a second and 20 a minute, also in those.
- Twitch lets an account be in [100 chat rooms](https://dev.twitch.tv/docs/chat) it neither owns nor moderates, and join 20 in ten seconds.
- Every other request is of an allowance refilled by the minute. Where it is spent the adapter waits until Twitch says it is refilled.
- A connection tells of up to 300 things, two for each room, and an account has three connections of one application.

## What it lacks

- A room's history, editing, files, typing and read marks, none of which Twitch offers.
- Opening a private conversation. Whispers may be dropped with nothing said of it, so none is sent.
- Polls, predictions, channel points, raids, bans, timeouts, pins and a room's settings.
- Deleting a video, downloading a clip and clipping a past stream.
- Being told of a room that was cleared, or of one person's messages all removed at once: Twitch names no message then, and what was kept of them stays.

## What it does not promise

- That a message is sent once for its token. Twitch takes no key a message is known by, so one whose reply was lost is never sent again: its outcome is unknown, and the room says.
- That an announcement was shown. Twitch answers the same where it dropped one.
- That a stream scheduled or a clip cut is made once where its reply was lost. Its outcome is unknown, and `twitch/schedule` or `twitch/clips` says.
- That a room holds its own visitors alone. What is said in a [shared chat](https://dev.twitch.tv/docs/eventsub/reference/chat) by another channel's is told as said in this one, and what is sent or announced in one is said in every channel of the session, which Twitch gives a user's token no way to stop.

## Terms

Twitch asks each application to validate its session when it starts and every hour, which the adapter does. Its developer agreement and its rules for users are the user's to keep to.

## Where it runs

On native and on wasm. A page of its own cannot sign in, the redirect being to the machine itself.

## Examples

- [`channel.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/twitch/examples/channel.bsx), what is on, and the user's own channel, schedule and clips
- [`chatbot.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/twitch/examples/chatbot.bsx), a bot that answers whoever speaks to it, each chat a conversation. It reads `OPENAI_API_KEY` too

```sh
just cli --entry=crates/twitch/examples/channel.bsx twitch/live
```
