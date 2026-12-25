# beet_adapters_transport_nsw

Public transport across New South Wales: finding a stop, planning a trip, what leaves next and what is wrong, through verbs of its own. An independent project, neither made nor endorsed by Transport for NSW.

State: `mocked`. Every verb is tested against a mock written from [Transport for NSW's documentation](https://opendata.transport.nsw.gov.au/data/dataset/trip-planner-apis), and none has been run against the real service.

```bsx
<TransportNswAccount bx:ref="transport" name="transport" secret="TRANSPORT_NSW"/>
<TransportNsw account=$entity:transport verbs=["transport_nsw"] watch=["alerts"] stops=["10101331"]/>
```

## Setup

1. Register at the [Open Data Hub](https://opendata.transport.nsw.gov.au/developers/userguide).
2. Under your profile choose **API Tokens**, name one and create it. It is shown once.
3. `accounts/login transport`, and paste it. It is kept in the secret that `secret` names.

A key has no scopes, reads only what is public, and tells nothing of whoever made it, so `accounts/check` proves it by finding a stop and names nobody.

## Its verbs

| Verb | Answers |
| --- | --- |
| `transport_nsw/places --search="Circular Quay"` | the stops, addresses and points of interest a name finds, the best match first |
| `transport_nsw/trips --from=10101331 --to="Circular Quay"` | ways to get there, by `leave` or `arrive`, with `wheelchair`, or by `bicycle` the whole way |
| `transport_nsw/departures --stop=10101331` | what leaves a stop next, or one `platform`, the soonest first |
| `transport_nsw/alerts` | what is wrong, on a `day` or at a `stop`, leaving out any since ended |
| `transport_nsw/alert/<id>` | one of today's, `null` where it is over |

A place is a stop's id, a latitude and a longitude, ie `-33.8841,151.2063`, or a name. A name as good for several places is refused with what they are, "1 Main Road" being in many a suburb. A trip says which places its two were taken to be.

A time is what Sydney's clocks read, ie `--leave=2026-12-24T17:56`, or has an offset of its own. Every time answered has one, `planned` being the timetable's and `estimated` the real one. With no `estimated` a service tells nothing, which is not to say that it is on time.

A trip's legs say the line and where it goes on to, the stops between, whether a wheelchair can board, and which cars of a train reach a short platform.

One with `needs_booking` has a part **On Demand**: a vehicle that comes only for whoever booked it with its operator, its times being about when it might.

## Changes

`watch=["alerts"]` asks for the alerts in force every five minutes, or as `every` says, and tells of each that comes, changes or is over, `transport_nsw/alert/<id>` then being `null`. `stops` keeps it to the stops named by their ids, one request for each. There is no webhook.

## Limits

[Five requests a second and 60,000 a day](https://opendata.transport.nsw.gov.au/developers/api-basics). The adapter holds to the first, waits where it is told it was too often, and says where the day's are spent.

Transport for NSW says to assume that nothing is planned past two weeks ahead, and that nothing past is kept.

## What it lacks

- Fares: Transport for NSW [ended them](https://opendata.transport.nsw.gov.au/data/dataset/trip-planner-apis) in this service on 16 October 2023.
- Anything of an Opal card or of trips taken, which no key reaches.
- Whether a service is canceled: the manual names no field that tells it. What is wrong is told by a trip's `alerts`.
- The stops near a position: the manual says `coord` finds them, but shows how to ask it only for shops that sell Opal cards.
- Where a departure goes after its stop, and which cars reach each platform there. A trip's legs tell both.
- Where a vehicle is now, which is another service of the hub's.

## What it does not promise

The schema of its answers is behind the hub's login, so they are read as the [manual](https://opendata.transport.nsw.gov.au/sites/default/files/2026-04/trip-planner-api-manual-opendataproduction-v3.3.pdf) tells and shows them, and these are assumed:

- That a request's day and time are read on Sydney's clocks.
- That times are answered with their zone. One picture of the manual's has them so and another does not, so a time with none is an error, never guessed at.
- That a departure's estimate is named as a trip's is, and what an alert affects as other lines and stops are.
- That an answer with no list is a refusal, and never that there is nothing.
- That an alert is known by its address, or its title where it has none, no id of one being documented. One whose address changes is told as over, and as another that came.
- The metro has no number in the manual, so it goes by the name the service gives it.

## Terms

The [terms](https://opendata.transport.nsw.gov.au/sites/default/files/2024-09/TfNSW-Open-Data-Portal-Terms.pdf) and the [acceptable use policy](https://opendata.transport.nsw.gov.au/sites/default/files/2024-09/TfNSW-Acceptable-Use-Policy.pdf) are the user's to keep to. The data is under [Creative Commons Attribution 4.0](https://opendata.transport.nsw.gov.au/datalicence): wherever it is shown, name Transport for NSW as its source and suggest no endorsement. The terms forbid its logos, yet its [developer resources](https://opendata.transport.nsw.gov.au/developers/resources) ask for one as the attribution, so ask it before showing one. A key is not to be shared or shown in a page.

## Where it runs

On native and on wasm.

## Examples

- [`commute.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/transport_nsw/examples/commute.bsx), finding a stop, a trip and what leaves next
- [`alerts.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/transport_nsw/examples/alerts.bsx), what is wrong at the stops somebody uses, as it changes

```sh
just cli --entry=crates/transport_nsw/examples/commute.bsx transport_nsw/departures --stop=10101331
```
