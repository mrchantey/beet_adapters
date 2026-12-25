# beet_adapters_peertube

The videos of a channel on MakerTube, or on any other PeerTube platform: uploaded, scheduled, listed and removed, through the `social/` verbs. An independent project, neither made nor endorsed by PeerTube or by any platform.

State: `mocked`. Every verb is tested against a mock written from [PeerTube's REST API](https://docs.joinpeertube.org/api-rest-reference/api.html), that of version 9, and none has been run against a real platform.

```bsx
<PeerTubeAccount bx:ref="garden" name="garden" platform="https://videos.example.org" secret="GARDEN_PEERTUBE"/>
<PeerTube account=$entity:garden channel="garden_talks" verbs=["social", "social/publish"]/>
```

## Setup

1. Have an account on a platform, and a channel in it. An account is of one platform, and is no use on another.
2. Keep its username and password, joined by a `:`, as the secret the account's `secret` names, in the environment or in the entry's secrets document by `secrets/set GARDEN_PEERTUBE`.
3. Name the platform's address as `platform` and the channel's handle as `channel`, which is not the name it is shown under. `accounts/check garden` then says who is signed in.

There is no app to register, and the platform needs HTTPS.

**A password does everything its owner may**, as PeerTube gives a program no scopes to ask for. An account made for the channel alone keeps the rest out of reach.

## What a post holds

| | |
|---|---|
| Video | one, always. Which kinds of file are taken, and how large, the platform's admin decides |
| Title | 3 to 120 characters, by default the first line of the text |
| Text | the video's description, none or 3 to 1,000 characters, which PeerTube reads as Markdown |

A video is public as soon as the platform has transcoded it, and nobody sees it before. `social/publish` answers `Processing`, and `social/status` says when it is out. One given a time is uploaded at once, private, and the platform makes it public then.

`social/list` shows the first 250 characters of a text, or the title where there is none, and only videos that are public. `social/status` takes any video's id, its short one or its number.

`social/remove` removes a video for good.

## What it lacks

- Posts without a video. A channel holds nothing else.
- Accounts that sign in with two factors, which take a person each time, and those of a sign-in plugin, which may have no password of PeerTube's.
- Tags, a category, a license, a language, a thumbnail, whether a video is sensitive or made with AI, and who may comment or download. Each is as the platform has it for a video that says nothing of it.
- Lives, playlists, comments, and videos imported from an address.
- A feed of changes. `<Feeds/>` watches the videos and the comments of a channel without signing in, by the feeds every platform has of them.

## What it does not promise

- A platform may hold each new video until a moderator has seen it. Such a video reads as `Rejected`, blocked by the platform, and is published if they let it through.
- PeerTube takes no key that makes an upload safe to repeat. One whose last answer was lost is looked for among the account's videos, by a name its file was given for it, and is sent again only where it is not there. Where neither settles it, its outcome is reported as unknown.
- A video prepared and not published within an hour is dropped by the platform, and preparing it again uploads it again.
- PeerTube says only one token of an account can be used at a time. A person signed in as the same account may be signed out by this, and this by them, in which case it signs in again.
- A listing asks for sensitive videos and for those made with AI, which the account's preferences may otherwise hide. Whether another preference, ie of languages, hides a video from it, the reference does not say.
- A video is held in memory whole while it is uploaded.

Calls are kept to 5 a second, the 50 in 10 seconds of [PeerTube's own limit](https://docs.joinpeertube.org/api-rest-reference/api.html#rate-limits), which an admin may have changed. Signing in has a lower one, 15 in 5 minutes, which nothing here keeps count of, and each command run signs in anew.

## Where it runs

On native and on wasm. A platform's API allows [cross-origin requests](https://docs.joinpeertube.org/api-rest-reference/api.html#cors) for some routes, `/api/*` among them, but the reference does not say from which origins, nor that a page may read the header an upload's address comes in, so publishing from a browser's page is unproven. A password does not belong in a page others load.

## Examples

- [`channel.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/peertube/examples/channel.bsx), the videos of a channel as commands

```sh
just cli --entry=crates/peertube/examples/channel.bsx social/list
```
