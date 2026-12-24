# Instagram

An Instagram professional account: its posts on the `social` contract, and what people write to it on the `vendor-threads` contract. Status: mocked.

```html
<MetaAccount bx:ref="garden" name="garden" secret="GARDEN_INSTAGRAM"/>
<Instagram account=$entity:garden verbs=["social", "social/publish"]/>
```

| Example | What it does |
|---|---|
| [`instagram_social.bsx`](../../examples/instagram_social.bsx) | lists the account's posts and publishes one, as commands |
| [`instagram_threads.bsx`](../../examples/instagram_threads.bsx) | lists who wrote, reads what was said and answers, as commands |

## Signing in

By [Instagram API with Unified Login](https://developers.facebook.com/documentation/instagram-platform/instagram-api-with-unified-login), which needs no Facebook Page. A [`<MetaAccount/>`](../../README.md#signing-in) holds the token of a system user, which the Instagram accounts you choose are shared with.

1. Make the Instagram account a professional one, a business's or a creator's, in Instagram's settings. There too turn on *Allow access to messages*, or none can be read or answered.
2. In [Meta's app dashboard](https://developers.facebook.com/apps), make an app that a business portfolio owns, and add the use case *Manage messaging & content on Instagram*.
3. Under *Use cases*, customize that one, open *API setup with Unified login*, and create a configuration whose token never expires, with an HTTPS redirect address of yours. One that lasts 60 days is not renewed here, and has to be pasted again.
4. Under *Generate access tokens* add the Instagram account, and accept the invitation as that account on Instagram's website, under *Settings > Website permissions > Apps and websites > Tester Invites*.
5. Choose *Generate token*, share the account, and copy the token, which is shown once.
6. Put it in the secret the tag names. `accounts/check garden` says which system user it is of, and `accounts/tenants garden` which Instagram accounts are shared with it.

Where several are shared, name one, by its username or its id: `<Instagram account=$entity:garden tenant="community.garden" .../>`.

The token ends where the business removes the app from its portfolio, or moves the Instagram account to another.

## Permissions

| Used by | Needs |
|---|---|
| `social/list`, `status` | `instagram_basic` |
| `social/publish` | `instagram_basic`, `instagram_content_publish` |
| `vendor-threads`, and `watch=["posts"]` | `instagram_basic`, `instagram_manage_messages` |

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

To hear at once, name the app in the account and serve the entry at a public address:

```html
<MetaAccount bx:ref="garden" name="garden"
	secret="GARDEN_INSTAGRAM" app_id="188559381496048" app_secret="GARDEN_APP"/>
```

1. Run `changes/register instagram <address>`. It has the app told of the account, and answers with what to give in the dashboard, Meta taking an address for Instagram nowhere else: the address, the verify token and the field `messages`, under *Configure webhooks* beside the token above.
2. Give them there, then register again, which finds it.

An app has one address for all of its Instagram accounts. Where it has another already, `changes/register` says which and changes nothing. Meta tells an app of messages once the app is published, and of any but those of its own people once *Advanced Access* is reviewed. A webhook only has the account asked sooner, and is never the one way a message comes.

## What is not promised

- No call of this sign in removes or schedules a post.
- Stories are neither listed nor published.
- A post whose answer was lost is asked after, and found where it was published. Where Instagram does not say, it is reported as unknown and never sent again.
- A person writes first, and is answered within the window that opens, [for most of what they do 24 hours](https://developers.facebook.com/documentation/instagram-platform/instagram-api-with-instagram-login/messaging-api), and up to 7 days from a first message sent after a Click-to-Direct ad. After that a send says that the time to answer is over.
- Only the last 20 messages of a conversation are told of. Where more came between two times of asking, those before them are reported as lost.
- A conversation in the Requests folder, where one starts whose writer does not follow the account, is left out after 30 days without activity.
- An edit, or a message unsent, is told of by nothing.
- Marking a message read marks its whole conversation.
- Instagram takes no key that makes a message safe to repeat. One whose answer was lost is reported as unknown, never sent again: look in the conversation.
