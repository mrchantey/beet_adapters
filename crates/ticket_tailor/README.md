# beet_adapters_ticket_tailor

The events of one box office on Ticket Tailor, through the `ticketing/` verbs: what is on, what each event sells, who bought and who is coming, with the door, and a ticket given or voided, beside them. An independent project, neither made nor endorsed by Ticket Tailor.

State: `mocked`. Every verb is tested against a mock written from Ticket Tailor's published reference and guides, and none has been run against a real box office.

```bsx
<TicketTailorAccount bx:ref="gardens" name="gardens" secret="GARDENS_TICKET_TAILOR"/>
<TicketTailor account=$entity:gardens verbs=["ticketing"] watch=["attendees"]/>
```

## Setup

1. In the box office's settings, at [app.tickettailor.com/box-office/api](https://app.tickettailor.com/box-office/api), create an API key. It reaches that box office and no other, so each box office is an account of its own.
2. Give it the roles the verbs need, as below.
3. `accounts/login gardens` asks for the key.

### Roles

Ticket Tailor says what each role covers in general and not which each call needs, so this is assumed from their names. `admin` covers every call. A call refused for a role answers `MissingScope`.

| verbs | role |
|---|---|
| `ticketing/{events,event,ticket-types}` | `event_readonly` |
| `ticketing/{orders,order,attendees,attendee,attendance}`, `watch=[..]` | `event_readonly` and `order_readonly` |
| `ticket_tailor/{check-in,check-out,issue-ticket,void-ticket}` | `event_readonly` and `order_manager` |

A key without `customer_data` is answered the names and emails of buyers and holders masked, and they are passed on as they come, nothing telling one masked from one that is not. Whether `admin` alone is answered them whole is not said.

### Webhooks

Both feeds are polled every half hour, or as `every` says. To hear at once, serve `changes/hook/ticket_tailor` at a public address and add it by hand in the box office, under Settings, API, Webhooks: once for each of the order and issued ticket events, since a webhook there is of one event. Ticket Tailor lets only a key with `customer_data` subscribe to those that hold a customer's details. Then keep the shared secret the dashboard shows as the secret `hook_secret` names on the account's tag. Where each webhook shows its own, keep them all in that one secret with spaces between.

Ticket Tailor sends a delivery again for 72 hours, gives up at once on one that is redirected or cannot connect, and turns off a webhook that has failed for 10 days, which is then turned on again by hand.

## What it does

- `ticketing/` reads events, their ticket types, orders and tickets. Each date of a recurring event is an event of its own here, as Ticket Tailor lists it, with the one session, whose id is the event's: `ticketing/attendance/<event>/<event>`.
- A price is before the booking fee, and before sales tax where the event has that as `exclusive`. A type's quantity counts those issued and those left.
- A ticket the box office gave rather than sold is of no order.
- `ticket_tailor/check-in/<attendee>` and `ticket_tailor/check-out/<attendee>` are the door. Asking twice changes nothing more, and a voided ticket is turned away.
- `ticket_tailor/issue-ticket` gives somebody a ticket nobody bought. Each costs the box office one credit, a free one too. A type whose places are on a seating chart is refused. It is mailed only where `send_email` is true, and then only if the box office sends event confirmations separately and Ticket Tailor's staff have approved the event, which its answer does not say.
- `ticket_tailor/void-ticket/<attendee>` voids a ticket for good and puts its place back on sale. Its order stands and nothing is refunded.

## What it lacks

- The `orders` contract, which lists orders by when they changed: Ticket Tailor neither lists them by that nor says it of any. `watch=["orders"]` tells of a change by comparing.
- Orders of a store alone, which are for no event. A product sold with a ticket is in its order's total, and a voucher issued for one is assumed to be a ticket that names a product and no ticket type, which is left out of `ticketing/`.
- Making or changing an event, holds, discounts, vouchers, memberships and refunds.

## What it does not promise

- That an event called off reads as canceled. Ticket Tailor has no such state, an event being a draft, published or closed to sales.
- Every ticket type a ticket may name, one deleted being listed no more.
- Every change to an order. `ticketing/orders` since a moment goes by when each was placed, paid or refunded, so one canceled, or whose buyer was corrected, is not among them. `watch=["orders"]` is told of those, for events not over by more than thirty days.
- When an order was paid. `placed` is when it was made, an order paid for later saying no other time.
- That a canceled order was once complete. It is listed where a ticket or a payment came of it, which is assumed to be what tells one from an order never paid for.
- That an order is paid for. One to be paid offline is among them as soon as its tickets are issued, and one on a payment plan may be while some of it is owed. The total is all of it.
- That every change to an attendee is to somebody coming. A product's voucher scanned is told too, and then reads as no attendee.
- That a delivery sent again is taken. Ticket Tailor does not say whether it signs each try afresh, and one signed over five minutes ago is refused, its change then told by the next poll.
- That a change is told once. A ticket scanned may be told by its scan and by its own time, and two changes to one ticket within a second may be told as one.
- An amount in a currency of no cents. An order says how its amounts are counted and an event does not, so the price of a ticket type is assumed to be in the currency's own smallest unit.
- A repeated `ticket_tailor/issue-ticket` is answered from its receipt where a `token` is given, since Ticket Tailor takes no idempotency key. One whose reply was lost says so, and to read the event's tickets.
- Whose a key is beyond the name of its box office, which is left out where its roles do not cover that.

## Limits

Ticket Tailor allows 5,000 requests in 30 minutes, and does not say whether it counts them by key or by box office. The adapter keeps to 160 a minute. Tickets are not listed by when they changed, so each poll of `attendees` reads every ticket of the box office at 100 to a request, a box office of 50,000 costing 500 of them. `ticketing/attendees` since a moment reads every ticket of the event, and for each hundred of them the scans since.

## Where it runs

On native and on wasm. Ticket Tailor documents no answer to another site's page, so in a browser it needs an extension's permission or a worker.

## Examples

- [`events.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/ticket_tailor/examples/events.bsx), what is on, who is coming, and what has changed
- [`door.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/ticket_tailor/examples/door.bsx), letting people in

```sh
just cli --entry=crates/ticket_tailor/examples/events.bsx accounts/login gardens
```
