# beet_adapters_twilio

Twilio for Beet: what people text to a number, write to it on WhatsApp or say in an account's own chat, on the `vendor-threads` contract.

This crate is not Twilio's, nor endorsed by it. Twilio's name says what it works with.

| Feature | Product | Contracts | Status |
|---|---|---|---|
| `twilio` | Twilio Conversations | `vendor-threads` | mocked |

`mocked` means tested against a stand-in written from [the Conversations API's documentation](https://www.twilio.com/docs/conversations-classic/api), and never yet against Twilio.

```html
<TwilioAccount bx:ref="shop" name="shop"
	key="SKXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX" secret="SHOP_TWILIO"/>
<Twilio account=$entity:shop number="+15017122661"
	verbs=["vendor-threads/send"] watch=["posts"] {PostArrivals}/>
```

It speaks what Twilio now calls *Conversations (classic)*, where texts, WhatsApp messages and an account's own chat are each a message in a conversation that keeps its history. A number's texts outside of any conversation are not seen.

## Getting a key

1. An upgraded account: Twilio's [trial](https://www.twilio.com/docs/usage/trials) does not include Conversations.
2. In the console, under *Account management*, *API keys & tokens*, create an [API key](https://www.twilio.com/docs/iam/api-keys) in the US region. A *Standard* key does. A [*Restricted*](https://www.twilio.com/docs/iam/api-keys/restricted-api-keys) one needs what it is to do under Conversations: listing and reading conversations, messages and participants, reading the configuration, and creating, updating and deleting where the scene writes.
3. Put its SID, which begins `SK`, in `key`, and keep its secret, shown once, as the secret the account's `secret` names.

The account's own auth token is refused: it can do anything the account can, and cannot be revoked alone.

`accounts/check shop` says which account the key is of.

## Texts that begin a conversation

By default a text to a number begins no conversation, and is not seen. Tell Twilio that it should, for each number or WhatsApp sender, with an [address configuration](https://www.twilio.com/docs/conversations-classic/inbound-autocreation): in the console under *Conversations*, or once from a shell.

```bash
curl -X POST "https://conversations.twilio.com/v1/Configuration/Addresses" \
	-u "$TWILIO_KEY:$TWILIO_SECRET" \
	--data-urlencode "Type=sms" \
	--data-urlencode "Address=+15017122661" \
	--data-urlencode "AutoCreation.Enabled=true"
```

From then on each new person's text begins a conversation, which the rest of theirs continue until it is closed. It begins in the account's default service, so a tag naming a `service` needs the same SID as `AutoCreation.ConversationServiceSid` to see it.

## Threads

| | |
|---|---|
| a thread | a conversation's SID, ie `CHXX..` |
| somebody texted | their number, ie `+15558675310`, or `whatsapp:+15558675310` |
| somebody in the account's own chat | their identity there |

`vendor-threads/open` finds the conversation somebody is alone in with the account, or begins one. A number needs the tag's `number`, which it is texted from.

Everything is posted as `author`, or `system` where the tag names none. Somebody texted sees the number alone.

## Watching

`watch=["posts"]` beneath a `<ChangeServer/>` asks every ten seconds what was written, so no public address is needed. Without a `<ChangeServer/>`, `changes/poll` asks once. Conversations keep what was said, so a runtime that was away catches up.

What is said is sent to `changes/posts/twilio/<account>/<conversation>`. Whoever is alone with the account speaks to it. Among several it is spoken to by its `author`, ie `@beet`, so a person and the staff answering them are not talked over. What a program posts is never answered.

## Examples

Each is a scene, run from the repository root with `just cli --entry=crates/twilio/examples/<name>.bsx`:

| example | what it shows |
| --- | --- |
| `chatbot.bsx` | a conversation per person, each text a turn of an agent the scene authors |
| `threads.bsx` | listing conversations, reading one, opening one with a number and texting it, as cli commands |

The chat bot also reads `OPENAI_API_KEY`.

## Worth knowing

- Twilio charges for each text, each WhatsApp message, and [each person active in a month](https://www.twilio.com/en-us/messaging/pricing/conversations-api) past the first 200.
- A message holds 1,600 characters, and Markdown is sent as the words alone, since a text shows no markup. The carrier splits a long text into several, each charged.
- Words and each file are messages of their own.
- A file goes to somebody texted up to 5 MB, on WhatsApp up to 16 MB, and in the account's own chat up to 150 MB. Twilio takes a larger one and [quietly keeps it](https://www.twilio.com/docs/conversations-classic/conversations-limits#media-limits) from whoever cannot have it, so it is refused here instead. Pictures by text reach only the countries that have MMS.
- A message is taken by Twilio before a carrier takes it. Whether it reached the phone shows in the console, and in the `delivery` of a message asked for through the client.
- On WhatsApp a person can be written to freely for 24 hours after they last wrote, and with an approved template after that, which this does not send.
- Two numbers talk in one conversation at a time. Somebody already in one with others through the number is texted there.
- Many countries want a number registered before it texts anybody, and forbid texting who did not ask. Twilio's [messaging policy](https://www.twilio.com/en-us/legal/messaging-policy) says what it wants. A number that texted `STOP` is sent nothing more until it texts `START`, by Twilio's [error 21610](https://www.twilio.com/docs/api/errors/21610).

A method with no verb is reached through `TwilioClient`, a component of the tag.

## What is lacking

- **A reply to a message.** A message has no field for the one it answers.
- **Changing a text.** An edit and a deletion are refused where anybody in the conversation was texted, who would keep what they were sent. In the account's own chat both are made.
- **Being told of edits.** A conversation is asked what was said in it, and lists no change to what was.
- **Marking as read.** How far was read is kept for each participant, and this posts without being one.
- **Showing typing.** Only Twilio's client SDKs do.
- **A send made once.** Creating a message documents no key. One whose answer was lost is never repeated: its outcome is reported unknown.

It compiles for `wasm32`.
