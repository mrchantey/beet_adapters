# beet_adapters_tiktok

The posts of a TikTok account, through the `social/` verbs: videos and photos published, and those that are public listed. An independent project, neither made nor endorsed by TikTok.

State: `mocked`. Every verb is tested against a mock written from [TikTok's documentation](https://developers.tiktok.com/doc/content-posting-api-overview), and none has been run against a real account.

```bsx
<TikTokAccount bx:ref="garden" name="garden" client_id="YOUR_CLIENT_KEY" client_secret="GARDEN_TIKTOK_CLIENT" secret="GARDEN_TIKTOK"/>
<TikTok account=$entity:garden verbs=["social", "social/publish"] visibility=Everyone comments=true/>
```

## Setup

No app of anybody's is shipped here, so register your own.

1. In [the developer portal](https://developers.tiktok.com/apps/) create an app, and add to it *Login Kit* for desktop and the *Content Posting API* with *Direct Post* turned on.
2. Add the redirect URI `http://127.0.0.1:8742/callback` to Login Kit, exactly. Where that port is taken, register another and name it, `redirect_port=8743`.
3. Add the scopes below to the app.
4. Put the app's *client key* in the tag as `client_id`, its *client secret* in the secret `client_secret` names, then run `accounts/login garden`. The session is kept in the secret that `secret` names, and is renewed as it is used. TikTok ends it after 180 days, and the account is signed in to again.
5. For photos, verify the domain they are served from under the app's *URL properties*.

| Verb | Scopes |
|---|---|
| every account | `user.info.basic` |
| `social/list`, `social/status` | `video.list` |
| `social/publish` | `video.publish` and `video.list` |

TikTok reviews an app before anybody may use it, and a [sandbox](https://developers.tiktok.com/doc/add-a-sandbox) tries one that has not been. Until TikTok has also [audited](https://developers.tiktok.com/doc/content-sharing-guidelines) what it posts, five users a day may post by it, from accounts that are private, and what they post is seen by themselves alone: `visibility=Creator`.

## What the tag says of every post

TikTok wants whoever posts to choose these, with none chosen for them, so each is off or unsaid until the tag says otherwise. A post for other choices is made by another tag.

| Field | |
|---|---|
| `visibility` | Who may see it: `Everyone`, `Followers`, `Friends` or `Creator`, the account itself. Nothing is published without one, and an account is offered some of them alone |
| `comments`, `duets`, `stitches` | Whether others may, the last two of a video |
| `music` | Whether TikTok puts music it recommends to photos |
| `own_brand`, `paid_partnership` | Whether it promotes the account's own business, or somebody else's |
| `ai_generated` | Whether it was made with AI |

## Posts

- A post is a video or up to 35 photos. The text is its caption, up to 2,200 UTF-16 units, and photos may have a title of 90.
- A video is an MP4, WebM or MOV, uploaded from any store. All but its last 10 to 20 MB is uploaded before the post is published, and it is posted as the rest arrives. TikTok keeps what is prepared for an hour.
- Photos are JPEG or WebP. TikTok fetches them itself, so their store serves each at a public `https` address of the domain verified.
- A post is `Processing` until TikTok has moderated it, which it says is usually within a minute and may take hours. One it turns down says why, ie `Rejected` with `duration_check_failed`. How long a video an account may post is its own, and is not looked at before.
- One not for `Everyone` is never said to be public: its state is `Unknown` with TikTok's word for who sees it, ie `SELF_ONLY`.
- What `social/publish` answers is the id of the publishing, since the post has none until it is moderated. `social/status` takes that or the id the post is listed by.
- `social/list` has the posts everybody may see, each caption cut by TikTok at 150 characters. No page says whether photos are among them, which is taken to be so.

## What it lacks

- A post of a text or a link alone, which TikTok has not got.
- A post for later. No call schedules one.
- Removing a post. TikTok describes a scope, `video.manage`, that edits and deletes them, and documents no call that does.
- The alt text of a photo, for which there is no field. A post needs one all the same, and it is not sent.
- Which photo or which frame is the cover: it is the first.

## What it does not promise

- A video is posted once, TikTok saying how much of it arrived where an answer is lost. Photos are never sent twice either, but nothing says at once whether they were taken: the adapter looks for them by their caption for a minute and a half, and where they are not found, or not for everyone to see, says the outcome is unknown.
- A video that is prepared and not published is left to lapse, there being no call that drops one.

## Limits

An account may post about fifteen times a day by every app together, and six times a minute. A post past the day's count is refused before anything is uploaded.

## Terms

[TikTok's guidelines](https://developers.tiktok.com/doc/content-sharing-guidelines) hold for any app that posts, and it does not audit one that only uploads to accounts its owner or their team manages, nor one that copies from other platforms. They want the person posting to:

- see which account it goes to, a preview of it, and be able to change its text
- agree before anything is sent, being told "By posting, you agree to TikTok's Music Usage Confirmation", and its Branded Content Policy too for a paid partnership
- be told that it may take minutes to show

This adapter asks TikTok what the account may post each time, and leaves the rest to the page or the agent in front of it. The client secret is not to be in a public repository.

## Where it runs

On native and on wasm. A page of its own cannot sign in, the redirect being to the machine itself.

## Example

[`social.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/tiktok/examples/social.bsx), an account's posts and what became of one

```sh
just cli --entry=crates/tiktok/examples/social.bsx social/list
```
