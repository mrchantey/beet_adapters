# beet_adapters_x

X, once Twitter, for Beet: the posts of an account on the `social` contract. Status: mocked.

```html
<XAccount bx:ref="garden" name="garden" client_id="YOUR_CLIENT_ID" client_secret="X_CLIENT" secret="GARDEN_X"/>
<XPosts account=$entity:garden verbs=["social", "social/publish"]/>
```

This crate is not X Corp's, nor endorsed by it.

## Setup

1. Make an app in X's [Developer Console](https://console.x.com), which asks for its developer agreement to be accepted and for nobody's approval.
2. Set up its user authentication as a "Web App, Automated App or Bot", whose clients have a secret, and add `http://127.0.0.1:8742/callback` to its callback URLs. X matches it to the letter.
3. Copy the OAuth 2.0 client id into the scene. Put the client secret in the environment or the secrets document, under the name `client_secret` holds.
4. Buy credit in the Developer Console, and set the limit of what may be spent.
5. Run `accounts/login garden` and approve what X's page asks. The code it answers lasts 30 seconds, so where the redirect address is pasted by hand, paste it at once.

For another port than `8742`, register that one and give it as `redirect_port`. A sign-in renews itself as it is used, and lapses after about six months unused. `accounts/logout garden` ends it.

X asks for an account that posts by itself to be labelled as automated in its settings, to say in its bio who runs it, and to be associated with an account a person manages. It forbids posting the same words from several accounts, ie by giving `social/publish` more than one X account in `to`. A copy kept of a post is to be changed or removed as the post is on X.

## What it costs

X bills the app for each call, from credit bought beforehand. On 2026-12-25 its [pricing](https://docs.x.com/x-api/getting-started/pricing) had:

| | |
|---|---|
| A post | $0.015 |
| **A post with a link** | **$0.20** |
| The alt text of an image | $0.005 |
| Removing a post, taken to be the page's "Interaction: Delete" | $0.010 |
| A post read, by `social/status` | $0.005 |
| A post read by `social/list`, up to 20 to a page | $0.001 where the app's owner reads their own, else $0.005 |
| Reading who is signed in, once for each `social/list` from its start | $0.010 |

- X makes a link of `example.com` with no `https://` too, so expect it to cost as one.
- What is read twice within a day, by UTC, is billed once, mostly.
- With no credit left, or the limit reached, a post is refused as over the quota.

## Scopes

| Verb | Needs |
|---|---|
| signing in | `offline.access`, `tweet.read`, `users.read` |
| `social/list` | `tweet.read`, `users.read` |
| `social/status` | `tweet.read`, `users.read` |
| `social/publish` | `media`, `tweet.read`, `tweet.write`, `users.read` |
| `social/remove` | `tweet.read`, `tweet.write`, `users.read` |

A sign-in asks for what the tag's verbs need.

## What a post holds

| | |
|---|---|
| Text | up to 280 characters, alone or with any one of the below |
| Title | on a video alone, shown on its card |
| Link | one, put after the text |
| Images | up to 20 JPEG, PNG or WEBP, or one GIF, private ones too |
| Video | one MP4, MOV, WebM or TS |

- An account with X Premium may write up to 25,000 characters. Give the limit as `longest_text`, ie `longest_text=25000`.
- Every link counts as 23 characters, however long it is. An emoji counts as 2, and so does each character of Chinese, Japanese and Korean.
- An image is up to 5 MB and its alt text up to 1,000 characters, and a GIF is up to 15 MB. A video is up to 20 minutes and 512 MB, or with X Premium 6 hours and 16 GB, though X's changelog has other limits. X judges a file as it is uploaded, and again as it is posted, before anything is public.
- A GIF beside other images is uploaded as an image rather than an animated GIF, and no page says how X shows it.
- An app that buys its own credit may put at most one cashtag in a post, ie `$ABC`.

## What it lacks

Scheduling, which X's API v2 has not got: its Ads API schedules posts, for those X grants it to. A title on anything but a video. Polls, replies, quotes, reposts, likes, communities, articles, subtitles, and the labels of a paid partnership or of what was made with AI, are X's and not on the contract, so they are done on X.

## What it does not promise

- A post whose answer was lost is not sent again, and fails saying to look among the account's posts. X keeps the key each one is sent with for some apps alone, and does not say for which.
- `example.com` with no `https://` is counted as long as it is written, up to 23 characters, as X alone knows which endings are links. A post that is a little too long for it is refused by X.
- An account whose posts are protected shows them to its followers alone, and this does not tell.
- `social/list` leaves out reposts and replies, and X then reaches back 800 posts. A page may be short, or empty, with more to come.
- A post edited on X takes a new id, under which it is listed.
- X restricts whom a post made by a self-serve app may @mention, without saying how in its documentation, so such a post may be refused.
- The text of a post is read back with its links whole and without the address X adds for its files.
- A file prepared and dropped stays with X, shown to nobody, until it lapses a day later.
- X allows 100 posts, 50 removals and 75 readings of who is signed in, one for each `social/list` from its start, in 15 minutes. One past that waits or fails as throttled.

## Where it runs

On native and on wasm. The reference does not say whether a page of another address may call the API, so posting from a browser's page is unproven, and an app's secret does not belong in a page others load.

## Examples

`examples/posts.bsx` serves an account's posts as commands:

```bash
just cli --entry=crates/x/examples/posts.bsx social/list
```
