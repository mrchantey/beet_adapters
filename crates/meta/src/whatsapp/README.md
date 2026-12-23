# WhatsApp

What people write to a business's WhatsApp number, and its answers, on the `vendor-threads` contract, by Meta's Cloud API. Status: mocked.

```html
<WhatsApp account=$entity:garden phone_number_id="106540352242922"
	business_account_id="102290129340398" watch=["posts"] {PostArrivals}/>
```

It answers for a business, by a number the business registers with Meta. It never signs in as a person, whose own WhatsApp no program may use.

| Example | What it does |
|---|---|
| [`whatsapp_send.bsx`](../../examples/whatsapp_send.bsx) | answers somebody, as a command |
| [`whatsapp_chatbot.bsx`](../../examples/whatsapp_chatbot.bsx) | answers whoever writes, each in a conversation of their own |

## Signing in

1. [Make an app](https://developers.facebook.com/documentation/business-messaging/whatsapp/get-started) with the WhatsApp use case. It comes with a test number, which writes to the people you add in the dashboard.
2. In the app's dashboard, *WhatsApp*, *API Setup* has the *Phone number ID* and the *WhatsApp Business Account ID* the tag names.
3. [Make a system user](https://developers.facebook.com/documentation/business-messaging/whatsapp/access-tokens) in the business's settings, give it the app, the WhatsApp account and the Messaging account, and generate a token with the permissions below.
4. Put the token in the secret a [`<MetaAccount/>`](../../README.md) names, and run `accounts/check garden`.

| Used by | Needs |
|---|---|
| `vendor-threads/send`, `mark-read`, `file`, typing and `watch=["posts"]` | `whatsapp_business_messaging` |
| `changes/register`, and the number's own name | `whatsapp_business_management` |

## Hearing of a message

A message comes by webhook, and there is no other way to ask for one. So `watch=["posts"]` needs an address Meta can reach, and the app named in the account:

```html
<MetaAccount bx:ref="garden" name="garden"
	secret="GARDEN_SYSTEM" app_id="188559381496048" app_secret="GARDEN_APP"/>
```

Serve the entry there and run `changes/register whatsapp <address>`, once. Nothing polls behind it. While the entry does not answer, Meta sends each message again for up to seven days, and after that it is gone.

An app has one address for all its numbers, each reading what is its own. Where it has another already, or the number or its account has an [override](https://developers.facebook.com/documentation/business-messaging/whatsapp/webhooks/override), `changes/register` says which and changes nothing.

## Threads

A thread is one person, by the id they have for this business, ie `US.13491208655302741918`, or a group the number is in. A phone number is a thread to send to as well, in digits with its country before it, ie `16505551234`.

Meta gives somebody another id when they change their number, so what they write next begins another thread.

| | |
|---|---|
| Text | up to 4096 characters. Bold, italic, strikethrough and code are WhatsApp's own marks, and a link's address follows its words |
| Files | JPEG, PNG and WebP up to 5 MB, MP4 video and MP3, AAC and Ogg Opus recordings up to 16 MB, each shown as what it is. Any other, or a larger, is a document, up to 100 MB |
| Words with a file | its caption where they are up to 1024 characters, else a message before it |
| Reply | to one message, by the first of those sent |

A location, a contact card, an order and a choice made from a list are read as words. A reaction is left out. What WhatsApp would not pass on, ie a poll, is read as a line saying so.

In a group, only a reply to the number itself is answered.

## What is not promised

- A person writes first, and is answered within 24 hours of the last thing they wrote. After that a send says that the time to answer is over. The templates Meta approves for writing first are not sent.
- There is no history, no list of threads and no list of who is in one: the conversation is whatever this entry has kept.
- WhatsApp accepts a message before it tries to deliver it. One it then could not deliver is logged as an error, and nothing else hears of it.
- Meta takes no key that makes a send safe to repeat. One whose answer was lost is reported as unknown, never sent again.
- Typing is shown beside the last message heard since the entry began, and marks it read.
- An edit or a deletion is told of only for a number the WhatsApp Business app uses too.

## Costs and terms

What people write is free to hear. An answer is charged for past the first 1,000 a month of each number, by [Meta's prices](https://developers.facebook.com/documentation/business-messaging/whatsapp/pricing), and without a way to pay they stop there.

[Meta's terms for the platform](https://www.facebook.com/legal/Meta-Terms-for-WhatsApp-Business-Platform), section 4.7, do not let the provider of an AI model or assistant use the platform where that assistant is what is being offered. A business answering its own customers with one is a different thing. Read the terms before you decide which yours is.
