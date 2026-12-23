# beet_adapters_klaviyo

The lists, campaigns and profiles of a Klaviyo account: who may be mailed and what was sent them through the `newsletter/` verbs, everyone it keeps through `contacts/`. An independent project, neither made nor endorsed by Klaviyo.

State: `mocked`. Every verb is tested against a mock written from [Klaviyo's documentation](https://developers.klaviyo.com/en/reference/api_overview), and none has been run against a real account.

```bsx
<KlaviyoAccount bx:ref="klaviyo" name="studio" secret="STUDIO_KLAVIYO"/>
<Klaviyo account=$entity:klaviyo verbs=["newsletter", "newsletter/subscribe"]/>
```

## Setup

1. Make a [private API key](https://developers.klaviyo.com/en/docs/authenticate_) under Settings, API keys, with the scopes below. It is shown once, and its scopes cannot be changed after.
2. Keep it as the secret the account's `secret` names, in the environment or in the entry's secrets document by `secrets/set STUDIO_KLAVIYO`. `accounts/check studio` then says whose it is.

A `Custom` key holds an entry to what it needs. Nothing tells which scopes a key has, so one that is missing is a refusal of the verb that needs it.

| Verbs | Scopes |
|---|---|
| any | `accounts:read` |
| `newsletter/audiences`, `subscription`, `subscriptions`, and `watch=["subscriptions"]` | `lists:read`, `profiles:read` |
| `newsletter/subscribe`, `unsubscribe` | those, `lists:write`, `profiles:write`, `subscriptions:write` |
| `newsletter/campaigns` | `campaigns:read` |
| `newsletter/campaign-report` | that, `metrics:read` |
| `klaviyo/send-campaign` | `campaigns:read`, `campaigns:write`, `lists:read`, `segments:read` |
| `contacts`, and `watch=["contacts"]` | `profiles:read` |
| `contacts/create`, `update` | that, `profiles:write` |

## Newsletters

An audience is a list. Consent to be mailed is given to the whole account and not to a list, so `Subscribed` is one who gave it and is on the list, and one who gave it and is not on the list is `NotSubscribed` to it. Whoever unsubscribed from the account is `Unsubscribed` from every list.

`newsletter/subscribe` is for somebody who agreed, and keeps how they did in the package's tables, so the scene must declare a `PackageTableStore`. Somebody who left, whose mail came back or who was blocked is refused, since only they may return: Klaviyo itself would lift it unsaid. Where they agreed is kept by Klaviyo too, as the source of the consent.

**A list with double opt-in mails its own confirmation**, and Klaviyo says nothing of the person until they answer it. They read as `NotSubscribed` and never `Pending`, so subscribing them again mails them again.

`newsletter/unsubscribe` leaves that list alone. Klaviyo takes one asked to leave a list they are not on out of every list, so for somebody not on it nothing is sent. One the account blocks or whose mail came back is still taken out, since a block may be lifted.

Klaviyo does both in its own time, some seconds as a rule. `newsletter/subscription` tells when it has, and an unsubscribe asked for before a subscribe is done finds nobody to unsubscribe.

`newsletter/subscriptions` lists those on the list, then those who left it. `newsletter/campaign-report` covers the year from when the campaign went out, all its messages together.

## Its own verb

`klaviyo/send-campaign/<campaign>` sends a draft written in Klaviyo to everyone it is addressed to, at the time its own schedule gives. Nothing takes it back, so whoever is asked to allow it is shown its name, its lists and segments, and how many Klaviyo counts in them now. One scheduled, sending or sent already is answered as it is and never sent again, and one canceled is refused.

## Contacts

They are the account's profiles. Making one subscribes nobody.

- Each needs an email address or a phone, and a phone is written as `+15005550006`.
- `company_name` is the profile's `organization`, and every custom property is a custom field by its name.
- An address or phone another profile has is refused, and that profile never written over.

## Changes

`watch=["subscriptions", "contacts"]` polls each every five minutes, or as `every` says. `subscriptions` covers the lists named by `audiences=["Y6nRLr"]`, or every list where none is, and asks three times for each: who joined, who left, and who on it the account stopped mailing. The change's body alone says whose address it was.

A `contacts` change is anything that moved the profile's own time, which an email they opened does too.

There is no hook. Klaviyo's webhooks are made by the API only for its Advanced KDP customers and its app partners.

## Terms worth knowing

By the [API terms](https://www.klaviyo.com/legal/api-terms), read before relying on this:

- Klaviyo's data may not be combined with a competitor's, or shown in one view with it, without their written permission, so ask before an entry holds this beside another mailing service
- a key may not be in open source code
- the API may not be used to make what competes with Klaviyo

Profiles and lists allow 750 requests a minute, which the adapter keeps to, campaigns 150 and campaign reports 2, up to 225 a day. Where one is met Klaviyo says how long to wait, and a wait of more than a minute is answered as an error saying when to ask again.

## What it lacks

- A contact's `display_name`, which Klaviyo has no field for, so it is refused and never dropped.
- Who is waiting to confirm, which Klaviyo does not tell.
- Texts, push messages and WhatsApp: a phone is read as a contact's, and consent to be messaged by it by nothing here.
- Signing in by OAuth, which is for apps Klaviyo has registered.

## What it does not promise

- A `contacts/create` whose reply was lost is never sent again and says its outcome is unknown, no key being documented for one. An unsubscribe says the same, and so does a subscribe to a list that asks to confirm.
- An address is looked for as it is given and in lower case. Klaviyo compares with regard to case and does not say how it keeps one, so an address it keeps in capitals is found only when written the same.
- A profile deleted is told of by no feed, nor is somebody the account may mail again.
- `newsletter/campaign-report` counts an open for every mail app that loads images itself.

## Where it runs

On native and on wasm. Klaviyo means these addresses for a server and not for a browser's page, so there it needs a worker or an extension's permission, and a key does not belong in a page.

## Examples

- [`newsletter.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/klaviyo/examples/newsletter.bsx), the lists and campaigns as commands
- [`contacts.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/klaviyo/examples/contacts.bsx), the account's people as commands, and what has changed

```sh
just cli --entry=crates/klaviyo/examples/newsletter.bsx newsletter/audiences
```
