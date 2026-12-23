# Google Calendar

A person's Google calendars on the `calendars` contract. Status: mocked.

```html
<GoogleCalendar account=$entity:office
	verbs=["calendars", "calendars/create", "calendars/respond"]
	watch=["calendar-events"]/>
```

Enable the *Google Calendar API* in the project of your OAuth client. The account is a [`<GoogleAccount/>`](../../README.md). A calendar is named by its id as `calendars/list` has it, and the person's own by `primary` too.

## Scopes

The narrowest that does is asked for, and any wider one granted will do.

| Verb | Asks for |
|---|---|
| `calendars/list` | `calendar.calendarlist.readonly` |
| `calendars/events`, `calendars/event`, watching `calendar-events` | `calendar.events.readonly` |
| `calendars/busy`, `calendars/busy-of` | `calendar.events.freebusy` |
| `calendars/create` | `calendar.events` and `calendar.calendarlist.readonly` |
| `calendars/update`, `calendars/remove`, `calendars/respond` | `calendar.events` |

## Watching

`watch=["calendar-events"]` tells what is created, changed or removed in the person's own calendar, or in each of `calendars`, ie `calendars=["primary", "garden@group.calendar.google.com"]`. A change's item is the calendar and the event joined by `:`. A series is one event, and an occurrence that was moved, changed or taken out is another.

It is asked every five minutes. Where the runtime has a public address, registering the hook has Google say at once that something changed, which is then asked for. A registration lasts a week and is renewed before that. Google says that a few of these are lost, so asking goes on beside them.

Starting to watch, and catching up after a long absence, reads the whole calendar once.

## What is not promised

- `notice="silent"` asks Google to tell nobody, which it warns can leave the event out of guests' calendars that are not Google's, or lose it for some. Where people are invited, `send` is the safer.
- An event is created once for each token, by an id made of it. Google says it cannot always detect that an id is taken.
- A description may hold HTML, given as Google has it.
- A rule the contract cannot hold, ie every weekday but a holiday, is given as Google wrote it and never written.
- Moving a series does not change the days its rule names.
- The person's own answer is given on the calendar whose event it is, so answering for somebody else takes their calendar.
- `busy-of` answers for an address whose calendar the person may see, and for a group whose every calendar they may.
