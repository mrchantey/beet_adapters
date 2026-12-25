# beet_adapters_mastodon

Mastodon for Beet, the posts of an account on any server on the `social` contract. Status: mocked.

```html
<MastodonAccount bx:ref="garden" name="garden" server="https://social.example.org" client_id="YOUR_CLIENT_ID" client_secret="MASTODON_CLIENT" secret="GARDEN_MASTODON"/>
<Mastodon account=$entity:garden verbs=["social", "social/publish"]/>
```

This crate is not the Mastodon project's, nor endorsed by it.

## Setup

1. Have an account on a server, and give the server's own address as `server`. It may differ from what the account's name ends in: it is where the account's profile is shown.
2. Register an app at that server, which takes one call and nobody's approval. An app of one server is unknown to every other.

   ```bash
   curl https://social.example.org/api/v1/apps \
     --data-urlencode "client_name=Garden posts" \
     --data-urlencode "redirect_uris=http://localhost:8742/callback" \
     --data-urlencode "scopes=profile read:statuses write:media write:statuses"
   ```

3. Copy the `client_id` of the answer into the scene. Put its `client_secret` in the environment or the secrets document, under the name `client_secret` holds.
4. Run `accounts/login garden` and approve what the server's page asks.

For another port than `8742`, register that one and give it as `redirect_port`. A sign-in does not lapse: it lasts until `accounts/logout garden`, which revokes it at the server too, or until it is revoked at the server.

The server is to run Mastodon 4.3 or later, the first to have the scope `profile`.

## Scopes

| Verb | Needs |
|---|---|
| signing in | `profile` |
| `social/list` | `profile`, `read:statuses` |
| `social/status` | `read:statuses` |
| `social/publish` | `read:statuses`, `write:media`, `write:statuses` |
| `social/remove` | `read:statuses`, `write:statuses` |

A sign-in asks for what the tag's verbs need, and a server refuses one that asks for a scope its app was not registered with. Register the app again to give it more.

## What a post holds

| | |
|---|---|
| Text | up to 500 characters, alone or with any one of the below |
| Link | one, put after the text, from which the server makes a card |
| Images | up to 4 PNG, JPEG, HEIF, WEBP or AVIF, or one GIF, private ones too |
| Video | one MP4, M4V, MOV or WebM |

- Every link counts as 23 characters, however long it is, and a mention counts without the server it names.
- A server's admin may allow longer posts. Give the limit as `longest_text`, ie `longest_text=5000`.
- Images are up to 16 MB and a video up to 99 MB where the admin has not said otherwise, and a GIF is under 1 megapixel. The server judges a file as it is uploaded, before anything is public.
- Every post is public, whatever the account's own preference is.
- A `#word` becomes a hashtag, unless it is digits alone, and an `@name` tells whoever has that name on the server: write `@name@server` for somebody elsewhere.
- A post is scheduled at least 5 minutes ahead, and is public without this running.

## What it lacks

Titles, which a post has nowhere to show. Polls, replies, quotes, boosts, content warnings, followers-only posts and editing are Mastodon's and not on the contract, so they are done on Mastodon.

## What it does not promise

- A post scheduled has an id of its own, ie `scheduled:3221`, and Mastodon does not say which post it became. Once it is due, `social/status` says it is scheduled no longer, and the post is in `social/list` under another id.
- A publish repeated with its token within half an hour gives the post it made, where the server still holds the key. Mastodon says it keeps one for up to an hour, and names no least time.
- An emoji of several characters is counted as several, as Mastodon does not say how it counts one.
- `social/list` has the posts that anyone may read, unlisted ones too. It leaves out boosts and what answers somebody else. A post behind a content warning is listed with its warning first.
- Mastodon does not say whether a GIF may go beside other images. One is sent as asked, and a refusal is the server's.
- A post removed is gone from this server. A server before 4.4 may keep its files for about a day. The reference does not say what becomes of the copies others hold.
- A file prepared and dropped is deleted by a server of 4.4 or later. An older one keeps it, shown to nobody.
- A server allows 300 calls in 5 minutes and 30 removals in 30 minutes. It names 30 uploads in 30 minutes for its older upload, and not whether the one used here counts. This keeps to the first, and a call past the others waits or fails as throttled.

## Where it runs

On native and on wasm. The reference does not say whether a page of another address may call a server, so posting from a browser's page is unproven, and an app's secret does not belong in a page others load.

## Examples

`examples/posts.bsx` serves an account's posts as commands:

```bash
just cli --entry=crates/mastodon/examples/posts.bsx social/list
```
