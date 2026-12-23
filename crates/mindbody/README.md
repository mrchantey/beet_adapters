# beet_adapters_mindbody

The appointments and classes of one business by Mindbody, through the `bookings/` and `appointments/` verbs: who is booked and when, the times still open, and booking, moving and canceling one. An independent project, neither made nor endorsed by Mindbody.

State: `mocked`. Every verb is tested against a mock written from Mindbody's published schema and its webhooks page, and none has been run against a real account.

```bsx
<MindbodyAccount bx:ref="studio" name="studio" secret="STUDIO_MINDBODY" login="STUDIO_STAFF" site=-99/>
<Mindbody account=$entity:studio verbs=["bookings", "appointments"] watch=["bookings"]/>
```

## Setup

1. Make a developer account at [developers.mindbodyonline.com](https://developers.mindbodyonline.com) and copy its API key. It reaches the sandbox everybody shares, site `-99`, straight away.
2. For a business of your own, ask there for live access, which Mindbody approves, then have the business let your key in by an activation code. `site` is its site id.
3. Have the business make you a member of staff whose permissions are no more than these verbs need, since a login does whatever they may.
4. `accounts/login studio` asks for the key. Keep the login as the secret `login` names, `<username>:<password>`.

The login is traded for a token good for a day, which is held by the running process alone.

### Mindbody's terms

- A developer has a thousand calls a day, and Mindbody charges for each past them.
- Its [Developer Agreement](https://developers.mindbodyonline.com/Resources/DeveloperAgreement) lets nothing it answers be kept past 48 hours, and nothing here is. The package's tables hold the id of what `appointments/book` booked, beside the token it was asked under, and the ids and digests of what is watched. Each goes within 48 hours, whether or not anything asks for it, and what a stopped runtime left goes as one next starts.

### What is never read

Of a client only their name, email address and phone number are parsed. Their birthday, their card and what staff wrote about them reach no verb, no agent and no log.

## What it does

- A booking is one client's place: an appointment of their own, or theirs at a class, whose id is the class's and the visit's joined by `:`. Somebody on a waiting list has none.
- `appointments/services` lists the session types that are appointments or classes. A course is enrolled in, and is left out.
- `appointments/slots` crosses the hours each member of staff has open with the times of day Mindbody lets that session start. A class is sold by the places left at those already on the calendar.
- `appointments/book` makes a new client for a new guest. Mindbody refuses a second of the same name and email address, so that one is used where there is one. A business may ask more of a new client than a name, and its refusal says what. Where the record was made and the booking then refused, the error names it.
- `bookings/cancel` cancels as one made in time, never as a late one which may cost the client. Mindbody takes no reason, so none is kept.
- `bookings/reschedule` moves an appointment. A class is not moved, as everybody at it would be.
- A guest is emailed only where `notice` is `Send`.
- `zone` on the tag is the business's time zone, for where Mindbody's own answer is no name known here. The error says when it is needed.

## What it does not promise

- That a time is sold once. Mindbody is not known to refuse staff one already taken, so the day is read back after booking and any clash is named.
- A note at a class: Mindbody has nowhere for one, so one given is refused before anything is booked.
- A repeated `appointments/book` is answered from its receipt, since Mindbody takes no idempotency key. One whose reply was lost says so, and where to look. The receipt is gone within 48 hours, so **a token repeated after that books again**.

## Changes

Mindbody says of no appointment when it changed, so `watch=["bookings"]` lists the appointments of the next 60 days and the classes of the next 14 and compares them with the last time, every half an hour or as `every` says. A booking further ahead is told as it comes within them, and one that is gone as a change, which then reads as none. Where one client leaves a class as another joins, both are told when that class next changes.

To hear at once, serve `changes/hook/mindbody` at a public `https` address and run `changes/register`, which subscribes it, keeps the key Mindbody signs it with, and begins it. A delivery about another business is passed over.

A change nobody has handled within 48 hours is let go of, one in `changes/failed` too. A feed not polled for so long has nothing left to compare with, so it says `lost` and begins again.

## Where it runs

On native and on wasm. Mindbody documents no answer to another site's page, so in a browser it needs an extension's permission or a worker.

## Examples

- [`bookings.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/mindbody/examples/bookings.bsx), who is booked, and what has changed
- [`appointments.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/mindbody/examples/appointments.bsx), what can be booked, and when

```sh
just cli --entry=crates/mindbody/examples/bookings.bsx accounts/login studio
```
