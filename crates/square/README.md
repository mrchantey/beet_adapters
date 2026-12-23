# beet_adapters_square

One location of a Square seller: what it sells and has sold, who is booked there, who its customers are and who works there, through the `catalog/`, `orders/`, `payments/`, `contacts/`, `bookings/`, `appointments/` and `staff/` verbs. An independent project, neither made nor endorsed by Square.

State: `mocked`. Every verb is tested against a mock written from the reference Square publishes, and none has been run against a real account or its sandbox.

```bsx
<SquareAccount bx:ref="shop" name="shop" secret="SHOP_SQUARE" is_sandbox=true/>
<Square account=$entity:shop location="YOUR_LOCATION_ID" verbs=["orders", "payments"] watch=["orders"]/>
```

## Setup

1. In the [developer console](https://developer.squareup.com/apps), signed in as the seller, make an application. It has a [personal access token](https://developer.squareup.com/docs/build-basics/access-tokens) for the sandbox and another for the seller's own account. The sandbox is where to begin.
2. `accounts/login shop` asks for the token and keeps it as the secret the account's `secret` names. For the seller's own account take `is_sandbox` away.
3. Name the location in `<Square/>`. The console lists the id of each under Locations. A seller with several has a `<Square/>` for each.

### Permissions

A personal access token may do anything the seller can, so keep it as you would their password, and mount only the verbs you need. A narrower one comes only by [signing in with Square](https://developer.squareup.com/docs/oauth-api/overview), which its terms ask of a service that other sellers use. This has no such sign-in yet, so it is for a seller's own application.

Booking, moving and canceling need the seller to have [Appointments Plus or Premium](https://developer.squareup.com/docs/bookings-api/what-it-is), and are refused by Square without.

### Webhooks

Each feed is polled every five minutes, or as `every` says. Watching anything but the catalog turns on Square's [events](https://developer.squareup.com/docs/events-api/overview) for the application, which are off until asked for.

To hear at once, serve `changes/hook/square` at a public address and either:

- run `changes/register`, which subscribes that address to what the tag watches and keeps the key it is signed with. Watch something new, and register again.
- or make the subscription in the console, and name the secret holding its signature key as the account's `hook_secret`.

What is both delivered and polled is told once. A change of the catalog says only that there was one, so it has the catalog polled.

## Its own verb

- `square/stock/<variant id>` is how many of a variant the location has to sell, by [Square's count](https://developer.squareup.com/docs/inventory-api/what-it-does). One the seller does not count is an error, not nothing.

## What it lacks

- `bookings/answer`: a booking waiting for an answer reads as one, and is accepted or declined in Square's own apps. Its status is only read, and no call changes it but the one that cancels.
- To write to a guest: Square tells nobody of a booking made, moved or canceled by the seller's own token, so asking that they be told is refused.
- To refuse a clash: a seller's token may book a time twice over. The day is read back after each booking, and a clash is named with it.
- `staff/approve-timesheet`: a timecard is open or closed, and never approved.
- `staff/absences`: no call says who has time off.
- A customer's `display_name`: there is a given and a family name, and beside them only a nickname.
- To list every booking there is, as a feed does once it has lapsed: Square shows 31 days at a time and has no first one.

## What it does not promise

### The shop

- The catalog and the customers are the seller's, whichever location is named. A price is the one of this location, and an item is on offer where this location has it.
- What was paid has its tip in it. What was refunded has a refund still on its way in it.
- An order says nothing of what was refunded of it, so its refunds are read beside it. Square makes each refund an order of its own as well, which is listed as one with no lines, of nothing, and refunded.
- An order's number is its `reference_id`, else what the till calls it, else its id: Square numbers none.
- A link to pay makes an order, a draft until it is paid. Its reference is of 40 characters at most.

### Bookings

- Somebody new is booked with a phone number or not at all, by Square's rule. They are made a customer first, and where the booking itself then fails the error names that customer, to go on with.
- A service with a fee for not coming is not offered: Square books none by its API.
- One booking may be of several services. It is listed as the first of them, for as long as all of them take, and is moved but not made longer.
- Why a booking was canceled is added to the seller's own note on it, there being no other place.

### Staff

- An area is a job. Square has jobs of the seller and not of a location, so each location has them all.
- What anybody earns is not read. **Somebody clocked on here has the job's title on their timecard and no rate**, for a manager to add in Square before pay is worked out. Clocking off sends the timecard back as it came, wage and tips with it.
- Staff see no change to a shift until it is published, one of a shift they already have included, and until then it reads as edited. Publishing emails whoever has one of them, once for all within two weeks of each other. Removing one that they were told of publishes that at once.
- A shift starts and ends on the minute.

### All of it

- A write lost on its way is sent again under the same key, and happens once. Square does not say how long it keeps a key, so it is trusted for an hour.
- Square keeps an event for 28 days. A feed not polled for so long says that it lapsed.
- Square [publishes no limit](https://developer.squareup.com/docs/build-basics/general-considerations/handling-errors) to how often it is asked. It is asked ten times a second at most.
- Customers merged into one another are told as removed, and whoever they became as somebody new.
- [Square's developer terms](https://squareup.com/us/en/legal/general/developers) forbid an application that helps sellers leave Square, and training a model on what it holds.

## Where it runs

On native and on wasm. The token is for a server: a page should never hold it.

## Examples

- [`shop.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/square/examples/shop.bsx), the catalog, stock, orders and payments as commands, and what has changed
- [`appointments.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/square/examples/appointments.bsx), what can be booked, who has, and the customers they are
- [`roster.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/square/examples/roster.bsx), who works there, their shifts, and a time clock

```sh
just cli --entry=crates/square/examples/shop.bsx orders/list --since=2026-12-01
```
