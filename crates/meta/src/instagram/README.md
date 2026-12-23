# Instagram

An Instagram professional account: its posts on the `social` contract, and what people write to it on the `vendor-threads` contract. Status: mocked.

```html
<InstagramAccount bx:ref="garden" name="garden" secret="GARDEN_INSTAGRAM"/>
<Instagram account=$entity:garden verbs=["social", "social/publish"]/>
```

| Example | What it does |
|---|---|
| [`instagram_social.bsx`](../../examples/instagram_social.bsx) | lists the account's posts and publishes one, as commands |
| [`instagram_threads.bsx`](../../examples/instagram_threads.bsx) | lists who wrote, reads what was said and answers, as commands |

## Signing in

An `<InstagramAccount/>` holds an access token of [Instagram's own login](https://developers.facebook.com/documentation/instagram-platform/instagram-api-with-instagram-login/get-started), which needs no Facebook Page. It is taken by Instagram's own host alone, so it is an account apart from the crate's `<MetaAccount/>`.

Meta offers this login to apps that already have it: [a newly created app cannot set it up](https://developers.facebook.com/documentation/instagram-platform/instagram-api-with-instagram-login/migration-guide), and this account signs in by no other.

1. Make the Instagram account a professional one, a business's or a creator's, in Instagram's settings.
2. In [Meta's app dashboard](https://developers.facebook.com/apps), open your app, and then *Instagram > API setup with Instagram business login*.
3. Beside the account, choose *Generate token*, sign in and copy the token.
4. Put it in the secret the tag names, and run `accounts/check garden`.

A token lasts 60 days. It is renewed as it is first used and once a week after that, each new one kept in the same secret with when it was made, so use the account at least every two months. The secret has to be in a store that can be written, ie the document `<Secrets/>` loads: a token renewed anywhere else lasts as long as the process does, which the log says. A token less than a day old is not renewed yet, and is used as it is.

## Permissions

| Used by | Needs |
|---|---|
| `social/list`, `status` | `instagram_business_basic` |
| `social/publish` | `instagram_business_basic`, `instagram_business_content_publish` |
| `vendor-threads`, and `watch=["posts"]` | `instagram_business_basic`, `instagram_business_manage_messages` |

An account you own, or have a role on, needs no review of the app.

## What a post holds

| | |
|---|---|
| Text | up to 2200 characters, 30 hashtags and 20 mentions, always beside an image or a video |
| Images | JPEG alone, up to 8 MB each, from 4:5 to 1.91:1, each with alt text. Two or more are a carousel, cropped as the first is |
| Video | one MP4 or MOV, 3 seconds to 15 minutes and up to 300 MB, published as a reel |

Instagram fetches each file by itself, so every one is in a store that serves a public address.

Carousels are said to hold 20 images on one of Meta's pages and 10 on another. A post of more than 20 is refused here, and one of 11 to 20 is Instagram's to judge.

A post is prepared before it is published, which waits up to five minutes for a video to be processed. A prepared post lapses in a day.

An account publishes 50 posts a day by one of Meta's pages, and 100 by another. One too many is refused as `Quota`.

## What a message holds

| | |
|---|---|
| Text | up to 1000 bytes, sent plain: a link's address follows its words |
| Files | read, and not sent |
| Reply | to one message, by the first of those sent |

A sticker, a reaction and a mention in a story are left out. A post or a reel somebody shares is read as a link.

## Hearing of a message

The conversations are asked for once a minute, or as often as `every` says.

There is no webhook here. Instagram tells an app of messages only once the app is live and Meta has reviewed it, at an address set by hand in the dashboard.

## What is not promised

- No call removes or schedules a post by this sign in.
- Stories are neither listed nor published.
- A post whose answer was lost is asked after, and found where it was published. Where Instagram does not say, it is reported as unknown and never sent again.
- A person writes first, and is answered within the window that opens, [for most of what they do 24 hours](https://developers.facebook.com/documentation/instagram-platform/instagram-api-with-instagram-login/messaging-api), and up to 7 days from a first message sent after a Click-to-Direct ad. After that a send says that the time to answer is over.
- Only the last 20 messages of a conversation are told of. Where more came between two times of asking, those before them are reported as lost.
- A conversation in the Requests folder, where one starts whose writer does not follow the account, is left out after 30 days without activity.
- An edit, or a message unsent, is told of by nothing.
- Marking a message read marks its whole conversation.
- Instagram takes no key that makes a message safe to repeat. One whose answer was lost is reported as unknown, never sent again: look in the conversation.
