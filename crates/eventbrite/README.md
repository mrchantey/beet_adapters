# beet_adapters_eventbrite

The events of one organization on Eventbrite, through the `ticketing/` and `orders/` verbs: what is on, what each event sells, who bought and who is coming, with making an event and putting it before the public beside them. An independent project, neither made nor endorsed by Eventbrite.

State: `mocked`. Every verb is tested against a mock written from Eventbrite's published reference, and none has been run against a real account.

```bsx
<EventbriteAccount bx:ref="host" name="host" secret="HOST_EVENTBRITE"/>
<Eventbrite account=$entity:host verbs=["ticketing"] watch=["attendees"]/>
```

## Setup

1. On [Eventbrite's API keys page](https://www.eventbrite.com/platform/api-keys), signed in as whoever runs the events, create a key.
2. Under Show API key, client secret and tokens, copy the private token. It has no scopes and does whatever that person may, so keep it as you would their password.
3. `accounts/login host` asks for it.

Where that person is of several organizations, name one on the tag, `<Eventbrite account=$entity:host tenant="Pottery" .../>`. `accounts/tenants/host` says which there are.

### Webhooks

Changes are polled every five minutes, or as `every` says. To hear at once, serve `changes/hook/eventbrite` at a public `https` address and run `changes/register`, which adds a webhook for the organization's orders and attendees. Eventbrite signs no delivery, so one is believed about nothing: it wakes the feeds, which read what changed.

## What it does

- `ticketing/` reads events, their ticket types, orders and attendees. Each date of a series is an event of its own, and the series is not listed. An attendee's id is the event's and their own joined by `:`, since Eventbrite finds none without its event.
- `orders/` lists the orders of every event by when they changed. An order's lines are its tickets, those of one type together, and it reads as refunded by what became of them.
- `eventbrite/create-event` makes a draft nobody else can see, `eventbrite/create-ticket-type` sells something to it and `eventbrite/update-event` changes its name, times, place or description. A venue the organization has by that name is used again, and one it has not is added.
- `eventbrite/publish/<event>` puts it before the public, `eventbrite/unpublish/<event>` takes it back and `eventbrite/cancel/<event>` calls it off for good. Eventbrite refuses the last two for an event with orders, which are refunded first, though a paid event that is over and paid out can still be unpublished.

## What it does not promise

- That a change is seen at once. Eventbrite may take five minutes to answer with what was just written. What this adapter wrote itself it sees straight away, and each poll asks again for the ten minutes before.
- Making a series, which is a date at a time here.
- Refunding an order, which Eventbrite lets only chosen organizations do through its API, or scanning a ticket, which its API does not do.
- A repeated `eventbrite/create-event` or `eventbrite/create-ticket-type` is answered from its receipt where a `token` is given, since Eventbrite takes no idempotency key. One whose reply was lost says so, and where to look.

Eventbrite allows a token 2,000 calls an hour. Calls are spaced to 120 a minute, and an hour spent is said as a spent quota and not waited out.

## Where it runs

On native and on wasm. Eventbrite documents no answer to another site's page, so in a browser it needs an extension's permission or a worker.

## Examples

- [`events.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/eventbrite/examples/events.bsx), what is on, who is coming, and what has changed
- [`organizing.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/eventbrite/examples/organizing.bsx), an event from a draft to its first ticket type

```sh
just cli --entry=crates/eventbrite/examples/events.bsx accounts/login host
```
