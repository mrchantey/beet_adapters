# beet_adapters_cloudbeds

The reservations and nights of a Cloudbeds property: its reservations through the `bookings/` verbs, and what each room type has left, at what price, through `stays/`. An independent project, neither made nor endorsed by Cloudbeds.

State: `mocked`. Every verb is tested against a mock written from Cloudbeds' published schema and guides, and none has been run against a real property.

```bsx
<CloudbedsAccount bx:ref="inn" name="inn" secret="INN_CLOUDBEDS"/>
<Cloudbeds account=$entity:inn verbs=["bookings", "stays"] watch=["bookings"]/>
```

## Setup

A property makes a key of its own, where its Cloudbeds package includes API access or buys it as an extra.

1. As a user with the `API and Integration` role, open Account > Apps & Marketplace > API Credentials and choose New Credentials. Give it any name and the redirect uri `https://localhost`.
2. Choose Create in the API Key column, tick the scopes of the verbs mounted, and copy the key, which is shown once.
3. `accounts/login inn` asks for it.
4. Where a key reaches several properties, name one as `tenant="Hill House"`. `accounts/tenants inn` lists them.

A key lapses after 30 days unused, and its scopes are changed by making another.

A new reservation needs a way to pay, which is `cash` unless `payment_method` says another of Cloudbeds' own, ie `payment_method="credit"`. It charges nobody.

A unit is a room type. Its nights are read, priced and booked at its base rate, or at the rate plan named by `rate="Weekly"`, by its private name, public name or id. Two tags beside each other sell at two rates.

### Scopes

| verbs | scope |
|---|---|
| every one | `read:hotel` |
| `bookings/{list,get}`, `watch=["bookings"]` | `read:reservation` |
| `bookings/{answer,reschedule,cancel}` | `read:reservation` and `write:reservation` |
| `stays/units` | `read:room` |
| `stays/{nights,quote}` | `read:rate` |
| `stays/set-nights` | `read:rate` and `read:room` |
| `stays/book` | `read:room`, `read:rate`, `read:reservation` and `write:reservation` |

Cloudbeds documents no scope for writing a rate, so a key made to read rates can write them too.

### Webhooks

Reservations are polled every five minutes, or as `every` says. To hear at once, serve `changes/hook/cloudbeds` at a public address and run `changes/register`, which subscribes it to each of Cloudbeds' twelve reservation events. Cloudbeds signs nothing, so each delivery proves itself by a secret of the hook's own, sent back in a header, and is only ever a reason to poll.

## Terms worth knowing

- Its [terms](https://developers.cloudbeds.com/docs/terms-and-conditions) forbid replicating or competing with a core Cloudbeds product, and storing its content for longer than the use agreed to needs.
- A property is allowed five requests a second, and a key that goes past it often may be suspended. The adapter asks one thing at a time, and no more than five a second.

## What it lacks

- Guest messages: Cloudbeds has no call to read or write them.
- Booking for a guest it already knows: a new reservation takes a name, never the id of a guest.
- A price of a booking's own: `stays/book` with a `total` is refused, since a reservation is priced by its rate. Price the nights by `stays/set-nights` first.
- Rooms for different nights in one booking, and moving a booking whose rooms are for different nights, a split stay among them.
- Changing a booking made on a channel, ie Booking.com: canceling or moving one is refused, naming the channel, where it is to be changed.

## What it does not promise

- A repeated `stays/book` is answered from its receipt, since Cloudbeds takes no idempotency key. One whose reply was lost says so, and where to look.
- No night is refused for being taken. A booking is made, then read back beside the others, and any it leaves too few rooms for are named as clashes.
- `stays/book` needs the guest's first and last name, and their `home`, a country and postcode, which Cloudbeds' schema has as required. Guests are shared between several rooms evenly.
- Nights are taken off sale by their rate's own `blocked`, never by a count. While another plan still sells the same rooms, that is refused, naming the plan to close first.
- Nights are written in Cloudbeds' own time. The adapter looks for a few seconds, then answers `Pending`: read the nights to know. A price that Cloudbeds leaves as it was is named as refused.
- `bookings/reschedule` prices the stay anew at the rate each room was booked at. A room Cloudbeds names no rate for is not moved.
- A night the property has set no price for is answered as not for sale, with no price. `stays/set-nights` prices it, finding its rate among those of the year ahead.
- The reason of `bookings/cancel` is kept as a note on the reservation. The guest is written to only where the notice says so.
- `bookings/list` gives no totals, which Cloudbeds leaves out of a list. `bookings/get` has it.
- A feed is not told of everything: by Cloudbeds' own account some changes move no modified time.
- How a list is spelled within a form, and the words a missing reservation is refused with, are documented nowhere and assumed.

## Where it runs

On native and on wasm. Cloudbeds documents no answer to another site's page, so in a browser it needs an extension's permission or a worker.

## Examples

- [`bookings.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/cloudbeds/examples/bookings.bsx), the reservations as commands, and what has changed
- [`stays.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/cloudbeds/examples/stays.bsx), the nights as commands

```sh
just cli --entry=crates/cloudbeds/examples/bookings.bsx accounts/login inn
```
