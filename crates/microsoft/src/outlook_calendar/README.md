# Outlook Calendar

A person's Outlook calendars on the `calendars` contract, through Microsoft Graph. Status: mocked.

```html
<OutlookCalendar account=$entity:office
	verbs=["calendars", "calendars/create", "calendars/respond"]
	watch=["calendar-events"]/>
```

The account is a [`<MicrosoftAccount/>`](../../README.md). A calendar is named by its id as `calendars/list` has it.

## Scopes

The narrowest that does is asked for, and any wider one granted will do.

| Verb | Asks for |
|---|---|
| `calendars/list`, `calendars/busy` | `Calendars.ReadBasic` and `MailboxSettings.Read` |
| `calendars/events`, `calendars/event` | `Calendars.Read` and `MailboxSettings.Read` |
| `calendars/busy-of` | `Calendars.ReadBasic` |
| `calendars/create`, `calendars/update` | `Calendars.ReadWrite` and `MailboxSettings.Read` |
| `calendars/remove`, `calendars/respond` | `Calendars.ReadWrite` |
| watching `calendar-events` | `Calendars.Read` |

The mailbox's settings say which time zone its days are in, which no calendar does.

## Silence

Outlook tells everybody invited of each new event, change and cancellation, and nothing in Graph stops it. So `notice="silent"` is refused for creating an event with people invited, and for changing or removing one the person called. An event with nobody invited may be written silently, and an answer to an invitation given so.

## Time zones

Graph takes a time zone by its Windows name and reads it back by that, and Windows has fewer. A zone it has no name for is written as one whose clock reads the same for two years from the event, so an event made in `Australia/Melbourne` is afterwards in `Australia/Sydney`, at the same time. A zone with no such other is refused: give the time in `UTC`.

A whole day is one of the mailbox's own zone.

## Watching

`watch=["calendar-events"]` tells what is created, changed or removed in the person's default calendar, or in each of `calendars`. A change's item is the calendar and the event joined by `:`. A series is one event: a change to any of its occurrences is a change of the series.

Each calendar is asked every five minutes for what changed among the days from 30 before to 180 after, chosen anew each month, since Graph follows only fixed days. An event further off is told once it changes within them or moves out of them.

With the runtime at a public address, `changes/register` has Graph post when any event of the mailbox changes, which has each calendar asked at once. A registration lasts just under seven days and is renewed before it ends.

## What is not promised

- Outlook cannot be asked to change an event only where it is still at a revision, so `unless-changed` is refused. The revision is still given, to compare.
- An event is created once for each token by its `transactionId`, which Microsoft says is for retries and not how long it is kept.
- `busy-of` is for work and school accounts, `getSchedule` not being there for personal ones. An address it does not know, or may not see, is answered as unseen.
- How to join a Teams meeting is left out of an event's description, and kept when the description changes.
- A description loses its formatting when it is changed, and is read as plain words.
- A rule the contract cannot hold, ie the first Thursday or Friday of a month, is given as Graph wrote it and never written.
- Moving a series does not change the days its rule names.
- An occurrence taken out of its series is told as an event removed, by an id that was not told before.
