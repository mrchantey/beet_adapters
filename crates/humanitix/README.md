# beet_adapters_humanitix

The events of one host by Humanitix, through the `ticketing/` and `orders/` verbs: what is on, what each event sells, who bought and who is coming, with the door and a ticket handed on beside them. An independent project, neither made nor endorsed by Humanitix.

State: `mocked`. Every verb is tested against a mock written from Humanitix's published schema and guides, and none has been run against a real account.

```bsx
<HumanitixAccount bx:ref="host" name="host" secret="HOST_HUMANITIX"/>
<Humanitix account=$entity:host verbs=["ticketing"] watch=["attendees"]/>
```

## Setup

1. In the Humanitix console, open Account, Advanced, API key. A host is given a key once Humanitix has verified them.
2. Create a key with the scopes the verbs need, and no other: `events:read` and `tickets:read` for who is coming, `orders:read` for who bought, `tickets:checkin` for the door and `tickets:transfer` to hand a ticket on. It is shown once.
3. `accounts/login host` asks for the key.

A key of the older kind has no scopes and does whatever its account may, except hand a ticket on.

### Another country

Humanitix lists one market at a time, the account's own by default. A host who sells in two declares a tag for each, `<Humanitix account=$entity:host market="NZ" .../>`.

### Webhooks

Without one, changes are polled every fifteen minutes or as `every` says. Humanitix lists orders and tickets only under their event, so each poll asks of every event out of the 200 requests a minute the account is allowed.

Humanitix adds a webhook only by hand, and has them in early access. In its console, under Account, Advanced, Webhooks, add the address `changes/hook` says, choose the `order` and `ticket` events, and keep the signing secret it shows as the secret `hook_secret` names on the account's tag.

## What it does

- `ticketing/` reads events, their ticket types, orders and attendees. An order's id and an attendee's are the event's and their own joined by `:`, since Humanitix finds neither without its event.
- `orders/` lists the orders of every event by when they changed. An order names no lines: what it bought is its tickets, listed by `ticketing/attendees`. An order invoiced and not yet paid reads as unpaid, though Humanitix calls it `paid`.
- `humanitix/check-in/<attendee>` and `humanitix/check-out/<attendee>` are the door. Asking twice changes nothing more.
- `humanitix/transfer` cancels a ticket and gives another person a new one, answering its id. Humanitix writes to both people and to the host, allows ten in a day, and hands on no ticket already checked in.

## What it does not promise

- Making or changing an event. Humanitix's stable API reads events and writes none, its writes being in an alpha that may change at any time.
- That an event called off reads as canceled. Humanitix says only whether one is published, so any other is a draft.
- Whose a key is. No call says so, so `accounts/login` proves the key and names nobody.
- A repeated `humanitix/transfer` is answered from its receipt where a `token` is given, since Humanitix takes no idempotency key. One whose reply was lost says so, and to read the ticket.

Humanitix's terms ask that a program goes by its own name, links to an event's own page, and keeps nothing of past events without the host's permission. The change log keeps ids alone.

## Where it runs

On native and on wasm. Humanitix documents no answer to another site's page, so in a browser it needs an extension's permission or a worker.

## Examples

- [`events.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/humanitix/examples/events.bsx), what is on, who is coming, and what has changed
- [`door.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/humanitix/examples/door.bsx), letting people in

```sh
just cli --entry=crates/humanitix/examples/events.bsx accounts/login host
```
