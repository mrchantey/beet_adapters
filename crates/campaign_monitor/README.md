# beet_adapters_campaign_monitor

The lists and campaigns of a Campaign Monitor client: who may be mailed and what was sent them, through the `newsletter/` verbs. An independent project, neither made nor endorsed by Campaign Monitor.

State: `mocked`. Every verb is tested against a mock written from [Campaign Monitor's documentation](https://www.campaignmonitor.com/api/v3-3/getting-started/), and none has been run against a real account.

```bsx
<CampaignMonitorAccount bx:ref="campaign_monitor" name="studio" secret="STUDIO_CAMPAIGN_MONITOR"/>
<CampaignMonitor account=$entity:campaign_monitor verbs=["newsletter", "newsletter/subscribe"]/>
```

## Setup

1. Make an [API key](https://help.campaignmonitor.com/articles/Knowledge/api-keys) under Account settings, API keys, as somebody with full access.
2. Keep it as the secret the account's `secret` names, in the environment or in the entry's secrets document by `secrets/set STUDIO_CAMPAIGN_MONITOR`. `accounts/check studio` then says whether it is taken.
3. Where the account has several clients, name one as `client="Client One"`. `accounts/tenants studio` lists them.

**A key does everything its account may, sending included.** Campaign Monitor has no key that only reads, so the verbs mounted are all that hold an entry to less. Keep it out of anything handed to others.

A trial of 30 days needs no payment details and mails few people. Sending to more than five recipients is charged for.

## Newsletters

`newsletter/subscribe` is for somebody who agreed, and keeps how they did in the package's tables, so the scene must declare a `PackageTableStore`.

- Somebody who left, whose mail came back or who was removed is refused, since only they may return. Campaign Monitor is told the same, `Resubscribe` never being sent as true.
- Somebody in no list is looked for in the client's suppression list, and refused where they are there, the state being by the reason it gives. Nothing answers for one address alone, so that is a call for each thousand suppressed.
- Somebody active in a list is `Subscribed` though suppressed, since one [resubscribed to a list](https://help.campaignmonitor.com/articles/Knowledge/suppression-list) stays suppressed for the rest.
- A list with confirmed opt-in asks them to confirm, and they are `Pending` until they do.
- They agreed to be mailed and not to be tracked, so somebody the client holds no answer of is added with tracking refused. It is one answer for the whole client, so a yes or no they gave before is left.

`newsletter/unsubscribe` may reach wider than its list: one set to unsubscribe from all lists does.

## Its own verb

`campaign_monitor/send-campaign/<campaign> --confirm=<address>` sends a draft to everyone it is addressed to, at once, and Campaign Monitor then tells the address given. Nothing takes it back and it may be charged for, so whoever is asked to allow it is shown its name, its lists and segments, and how many are in them at most. One scheduled or sent already is answered as it is and never sent again.

## Changes

`watch=["subscriptions"]` polls every list of the client each fifteen minutes, or as `every` says: whoever joined, left, bounced or was removed. It is five calls for each list. A change says whose address it was in its body alone.

To hear at once, serve `changes/hook/campaign_monitor` at a public address and ask `changes/register`, which makes a webhook in each list. Campaign Monitor signs nothing it posts, so a delivery is believed about nothing and is only ever a reason to poll. A list made later is heard once it is registered again, and so is one whose webhook was stopped after a week of failures.

## Terms worth knowing

By its [policies](https://www.campaignmonitor.com/policies/), read before relying on this:

- mail goes to people who gave permission, a call to the API being held to that as anything else is
- it may not be used to build a competing product, nor to measure the service
- what the API may be used for is Campaign Monitor's to say, and an account may be ended for using it wrongly

No limit is published for any call made here. One that is met is waited out as its reply says.

## What it lacks

- A subscriber's name, mobile number and custom fields, which are of one list and one address and are no contact's.
- Signing in by OAuth, which needs an app's secret.
- Building a campaign, and mail to one person, its transactional API.

## What it does not promise

- A subscriber is added by a queue, so `newsletter/subscription` may not show them at once.
- Unsubscribing somebody still to confirm is not documented. It is asked for and read again, and is an error where they are still pending.
- Times are told by the client's own clock with no offset, and its zone by a display name. One this crate does not know leaves `changed` out and is an error for the feed. The hour that comes twice as summer time ends is taken for the first.
- Somebody whose name or fields alone changed is told of by no feed.
- Whether `newsletter/campaign-report` counts clicks or the people who clicked is not documented.
- Whether a client's own key may list its client, which naming one needs, is not documented either. Use the account's.

## Where it runs

On native and on wasm. Whether Campaign Monitor answers a browser's page is not documented, and a key does not belong in one.

## Examples

- [`newsletter.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/campaign_monitor/examples/newsletter.bsx), the lists and campaigns as commands
- [`watch.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/campaign_monitor/examples/watch.bsx), whoever joins or leaves, kept as changes

```sh
just cli --entry=crates/campaign_monitor/examples/newsletter.bsx newsletter/audiences
```
