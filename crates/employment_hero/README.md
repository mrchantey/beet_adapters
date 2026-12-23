# beet_adapters_employment_hero

The roster of one organization by Employment Hero, through the `staff/` verbs: who works there and where, their shifts, the hours they worked, clocking on and off, and who is away. An independent project, neither made nor endorsed by Employment Hero.

State: `mocked`. Every verb is tested against a mock written from Employment Hero's published reference, and none has been run against a real account.

```bsx
<EmploymentHeroAccount bx:ref="cafe" name="cafe" client_id="YOUR_CLIENT_ID" secret="CAFE_EMPLOYMENT_HERO" client_secret="EMPLOYMENT_HERO_CLIENT_SECRET"/>
<EmploymentHero account=$entity:cafe verbs=["staff"] watch=["shifts"]/>
```

## Setup

1. The organization needs a plan that includes the API, Platinum or above.
2. Signed in to it, open the Developer Portal and add an application of your own, with the redirect address `http://localhost:8742/callback`. Its scopes are chosen there, once: those reading employees, positions, work sites, cost centres, rostered shifts, timesheets and leave, and writing rostered shifts, timesheets and clock events, or fewer.
3. Put its client id in the tag, and its secret in the secret the tag's `client_secret` names.
4. `accounts/login cafe` opens Employment Hero to ask for consent. Where the account reaches several organizations, name one as `tenant`.

A session does what the application's scopes and the person who consented both may.

### Time zones

Employment Hero writes a shift by the clock of the place it is at and names no zone. The organization's own is used, or the tag's `zone`. A workplace that keeps another time is named with it:

```bsx
<EmploymentHero account=$entity:cafe zones=[{workplace:"Harbor", zone:"Australia/Perth"}] verbs=["staff"]/>
```

### What is never read

Employment Hero answers where somebody lives, when they were born, the kind of leave they take and why, beside their shifts and hours. None of it is parsed, so none reaches a verb, an agent or a log. Of a person only their name is read, and whether they still work there. A shift's note is whatever somebody wrote there.

## What it does

- `staff/create-shift` writes a draft, which staff cannot see. Employment Hero makes, publishes and removes shifts in the background, so these verbs wait until it is done, for up to half a minute.
- `staff/publish-shifts` tells staff as the organization has set. One they can see already is left alone, so nobody is told twice. A shift a rule holds back is an error naming the rule.
- `staff/update-shift` writes the shift over. Its breaks move along with its start.
- `staff/remove-shift` hides a published shift from staff before it removes it.
- `staff/approve-timesheet` approves the hours. One gone to payroll already is refused.
- An area is a position, a title at one work site. Where an organization rosters by cost centre instead, it is a cost centre, and no shift moves between those.
- Shifts are polled every five minutes, or as `every` says, from yesterday to five weeks ahead, since none of Employment Hero's webhooks is of a shift.

## What it does not promise

- A shift somebody has cannot be opened again, Employment Hero taking no empty person: remove it and create an open one.
- Nobody can be listed as clocked on. Employment Hero answers their hours once they clock off.
- A repeated `staff/create-shift` or `staff/publish-shifts` is answered from its receipt, since Employment Hero takes no idempotency key. One whose reply was lost says so, and where to look.
- A new shift is known by listing its hours before and after it is made. Where somebody makes the very same one at the same moment, the verb says so in place of guessing.

## Where it runs

On native and on wasm. Employment Hero documents no answer to another site's page, so in a browser it needs an extension's permission or a worker.

## Examples

- [`roster.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/employment_hero/examples/roster.bsx), the roster as commands, and what has changed
- [`time_clock.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/employment_hero/examples/time_clock.bsx), clocking on and off

```sh
just cli --entry=crates/employment_hero/examples/roster.bsx accounts/login cafe
```
