# beet_adapters_hubspot

The people of a HubSpot account, what each may be mailed and how its marketing emails did, through the `contacts/` and `newsletter/` verbs. An independent project, neither made nor endorsed by HubSpot.

State: `mocked`. Every verb is tested against a mock written from [HubSpot's documentation](https://developers.hubspot.com/docs/api-reference/latest/overview), and none has been run against a real account.

```bsx
<HubSpotAccount bx:ref="hubspot" name="studio" secret="STUDIO_HUBSPOT"/>
<HubSpot account=$entity:hubspot verbs=["newsletter", "contacts"]/>
```

## Setup

1. Make a [service key](https://developers.hubspot.com/docs/apps/developer-platform/build-apps/authentication/account-service-keys) under Development, Keys, Service keys, as a super admin or somebody with developer tools access.
2. Choose the scopes below for what is mounted, and leave automatic rotation off, or replace the secret each time it rotates.
3. Keep the key as the secret the account's `secret` names, in the environment or in the entry's secrets document by `secrets/set STUDIO_HUBSPOT`. `accounts/check studio` then says whether it is taken.

| For | Scopes |
|---|---|
| `contacts` and `watch` | `crm.objects.contacts.read`, `crm.schemas.contacts.read` |
| `contacts/create`, `contacts/update` | `crm.objects.contacts.write` as well |
| `newsletter`, who is subscribed | `communication_preferences.read` |
| `newsletter/subscribe`, `newsletter/unsubscribe` | `communication_preferences.write` as well |
| `newsletter`, campaigns and reports | `marketing.email.read` |

HubSpot's pages do not all name the last three alike, so where the list of scopes offers no such name take the nearest. A call that lacks one is refused by naming it. Nothing tells which scopes a key has, so none is checked beforehand.

## Contacts

- An address is kept in lower case and by one contact alone, so a second of the same is refused and never written over the first.
- A contact needs an address, a first name or a last name.
- The company is the text a contact holds, and not the company record it may be associated with.
- Custom fields are the properties the account made for itself, by their internal names, numbers and booleans being read as such. One that holds several options is written `one;two`. HubSpot's own properties are refused as custom fields, and those marked sensitive are left out.
- A contact that was merged answers as the one it was merged into.
- `contacts/create` records no consent and sends nothing itself, though a workflow of the account's own may run on a contact made or changed.

## Newsletters

A subscription type is an audience and a marketing email is a campaign, those a workflow sends included. `newsletter/subscribe` is for somebody who agreed, and keeps how they did in the package's tables, so the scene must declare a `PackageTableStore`. HubSpot is told the same as its legal basis, consent with notice.

- Somebody who left is refused, since only they may return. HubSpot would put them back and says so when it has, so one who leaves in the moment between is taken out again.
- Somebody who opted out of everything, or of all one brand sends, is `Unsubscribed` from each of its types, though each alone may still say otherwise.
- Nobody is asked to confirm by a call, whatever the account asks of its forms.

## Changes

`watch=["contacts"]` polls each five minutes, or as `every` says, for whoever was added or changed. A key cannot sign up for webhooks, which need an app.

## Terms worth knowing

By its [developer terms](https://legal.hubspot.com/hs-developer-terms), read before relying on this:

- a key is confidential, and its holder answers for what is done with it
- customers' data is kept no longer than is reasonable and trains no model
- an integration may not harm HubSpot by standing in for one of its core functions

The least plan allows a key 100 calls each ten seconds, and 250,000 a day across everything that uses the account, and searching allows five a second. Here at most five wait on an answer together and 300 start each minute, which does not spread them out, so a call over a limit is sent again after a wait. A day's worth spent is an error that is not retried, and the count starts again at the account's own midnight.

## What it lacks

- Listing who is subscribed. HubSpot answers for one address at a time, and for a hundred given only on Marketing Hub Enterprise.
- Sending or publishing an email, which takes Marketing Hub Enterprise or the transactional email add-on.
- A display name, a contact having a first and a last.
- Whether somebody's mail bounced, as a state of their subscription.
- Signing in by OAuth, which needs an app's secret.

## What it does not promise

- A change takes a few moments to be found by search, which the feed and `contacts/updated` both ask by. The feed looks back over them.
- An archived or merged contact is told of by no feed.
- Whether a refusal of an address already held is always worded alike is not documented, so the contact holding it is looked for.
- The basis given for taking somebody out is `NON_GDPR`, HubSpot requiring one where data privacy settings are on and documenting none for leaving.
- What each count of `newsletter/campaign-report` means is documented for its older API alone, opens being unique there.
- Each version of the API is served for 18 months, this one being `2026-09`.

## Where it runs

On native and on wasm. Whether HubSpot answers a browser's page is not documented, and a key does not belong in one.

## Examples

- [`newsletter.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/hubspot/examples/newsletter.bsx), the subscription types and emails as commands
- [`contacts.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/hubspot/examples/contacts.bsx), the contacts as commands, and what changed among them

```sh
just cli --entry=crates/hubspot/examples/contacts.bsx contacts/list
```
