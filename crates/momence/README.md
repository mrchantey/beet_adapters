# beet_adapters_momence

One studio by Momence: who has booked its classes and appointments through the `bookings/` verbs, its members through the `contacts/` verbs, and its classes, their waitlists, who came and what each member has left through verbs of its own. An independent project, neither made nor endorsed by Momence.

State: `mocked`. Every verb is tested against a mock written from [Momence's published reference](https://api.docs.momence.com/reference), and none has been run against a real studio.

```bsx
<MomenceAccount bx:ref="studio" name="studio" client_id="YOUR_CLIENT_ID" secret="STUDIO_MOMENCE" login="STUDIO_STAFF"/>
<Momence account=$entity:studio zone="Australia/Sydney" verbs=["bookings", "contacts", "momence"] watch=["bookings"]/>
```

## Setup

1. In the studio's dashboard, under Apps & Integrations, Developer API, make a client. Its id is `client_id`, which is no secret.
2. Have the studio make you a member of staff who may do no more than these verbs need, since a login does whatever they may.
3. `accounts/login studio` asks for the client's secret. Keep the login as the secret `login` names, `<username>:<password>`.
4. Give `zone` the time zone the studio keeps, which nothing a member of staff may ask says. The days of every list are its days.

The login is traded for a token good for a few hours, which is held by the running process alone. The token that would refresh it is never kept.

### What is never read

Of a member only their name, email address and phone number are parsed. The studio's own fields about them, its tags and notes, and why a card was declined reach no verb, no agent and no log, and neither does the link or the password of a class held online.

## What it does

- A booking is one member's place. At a class its id is the class's and the booking's joined by `:`. In an appointment it is `appointment-<member>-<appointment>`, one for each member it is for.
- A place not checked in is a no-show two hours after its class ends, which is when Momence tells of one. A no-show at an appointment is told of by nothing, so it stays `confirmed`.
- A course or a term is listed by each of its classes, and is no booking by itself.
- `bookings/cancel` cancels a place at a class, never as a late one, and **gives nothing back**: Momence has a refund to be asked for and does not say what it would return, so money or a credit is not returned here. A booking that recurs loses that one place alone. One of several tickets is not canceled, since no page says whose the others are.
- The `total` of an appointment is the price Momence has of it. No page says whether members who share one each pay that.
- `contacts/create` looks for the address first, since Momence is not known to refuse one it has. It looks by the members' search, and no page says that a search matches an address. A member needs both names and an address.
- `contacts/update` is a call for the name, one for the phone and one for the address, so an error says which were made.

### Its own verbs

Each is mounted by its name, and its reads by `momence` too.

| Verb | |
| --- | --- |
| `momence/classes` | the classes and events of some days, and how full each is |
| `momence/class` | one of them, with how many wait for a place |
| `momence/passes` | the memberships and packs a member may use, and what is left of each |
| `momence/add` | give a member a place at a class, for free |
| `momence/wait` | have a member wait for a class |
| `momence/check-in`, `momence/undo-check-in` | say whether somebody came |

- `momence/add` charges nobody and uses no pass. **Momence does not say that it refuses a class that is full**, so whoever is asked to consent is shown how many places are taken.
- `momence/wait` lets Momence use the member's best matching pass should a place come free. No call takes them off the waitlist.
- Whether Momence writes to a member it adds, no page says.

## What it does not promise

- An appointment is only read. Momence has no call that lists what can be booked, says when somebody is free, or books, moves or cancels one.
- Nothing here sells, spends a pass at once or freezes one.
- A repeated `momence/add`, `momence/wait` or `contacts/create` is answered from its receipt for 30 days, since Momence takes no idempotency key. One whose reply was lost says so, and where to look.

## Changes

Momence says of no booking when it changed, so `watch=["bookings"]` lists the appointments of the next 60 days and the classes of the next 14 and compares them with the last time, every half an hour or as `every` says. Who is at a class is a call for each class, so it is asked again only of one within a day, or one whose count of bookings moved. Where one member leaves a later class as another joins, both are told when that class next changes or is a day away.

To hear at once of a class, which nothing does of an appointment, have Momence's support turn webhooks on for the studio, which they call experimental. Serve `changes/hook/momence` at a public `https` address and add it under Webhooks Configuration in the dashboard, for the events beginning `session-`. Keep the secret it shows once as the secret `hook_secret` names on the account's tag. A delivery about a class has who is at it asked for again, and one about anything else is passed over.

A delivery proves itself by that secret alone. It is signed as well, and no page says by which key or how that is written.

## Where it runs

On native and on wasm. Momence documents no answer to another site's page, so in a browser it needs an extension's permission or a worker.

## Examples

- [`studio.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/momence/examples/studio.bsx), the classes, who has booked them, and what has changed
- [`members.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/momence/examples/members.bsx), the members, and what they have left to book with

```sh
just cli --entry=crates/momence/examples/studio.bsx accounts/login studio
```
