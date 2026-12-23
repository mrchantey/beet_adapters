# beet_adapters_caldav

Any calendar that speaks CalDAV on the `calendars` contract, whoever hosts it.

State: `mocked`. Every verb is tested against a mock written from the protocol's own documents, [CalDAV](https://www.rfc-editor.org/rfc/rfc4791), [its scheduling](https://www.rfc-editor.org/rfc/rfc6638), [its sync](https://www.rfc-editor.org/rfc/rfc6578) and [iCalendar](https://www.rfc-editor.org/rfc/rfc5545), and none has been run against a calendar somebody uses. The same tests were run once against a [Radicale](https://radicale.org) server on the same machine.

```bsx
<CalDavAccount bx:ref="home" name="home" secret="HOME_CALENDAR"
	user="ann@example.com" server="https://caldav.example.com"/>
<CalDav account=$entity:home verbs=["calendars", "calendars/create"]
	calendars=["garden"] watch=["calendar-events"]/>
```

## Setup

1. Find the CalDAV address in your host's help pages. A server that answers at its own name, ie `https://caldav.example.com`, needs no more than that. Where the pages give a longer one, ie `https://example.com/remote.php/dav`, give all of it.
2. Keep the password as the secret the account's `secret` names, in the environment or in the entry's secrets document by `secrets/set HOME_CALENDAR`. A host with a second step at sign in gives an app password for this, and refuses the other.
3. `accounts/check home` then says whose calendars they are, and `calendars/list` what each is called here.
4. Add `schedules=true` where your host sends invitations itself. An event with people in it is refused where this is wrong, saying so.

**The password does everything the person can.** CalDAV has no scopes, so only `verbs` says what a runtime does with it. It is sent over https alone, but to a server on this same machine.

## Invitations

A server that sends invitations tells the people in an event of what changes in it, and this does not ask it to hold that back. One that sends none never does. So each account has one notice, and refuses the other before anything is written.

| | `schedules=true` | without it |
|---|---|---|
| Notice taken for an event with people in it | `send` | `silent` |
| `calendars/respond` | the organizer is told | lacking |
| `calendars/busy-of` | asked of the server | lacking |

## Events

An event's id is the name of its file, and an occurrence's that and when its series has it, ie `class.ics@20270228T230000Z`. The series a rule sets is told apart by the server, never here, and one that will not is reported as an error rather than read as an event that happens once.

What another program wrote and this one does not know, ie an alarm, stays as it was. A series that moves takes along whatever differs in it, and what was taken out stays out. It cannot go from a time to whole days, or back, while there is any of either, nor to a day its rule does not name. Where a series differs from one occurrence onward, no occurrence of it is changed alone.

A time zone may go by the name IANA or Windows gives it, or by rules of its own. An event in one that none of these tells is an error, never left out.

A page of `calendars/events` is a month, or as much as the server answers at once, so one may be empty with more after it.

## Watching

`watch=["calendar-events"]` tells what changes in each of `calendars`, every five minutes or as `every` says, a series and all that differs in it being one event. CalDAV has no calendar that is a person's first, so name at least one. The server must keep a sync token ([RFC 6578](https://www.rfc-editor.org/rfc/rfc6578)), and one that keeps none is refused.

## What is not here

- Your place in someone else's calendar, a calendar's address alone, and tasks.
- A calendar published as a file, which has no server to ask.
