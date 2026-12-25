# beet_adapters_pinterest

The pins of a Pinterest board as posts, through the `social/` verbs, and the boards, sections, searching, saving and counting of an account by verbs of its own. An independent project, neither made nor endorsed by Pinterest.

State: `mocked`. Every verb is tested against a mock written from [Pinterest's documentation](https://developers.pinterest.com/docs/api/v5/), and none has been run against a real account.

```bsx
<PinterestAccount bx:ref="garden" name="garden" client_id="YOUR_APP_ID" client_secret="GARDEN_PINTEREST_CLIENT" secret="GARDEN_PINTEREST"/>
<Pinterest account=$entity:garden board="549755885175" verbs=["social", "social/publish", "pinterest"]/>
```

## Setup

No app of anybody's is shipped here, so register your own. One registered before 25 September 2025 will not do: it has to ask for a continuous refresh token by `continuous_refresh`, which is not sent here.

1. Sign in to Pinterest with a business account, which is free, and verify its email address. Connecting an app takes one, and an app registered since 14 September 2026 may be shown no board or pin of a user without one: `403`, `PINNER_DATA_ACCESS_DENIED`.
2. [Connect an app](https://developers.pinterest.com/docs/getting-started/connect-app/) under *My apps*. The form asks for the address of a privacy policy, and Pinterest reviews it before showing the app's secret.
3. Add the redirect URI `http://localhost:8742/callback` to the app, exactly. Where that port is taken, register another and name it, `redirect_port=8743`.
4. Put the *App ID* in the tag as `client_id` and the *App secret key* in the secret `client_secret` names, then run `accounts/login garden`. The session is kept in the secret that `secret` names, and is renewed as it is used. Left alone for sixty days it is over, as it is once the account has a new password or user name.
5. Find the board's id with `pinterest/boards`, and name it on the tag as `board`.

A new app has [trial access](https://developers.pinterest.com/docs/key-concepts/access-tiers/): 1,000 requests a day, 300 of them writes, and **every pin and board it makes is seen by the account alone**. Standard access lifts both, and Pinterest wants a video of the app signing in to give it, from somebody who is its only user too. No answer says which an app has, so `social/publish` answers `Published` in either.

| Verb | Scopes |
|---|---|
| every account | `user_accounts:read` |
| `pinterest/boards`, `pinterest/sections` | `boards:read` |
| `social/list`, `social/status`, `pinterest/pins`, `pinterest/pin`, `pinterest/analytics` | `boards:read` and `pins:read` |
| `pinterest/create-board`, `pinterest/create-section` | `boards:read` and `boards:write` |
| `social/publish`, `social/remove`, `pinterest/create-pin`, `pinterest/save-pin` | `boards:read`, `boards:write`, `pins:read` and `pins:write` |
| `pinterest/search` | `boards:read`, `boards:read_secret`, `pins:read` and `pins:read_secret` |

## The tag

| Field | |
|---|---|
| `board` | The board posts are pinned to and listed from, and the one a call naming none is for. Without it there are no `social/` verbs |
| `ai_modified` | Say of every pin made here that its picture or video was changed or made with AI |

## Posts

- A post is one to five JPEG or PNG pictures, or a video. Its text is the pin's description, up to 800 characters, and its title takes 100.
- Pictures come from any store and are sent with the pin. A pin takes one alt text, of 500 characters, so those of several pictures are sent together, a line for each.
- A video is an MP4, MOV or M4V from any store, uploaded and processed before the pin is made. Its cover is its first frame.
- The board is one anybody may see. A secret one is refused before anything is uploaded.
- `social/list` leaves out what others put on the board, and holds what the account saved to it from elsewhere.
- Pinterest names no address of a pin's page, so no post has a url.

## Verbs of its own

| Verb | |
|---|---|
| `pinterest/boards` | The public boards of the account and those shared with it |
| `pinterest/sections` | The sections of a board |
| `pinterest/pins` | Every pin of the account's but the protected ones, which are for advertisements, or those of one board or section |
| `pinterest/pin` | One pin, `null` where there is none |
| `pinterest/search` | The account's own pins by the words of their description. No call searches Pinterest itself |
| `pinterest/analytics` | How often a pin was seen, opened and saved over up to ninety days |
| `pinterest/create-board`, `pinterest/create-section` | A board anybody may see, and a section of one |
| `pinterest/create-pin` | A picture that is on the web, with the link it leads to |
| `pinterest/save-pin` | A public pin, whoever made it, to a board of the account's. Pinterest asks that what others made is saved and never made again |

## What it lacks

- A post of a text or a link alone, since a pin shows something. `pinterest/create-pin` makes one with a link.
- A post for later. No call takes a time.
- Secret boards, but for the pins on them a search finds. Whether `pinterest/pins` has those too, once the search's scopes are granted, is said nowhere.
- Changing a pin, which Pinterest has in beta and opens to some apps.
- Watching for anything new. Pinterest has no webhook for a pin and documents no order a listing comes in.
- Advertisements and catalogs.

## What it does not promise

- Pinterest takes no key a request is known by. A pin whose answer is lost is never sent again, and is said to be of unknown outcome. The `token` of a verb here keeps one that was answered from being made twice.
- Pinterest counts much duplicate content as a sign of spam, gives an app a strike for spam made through it, and bans it after three.
- Pinterest asks that no pin be made on a group board in its sandbox, which is where the pins of trial access are, since the board's owner may be told of one they cannot see.
- `accounts/logout` forgets the session and asks Pinterest to end the refresh token. Its guide has that work only where the app's owner has two-factor authentication or single sign-on, and its reference says only the tokens of system users are supported. The access token is good until its thirty days are over either way.

## Assumed

No page read says these, and the mock takes them to be so.

- A listing comes the newest first.
- A pin's time, written without a zone in Pinterest's own example, is UTC.
- `x-ratelimit-reset` is the seconds until a limit is over.
- A cover may be named by its time in the video, as the reference has it. The guide says that only a picture's address avoids a `400`.
- What is not there is a `404`, a pin removed already being one.
- A count over every device comes as one part.

Pinterest's developer guidelines and terms are at an address that was not read in making this. Read them before you publish by it.
