# beet_adapters_deputy

The roster of one business by Deputy, through the `staff/` verbs: who works there and where, their shifts, the hours they worked, clocking on and off, and who is away. An independent project, neither made nor endorsed by Deputy.

State: `mocked`. Every verb is tested against a mock written from Deputy's published schemas and guides, and none has been run against a real account.

```bsx
<DeputyAccount bx:ref="cafe" name="cafe" secret="CAFE_DEPUTY" install="cornercafe.au"/>
<Deputy account=$entity:cafe verbs=["staff"] watch=["shifts"]/>
```

## Setup

1. `install` is what comes before `.deputy.com` in the address of your business, ie `cornercafe.au`.
2. Signed in to it, open `https://<install>.deputy.com/exec/devapp/oauth_clients`, create a client (its redirect address is required and unused, so `http://localhost` will do) and choose Get an Access Token. It is shown once.
3. `accounts/login cafe` asks for it.

A token does whatever the person who made it may, there being none narrower, so make it as somebody whose access level is no more than these verbs need. To try the verbs first, a trial business is free.

### What is never read

Deputy answers what somebody is paid, the kind of leave they take and why, beside their shifts and hours. None of it is parsed, so none reaches a verb, an agent or a log. Of a person only their name is asked for. A shift Deputy refuses to publish is told by the person's id alone, its reason being left in Deputy. A shift's note is whatever somebody wrote there.

### Webhooks

Shifts are polled every five minutes, or as `every` says. To hear at once, serve `changes/hook/deputy` at a public address and run `changes/register`, which adds a webhook for each of a shift made, changed and removed. Each delivery proves itself by a header holding a secret of the hook's own, since Deputy signs one for its Enterprise installs alone.

## What it does

- `staff/create-shift` writes a draft, which staff cannot see. Deputy checks it by the business's own rules, which are never overridden.
- `staff/publish-shifts` tells staff by email and push. An SMS is never asked for, as the business pays for each. Deputy publishes a moment after it is asked, so the verb waits, for up to half a minute.
- `staff/approve-timesheet` approves the hours and not the pay, which Deputy keeps apart. A location set to approve pay by itself still does so.
- `staff/update-shift` writes the whole shift over and keeps its breaks and custom fields. A published one stays so, and its person may see the change at once.
- An area is one of a location, and one put away is not listed.

## What it does not promise

- A repeated `staff/create-shift` or `staff/publish-shifts` is answered from its receipt, since Deputy takes no idempotency key. One whose reply was lost says so, and where to look.
- Nothing tells a published shift that was changed since from one that was not, so neither is said to be `Edited`.
- A shift removed is heard by the hook, or by a resync: the listing a poll reads no longer holds it.
- Deputy documents no limit on how often it is asked. One it answers with `429` is waited out.

## Where it runs

On native and on wasm. Deputy documents no answer to another site's page, so in a browser it needs an extension's permission or a worker.

## Examples

- [`roster.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/deputy/examples/roster.bsx), the roster as commands, and what has changed
- [`time_clock.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/deputy/examples/time_clock.bsx), who is working, clocked on and off

```sh
just cli --entry=crates/deputy/examples/roster.bsx accounts/login cafe
```
