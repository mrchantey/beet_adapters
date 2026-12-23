# beet_adapters_calendly

The meetings one person holds by Calendly: those booked with them through the `bookings/` verbs, and the times they are open for, and booking one, through `appointments/`. An independent project, neither made nor endorsed by Calendly.

State: `mocked`. Every verb is tested against a mock written from Calendly's published schema and guides, and none has been run against a real account.

```bsx
<CalendlyAccount bx:ref="work" name="work" secret="WORK_CALENDLY"/>
<Calendly account=$entity:work verbs=["bookings", "appointments"] watch=["bookings"]/>
```

## Setup

1. In Calendly choose Developer in the profile menu, then Personal access tokens, and create one with the scopes of the verbs mounted. Calendly emails a code to confirm it, and shows the token once.
2. `accounts/login work` asks for it.

A token is ended by a change of the account's email, password or way of signing in. It works on every plan, the free one included.

A service is an event type, and a booking is one invitee's place at a meeting, its id holding both. Days and times are read in the time zone of the person's Calendly settings.

### Scopes

| verbs | scope |
|---|---|
| every one | `users:read` |
| `bookings/{list,get}`, `watch=["bookings"]` | `scheduled_events:read` |
| `bookings/cancel` | `scheduled_events:write` |
| `appointments/{services,slots}` | `event_types:read` |
| `appointments/book` | `event_types:read` and `scheduled_events:write` |
| `changes/register`, asked for by `watch=["bookings"]` | `webhooks:read` and `webhooks:write` |

### Webhooks

Bookings are polled every ten minutes, or as `every` says. To hear at once, serve `changes/hook/calendly` at a public `https` address and run `changes/register`, which subscribes it to what happens to the person's own invitees. Each delivery is signed by a key of the hook's own, and lands the booking it is about.

## Terms worth knowing

- Its [developer policy](https://calendly.com/legal/developer-policy) forbids replicating or replacing the experience of Calendly itself. A personal token is for one's own use, never shared.
- A person is allowed 500 requests a minute on a paid plan and 50 on the free one. New bookings are held to 10 a minute, 50 an hour and 100 a day on a paid plan below Enterprise, 500 a minute on Enterprise, and 5 a day on the free plan and a trial.

## What it lacks

- Moving a booking: only its invitee can, at a page of Calendly's. A booking moved is two changes, the old one canceled and a new one made.
- Accepting or declining one: a booking is confirmed as it is made.
- Choosing whether the invitee is told: Calendly writes to them as the event type is set to.
- Booking for a guest by an id: an invitee is a name and an email.
- Event types that are paid for, and polls, which Calendly lets no call book. Neither is listed as a service.

## What it does not promise

- A repeated `appointments/book` is answered from its receipt, since Calendly takes no idempotency key. One whose reply was lost says so, and where to look.
- `appointments/book` takes the first of the event type's locations that the booking can fill. One held by calling the invitee needs the guest's phone, and one held wherever the invitee says is booked at its own page.
- The `note` answers a question the event type asks in words, a required one first, and the guest's phone one asking for a number. A note with no such question is refused, as is any other question that must be answered, ie a choice.
- A phone is written with its country, ie `+61255501234`, and Calendly refuses another.
- An event type of several lengths is booked at its usual one.
- `bookings/cancel` calls off a whole meeting, so one with other guests is refused.
- Calendly lists nothing by when it changed. A poll looks through each meeting starting from a day ago on, so what happens to an older one, ie a guest marked absent the next week, is heard by the hook alone.
- `bookings/list` asks once more for each meeting, whose invitees are not listed with it.

## Where it runs

On native and on wasm. Calendly documents no answer to another site's page, so in a browser it needs an extension's permission or a worker.

## Examples

- [`bookings.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/calendly/examples/bookings.bsx), the meetings as commands, and what has changed
- [`appointments.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/calendly/examples/appointments.bsx), the open times as commands

```sh
just cli --entry=crates/calendly/examples/bookings.bsx accounts/login work
```
