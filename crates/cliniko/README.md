# beet_adapters_cliniko

The appointments of one practice by Cliniko, through the `bookings/` and `appointments/` verbs: who is booked and when, the times still open, and booking, moving and canceling one. An independent project, neither made nor endorsed by Cliniko.

State: `mocked`. Every verb is tested against a mock written from Cliniko's published schema and introduction, and none has been run against a real account.

```bsx
<ClinikoAccount bx:ref="clinic" name="clinic" secret="CLINIC_CLINIKO" shard="au1" contact="desk@example.com"/>
<Cliniko account=$entity:clinic verbs=["bookings", "appointments"] watch=["bookings"]/>
```

## Setup

1. In Cliniko, open My Info, allow yourself to create API keys, then add one under Manage API keys. It is shown once.
2. `shard` is what follows the last hyphen of the key, ie `au2`. A key with none is `au1`'s.
3. `contact` is an email address of yours. Cliniko asks every program to say who runs it, and may refuse one that does not.
4. `accounts/login clinic` asks for the key.

A key does whatever its user may, there being none narrower, so make it as a user whose role is no more than these verbs need.

### What is never read

A practice's records hold what it knows of somebody's health. Of a patient only their name, email address and phone number are parsed, and of an appointment when it is, with whom and whether they came. Its notes, its forms and the reason one was canceled reach no verb, no agent and no log. A note written by `appointments/book` is seen by the practice.

## What it does

- A booking is one patient's place: an appointment of their own, or theirs at a class, whose id is the class's and the place's joined by `:`. Time a practitioner has blocked is no booking.
- `appointments/services` lists what the practice sells online without payment first, since Cliniko answers no open times for what it keeps off online bookings. The open times are those online bookings would offer, so its notice, how far ahead it offers and its limit for each part of a day apply. A class is sold by the places left at those already on the calendar.
- `appointments/slots` asks for each practitioner at each clinic, a week at a time, so a wide range takes a while: Cliniko allows 200 requests a minute.
- `appointments/book` makes a new patient record for a new guest and never looks for one alike, since families share an address and records must not mix. Name a patient by `Known` to use theirs. Where the record was made and the appointment then refused, the error names it.
- `bookings/cancel` gives the reason as a note under Cliniko's `Other`, and cancels no repeat of it.
- `bookings/reschedule` moves an appointment. A class is not moved, as everybody at it would be.

## What it does not promise

- That a time is sold once. Cliniko is not known to refuse one already taken, so the day is read back after booking and any clash is named.
- Whether a patient is written to. That follows Cliniko's settings and theirs, and no call takes a choice.
- A repeated `appointments/book` is answered from its receipt, since Cliniko takes no idempotency key. One whose reply was lost says so, and where to look.

Cliniko has no webhooks, so changes are polled, every five minutes or as `every` says. One taken off the calendar is told as a change, and then reads as none.

## Where it runs

On native and on wasm. Cliniko documents no answer to another site's page, so in a browser it needs an extension's permission or a worker.

## Examples

- [`bookings.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/cliniko/examples/bookings.bsx), who is booked, and what has changed
- [`appointments.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/cliniko/examples/appointments.bsx), what can be booked, and when

```sh
just cli --entry=crates/cliniko/examples/bookings.bsx accounts/login clinic
```
