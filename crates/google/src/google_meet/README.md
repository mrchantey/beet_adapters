# Google Meet

The calls a person held, who came, what was recorded and said, and a meeting made or ended. No contract is about calls, so its verbs are its own. Status: mocked.

```html
<GoogleMeet account=$entity:office
	verbs=["google_meet/conferences", "google_meet/participants"]
	watch=["conferences"]/>
```

Enable the *Google Meet REST API* in the project of your OAuth client. The account is a [`<GoogleAccount/>`](../../README.md). The api costs nothing.

## Verbs

| Verb | Does |
|---|---|
| `google_meet/space/:space` | how a meeting is joined, by its id, its code or its address, to its owner whom it lets in, and to its owner and those in it which call is on |
| `google_meet/conferences` | the calls the account organized, the latest first, within `--since` and `--until` or in one `--space` |
| `google_meet/participants/:conference` | who was in a call |
| `google_meet/sessions/:conference/:participant` | each time one of them came and left |
| `google_meet/recordings/:conference` | its recordings |
| `google_meet/transcripts/:conference` | its transcripts |
| `google_meet/transcript/:conference/:transcript` | what was said in one, and by whom |
| `google_meet/notes/:conference` | the notes Google took of it |
| `google_meet/create-space` | makes a meeting, `{"access": "restricted"}` saying who joins without knocking: `open`, `trusted`, `restricted`, or the account's own settings where left out |
| `google_meet/end-conference/:space` | ends the call that is on, for everybody in it |

## Scopes

| Verb | Asks for |
|---|---|
| `google_meet/create-space`, `google_meet/end-conference` | `meetings.space.created` |
| every other, and `watch=["conferences"]` | `meetings.space.readonly` |

Google takes `meetings.space.created` for a read too, and then leaves out of a list every call in a meeting your project did not make, without saying so. So a read always asks for the other.

## Worth knowing

- A list holds the calls the account organized. One it only took part in is read by its id.
- Google forgets a call, and what was said in it, thirty days after it ends. The files stay in the organizer's Drive.
- Keep a meeting's id and not its code or its address. Google may give an unused code to another meeting.
- A participant's time is from when they first came in to when they last left. `google_meet/sessions` shows when they were away.
- Names are as the call showed them, so one who came in without a Google account is whoever they said they were. What these verbs tell is about everybody in the call, who may not know of it.
- A recording, transcript or notes has a `file` once its state is `ready`, which `<GoogleDrive/>` downloads.
- `watch` asks every five minutes for the calls that ended. A call's files may not be ready by then. Google tells when one is only through a Pub/Sub topic, which this does without, so ask again.
- Only a meeting your own project made can be ended, and by its owner. Google's pages leave open whether a co-host may. Google ends whichever call is on as it is asked, so one begun a moment before is ended too.
- Google lists no meetings, only calls. A meeting whose answer was lost cannot be found, and asking again under its `token` says so rather than make another.
- A meeting made here has no time, title or guests, which are an event's in `<GoogleCalendar/>`.

## Left out

Co-hosts and other members, moderation, recording or transcribing by itself, and changing a meeting once it is made. A call's live sound and picture are the Media API's, which Google turns off on 15 January 2027.

## Limits

Google allows a person 600 reads, 100 writes, ie ending a call, and 10 new meetings a minute for each project. This keeps to half of each.
