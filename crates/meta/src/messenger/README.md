# Messenger

What people write to a Facebook Page, and its answers, on the `vendor-threads` contract. Status: mocked.

```html
<Messenger account=$entity:garden watch=["posts"] {PostArrivals}/>
```

The Page is the one the account's token is of. The account is a [`<MetaAccount/>`](../../README.md). A thread is one person, and goes by the id Meta gives them for this Page alone.

| Example | What it does |
|---|---|
| [`messenger_threads.bsx`](../../examples/messenger_threads.bsx) | lists who wrote, reads what was said and answers, as commands |
| [`messenger_chatbot.bsx`](../../examples/messenger_chatbot.bsx) | answers whoever writes, each in a conversation of their own |

## Permissions

| Used by | Needs |
|---|---|
| `vendor-threads/list`, `history`, `actors` | `pages_manage_metadata`, `pages_read_engagement`, `pages_messaging` |
| `watch=["posts"]` | those, and `pages_show_list`, which installing the app on the Page needs |
| `vendor-threads/file` | `pages_manage_metadata`, `pages_messaging` |
| `vendor-threads/send`, `mark-read`, and typing | `pages_messaging` |

Until Meta has reviewed the app for *Advanced Access*, only people with a role in it can be read and answered.

## What a message holds

| | |
|---|---|
| Text | up to 2000 characters, sent plain: a link's address follows its words |
| Files | up to 25 MB each, every one a message of its own after the text |
| Reply | to one message, by the first of those sent |

A sticker and a reaction are left out. A post or a reel somebody shares is read as a link.

## Hearing of a message

The Page's conversations are asked for every ten minutes, or as often as `every` says. Meta allows a Page 200 calls a day for each person it may message, sends among them, so one with few such people should not ask much more often.

To hear at once, name the app in the account, serve the entry at a public address and run `changes/register messenger <address>`:

```html
<MetaAccount bx:ref="garden" name="garden"
	secret="GARDEN_PAGE" app_id="188559381496048" app_secret="GARDEN_APP"/>
```

An app has one address for all of its Pages. Where it has another already, `changes/register` says which and changes nothing. A webhook only has the Page asked sooner, and is never the one way a message comes.

[Meta's policy](https://developers.facebook.com/documentation/business-messaging/messenger-platform/policy) has an automated bot answer within 30 seconds, so register the webhook before people are answered by a model.

## What is not promised

- A person writes first, and is answered within 24 hours of what they last did, ie writing or reacting, or for as long as 7 days where an ad brought them. After that a send says that the time to answer is over.
- Only the last 20 messages of a conversation are told of. Where more came between two times of asking, those before them are reported as lost.
- An edit, or a message unsent, is told of by nothing.
- Marking a message read marks its whole conversation.
- Meta takes no key that makes a send safe to repeat. One whose answer was lost is reported as unknown, never sent again: look in the conversation.
- Conversations are read from the last written in until a page of them holds none new. Meta's pages do not say that they come in that order.
- What the Page says itself, by a person in its inbox too, is in the history and starts nothing.
