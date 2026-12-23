# beet_adapters_zoom

A Zoom user's calendars through the `calendars/` verbs, and their meetings and cloud recordings through three of its own. An independent project, neither made nor endorsed by Zoom.

State: `mocked`. Every verb is tested against a mock written from [Zoom's documentation](https://developers.zoom.us/docs/api/), and none has been run against a real account.

```bsx
<ZoomAccount bx:ref="office" name="office" client_id="PublicClientId" secret="OFFICE_ZOOM"/>
<Zoom account=$entity:office verbs=["calendars", "calendars/create", "zoom/meetings"]/>
```

## Setup

1. Register an app of your own by [Create an app](https://developers.zoom.us/docs/integrations/create/), of the user-managed type. Until Zoom has reviewed it, only members of your own Zoom account may use it.
2. Turn on **Use Public Client OAuth** and put `http://127.0.0.1/oauth/callback` as the redirect address of that public client. The port is left out of the comparison, and `localhost` is refused.
3. Add the scopes below to the app. Zoom grants none that the app does not list.
4. Put the app's **public** client id, which has no secret, as the account's `client_id`, then `accounts/login office`. The session is kept in the secret that `secret` names, and is renewed each time it is used. One unused for 90 days ends, and is signed in to again.

| For | Scopes |
| --- | --- |
| every account | `user:read:user` |
| `calendars/list` | `calendar:read:list_calendar_lists` |
| `calendars/events`, `calendars/event` | `calendar:read:list_events`, `calendar:read:event`, `calendar:read:instance_event` |
| `calendars/busy`, `calendars/busy-of`, `watch` | `calendar:read:list_events` |
| `calendars/create` | `calendar:write:event`, `calendar:read:list_calendar_lists` |
| `calendars/update` | `calendar:update:event` and the three that read events |
| `calendars/remove` | `calendar:delete:event`, `calendar:read:list_events` |
| `zoom/meetings` | `meeting:read:list_meetings` |
| `zoom/recordings` | `cloud_recording:read:list_user_recordings` |
| `zoom/create-meeting` | `meeting:write:meeting`, `meeting:read:list_meetings` |

`accounts/logout` revokes the access token at Zoom and forgets the session here. To take the app's access away for good, remove it from your account in the Zoom App Marketplace.

## Calendars

These are the calendars of [Zoom's own calendar service](https://developers.zoom.us/docs/api/calendar/). A person's own has their email as its id.

- An occurrence says the series it is of. Zoom's reference has no field for it, so it is found by asking each series on at that time for its occurrences, which takes a request more for every page and one for each such series.
- Zoom takes no change that leaves out the event's times, so `calendars/update` reads the event first and sends them back as they were.
- `calendars/busy-of` answers for people whose calendars the user may see, and `null` for the rest.
- An event's `revision` is when it last changed, to the second. It tells two readings apart, and holds no write to one of them.
- An event's `uid` and `join_url` are left out: Zoom gives the first for an event asked for alone and never in a list, and the second for a meeting and not for the event it falls in.

## Its own verbs

- `zoom/meetings --since=2026-12-24 --until=2026-12-31` lists the meetings the user hosts, each with its number, title, time and where to join it. One that repeats at no fixed time is in no range, so it is left out.
- `zoom/recordings --since=2026-12-01 --until=2026-12-24` lists the meetings recorded to Zoom's cloud, which takes a paid plan, each with where its recording is seen. Zoom gives a month at a time and the adapter as long as is asked for, so a page may be empty with more to come. A recording's passcode is never told.
- `zoom/create-meeting` schedules one from a JSON body, ie `{"title": "Standup", "span": {..}, "token": "monday"}`, and answers how to join it. It begins after now, Zoom moving one of the past to the present, lasts whole minutes, a day at most, and nobody is told of it. The link its host starts it by is never told, being as good as a password.

A meeting scheduled here is not put in a calendar by the adapter. Zoom allows a free account 100 meetings made or changed in a day.

## Changes

`watch=["calendar-events"]` polls each calendar named in `calendars`, every five minutes or as `every` says. A series is one event, and an occurrence that differs from it another. One deleted is told of as removed. Starting reads the list of the whole calendar once, Zoom having no word for now.

Zoom pushes changes too, to a public address registered for the app or down a [WebSocket](https://developers.zoom.us/docs/api/websockets/) opened with the app's client secret, neither of which this adapter reads.

## Limits

[The limits](https://developers.zoom.us/docs/api/rate-limits/) are of the whole Zoom account, everybody and every app in it together. The adapter asks no more than twice a second, which is what a free plan allows of most reads, and waits where Zoom says it was too often. A day's allowance that is spent is said to be, and not asked for again.

## What it lacks

- `calendars/respond`: Zoom has no method to answer an invitation by, only one that writes every attendee over, so an invitation is answered in Zoom.
- A write held to the event as it was read: Zoom gives an `etag`, and no page of it says a write may name one.
- A `calendars/create` that Zoom itself does only once: it gives each event its id and names no request key.
- Meetings that repeat, their settings, participants and reports, webinars, and the files of a recording.

## What it does not promise

- A `calendars/create` whose reply was lost is never sent again and says its outcome is unknown: look in the calendar. `zoom/create-meeting` looks for itself among the meetings of that title and time, and says the same only where they do not tell.
- A `calendars/update` that invites or uninvites writes the event's whole list of attendees back, there being no other way. An answer somebody gave in the moment between is written over.
- `silent` asks Zoom to tell nobody, and Zoom notes that "some emails might still be sent".
- An occurrence moved to a time when its series has no other may be read without its series.

## Terms

Zoom's API license is to be read before relying on this. It could not be from where this was written, so nothing is said of it here.

## Where it runs

On native and on wasm. A page of its own cannot sign in, the redirect being to the machine itself.

## Examples

- [`calendars.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/zoom/examples/calendars.bsx), a user's calendars and what changes in one
- [`meetings.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/zoom/examples/meetings.bsx), their meetings and recordings, and a new meeting

```sh
just cli --entry=crates/zoom/examples/calendars.bsx calendars/list
```
