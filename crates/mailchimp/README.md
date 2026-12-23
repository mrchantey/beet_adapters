# beet_adapters_mailchimp

The audiences, campaigns and contacts of a Mailchimp account: who may be mailed and what was sent them through the `newsletter/` verbs, one audience's people through `contacts/`. An independent project, neither made nor endorsed by Mailchimp.

State: `mocked`. Every verb is tested against a mock written from [Mailchimp's documentation](https://mailchimp.com/developer/marketing/), and none has been run against a real account.

```bsx
<MailchimpAccount bx:ref="mailchimp" name="studio" secret="STUDIO_MAILCHIMP"/>
<Mailchimp account=$entity:mailchimp verbs=["newsletter", "newsletter/subscribe"]/>
```

## Setup

1. Make an [API key](https://mailchimp.com/help/about-api-keys/) as a user of the `Manager` level or above. It is shown once, and one made since June 22, 2026 ends after a year.
2. Keep it as the secret the account's `secret` names, in the environment or in the entry's secrets document by `secrets/set STUDIO_MAILCHIMP`. `accounts/check studio` then says whose it is.
3. Where the account has several audiences, name one as `audience="News"` for the `contacts/` verbs. `accounts/tenants studio` lists them.

Every account is asked at `https://api.mailchimp.com`. A key ends with its data center, ie `us19`, which `server="us19"` on the account asks instead.

**A key does everything its user may, sending included.** Mailchimp has no scopes and no key that only reads, so the verbs mounted are all that hold an entry to less. Keep it out of anything handed to others, and make it as a user with no more access than the entry needs.

## Newsletters

`newsletter/subscribe` is for somebody who agreed, and keeps how they did in the package's tables, so the scene must declare a `PackageTableStore`. Somebody who left, whose mail came back or who was archived is refused, since only they may return. An audience with double opt-in is asked to mail its confirmation, and the person is `Pending` until they answer it.

A contact Mailchimp calls `transactional` is one who never agreed, and reads as `NotSubscribed`.

## Its own verb

`mailchimp/send-campaign/<campaign>` sends a campaign written in Mailchimp to everyone it is addressed to, at once, an RSS campaign keeping to its schedule. Nothing takes it back, so whoever is asked to allow it is shown its name, its audience and how many are in it. One sending or sent already is answered as it is and never sent again.

## Contacts

They are the members of one audience, a created one being `transactional`, so making a contact subscribes nobody.

- `given_name`, `family_name` and `phone` are the merge fields `FNAME`, `LNAME` and `PHONE`, which a new audience has and its owner may remove.
- Every other merge field is a custom field by its tag, ie `BIRTHDAY`. An empty one is left out.
- A tag the audience does not define is refused before anything is sent, and so is more than 255 bytes of text, which Mailchimp would cut off.

## Changes

`watch=["subscriptions", "contacts"]` polls each every five minutes, or as `every` says. `subscriptions` covers the audience named, or every audience where none is, and says whose address changed in the change's body alone. `contacts` covers the one audience.

To hear at once, serve `changes/hook/mailchimp` at a public address and ask `changes/register`. It makes a webhook in each audience watched and keeps the key each is signed with beside the hook's own secret, so the secret store must be one that can be written. An audience made later is heard once it is registered again. A delivery is only ever a reason to poll.

## Terms worth knowing

By the [API use policy](https://mailchimp.com/legal/api_use/), read before relying on this:

- each user must be offered a published privacy policy, and their data deleted when they ask
- the API may not be used to compete with Mailchimp
- an agent working through Mailchimp's own MCP server is to be reviewed by a person before what is hard to reverse, which is the default for the verbs here too

Ten requests at once are allowed for each user, which the adapter keeps to. Mailchimp publishes no limit by the minute or the day, and says no time to wait when this one is met.

## What it lacks

- A contact's `display_name` and `company_name`: Mailchimp has neither, so they are refused and never dropped. An audience with a field of its own for a company takes it as a custom field.
- An SMS number, which is read by none of these and written by nothing.
- Signing in by OAuth, which needs an app's secret and gives no less access than a key.

## What it does not promise

- A `contacts/create` whose reply was lost is never sent again and says its outcome is unknown, no key being documented for one. A subscribe or unsubscribe is, an audience holding an address once.
- A contact deleted for good is told of by no feed, while one archived is a change like any other.
- `newsletter/campaign-report` counts an open for every mail app that loads images itself, and its clicks are all of them and not the people who clicked.
- Whether Mailchimp asks for a webhook's address before it posts to it is not documented.

## Where it runs

On native and on wasm. Mailchimp answers no browser's page, so there it needs a worker or an extension's permission, and a key does not belong in a page.

## Examples

- [`newsletter.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/mailchimp/examples/newsletter.bsx), the audiences and campaigns as commands
- [`contacts.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/mailchimp/examples/contacts.bsx), one audience's people as commands, and what has changed

```sh
just cli --entry=crates/mailchimp/examples/newsletter.bsx newsletter/audiences
```
