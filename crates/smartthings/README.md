# beet_adapters_smartthings

A home by [Samsung SmartThings](https://www.smartthings.com/): how each thing in it is and was, acting on it and running its scenes once a person allows it, and what changes, by verbs of its own. An independent project, neither made nor endorsed by Samsung or SmartThings.

State: `mocked`. Every verb is tested against a mock written from the [developer documentation](https://developer.smartthings.com/docs/service-integrations/api-overview) and from Samsung's own [`@smartthings/core-sdk` 9.0.1](https://www.npmjs.com/package/@smartthings/core-sdk/v/9.0.1), and none has been run against a real home. The reference of the API and the developer terms, each on a site of its own, were not read: read the terms before you rely on this.

```bsx
<SmartThingsAccount bx:ref="samsung" name="samsung" secret="SMARTTHINGS_TOKEN"/>
<SmartThings account=$entity:samsung verbs=["smartthings/things", "smartthings/act"] commands=["switch", "lock.lock"]/>
```

## Setup

There are two ways in.

**A personal access token** needs no plan, being [meant for testing and light scripts](https://developer.smartthings.com/smartthingsapi). It reaches every home of its owner and [lasts 24 hours](https://developer.smartthings.com/docs/getting-started/authorization-and-permissions), so it is for trying this out.

1. Make one at [account.smartthings.com/tokens](https://account.smartthings.com/tokens), ticking to read and control all devices, to read all locations, and to read and run all scenes, or as few of these as the verbs you mount need. With a token the home is found by listing them all, so every verb but `smartthings/capability` needs to read locations.
2. Keep it as the secret the account's `secret` names, in the environment or in the entry's secrets document by `secrets/set SMARTTHINGS_TOKEN`. Do both again each day.
3. Name the `home` on the tag, by its name or id, where the owner has more than one.

**An app of your own** stays signed in, and is what tells of a change as it happens. It takes a [plan](https://developer.smartthings.com/smartthingsapi): Developer is US$4.99 a month for a person's own homes, 100,000 calls a month and ten installations, and was sold in the United States, Korea, Belgium, France, Germany, Italy, the Netherlands, Poland and the United Kingdom alone when read in December 2026. No other country is offered it, Australia among them. The Business plans are not held to a list of countries.

1. Make an app in the [developer console](https://developer.smartthings.com/console), with an `https` redirect address of yours and the scopes below.
2. Give the account its `client_id`, the name of the secret holding its client secret, and that `redirect`, exactly as registered:

```bsx
<SmartThingsAccount bx:ref="samsung" name="samsung" secret="SMARTTHINGS_SESSION"
	client_id="1f2e3d4c" client_secret="SMARTTHINGS_CLIENT" redirect="https://home.example.org/callback"/>
```

3. Run `accounts/login samsung`, open the address it prints, choose the one home the app may reach, and paste back the address the browser ends at. Nothing need answer there.

A sign in lapses once it is left unused for 30 days. Remove an app in the SmartThings app: this adapter makes no request that does it.

| Verbs | Scopes |
|---|---|
| `smartthings/things`, `thing`, `history`, `capability` | `r:devices:*` |
| `smartthings/rooms`, and `--room` by a name | `r:locations:*` |
| `smartthings/scenes` | `r:scenes:*` |
| `smartthings/act` | `r:devices:*` and `x:devices:*` |
| `smartthings/run` | `r:scenes:*` and `x:scenes:*` |
| `watch=["things"]` | `r:devices:*`, and `sse` for an app |

That history and capabilities need no more is assumed. `accounts/check` asks for one thing, so needs `r:devices:*` whatever is mounted. Each scope this adapter asks for is for the whole home. SmartThings can [narrow one to the things a person picks](https://developer.smartthings.com/docs/service-integrations/query-and-list-devices), `r:devices:$`, which it does not ask for.

## Reading

A thing is what SmartThings calls a device, and its id is a uuid. What it can do is a list of capabilities, ie `switch` or `lock`, each with attributes that say how it is and commands it can be told.

- `smartthings/things` lists every thing in the home and whether SmartThings can reach it, by `--can`, `--name` and `--room`. With `--can`, ie `--can=lock`, it tells how each is in that too.
- `smartthings/thing/<id>` tells everything of one.
- `smartthings/rooms` and `smartthings/scenes` list those there are.
- `smartthings/capability/<id>`, ie `switchLevel`, is what a thing that can do it is told and tells, with what each command takes.
- `smartthings/history/<id>` is what one told, the latest first, 50 at a time, `next` in an answer being the `--before` of those before it. Samsung's package alone documents it, and nothing says how far back it goes.

What opens the home or shows it is left out of every one of these: a lock's codes and keys, the address of a picture, a recording or a call, a network's key, and any attribute, or detail beside one, named as a password, a token, a key, an image or an address. What is named some other way, or held within a value, is told, ie the album art of what is playing.

## Acting

`smartthings/act` tells one thing up to ten commands, in order:

```json
{"thing": "e16098f0-08bd-4ecb-aecb-9f30902bb618", "commands": [{"command": "switch.on"}, {"command": "switchLevel.setLevel", "arguments": [40]}]}
```

A `part` beside a command names one of a thing's parts, ie an outlet of a power strip, the thing itself where it is left out. `smartthings/run` runs one scene, by its id or name.

**A command may be anything, a door unlocked among them.** So an agent's every call is asked about by default. `commands` on the tag names those that may be, all of a capability or single ones, and refuses any other from whoever asks. Consent to one of those may then be given for every later call, as [`VerbRules`](https://github.com/mrchantey/beet_adapters/tree/main/crates/core) have it. `scenes` does the same for `smartthings/run`. A scene does whatever its owner put in it, whatever `commands` says.

The line whoever consents is shown holds everything sent, a door's new code among it where that is what is set.

The thing is looked for first, and an act on one in another home, without that part or not able to do it, is refused with nothing sent.

**`ACCEPTED` is not done.** SmartThings answers once it has [taken a command](https://developer.smartthings.com/docs/service-integrations/control-devices), before it is done, so the answer never says whether it was. `smartthings/thing` a moment later says how the thing is, and a followed one tells of its change. A thing out of reach may answer the same, so `health` in the answer, and the line whoever consents is shown, say so.

A command that failed among others that did not is told as one whose outcome is unknown, as is one answered by a word no page gives, or not answered at all. One whose reply was lost is never sent again by itself, no page telling of a key that would make that safe.

## Changes

`watch=["things"]` tells of the things `follow` names, up to a hundred, each time one tells of itself. The change holds what it told:

```bsx
<SmartThings account=$entity:samsung watch=["things"] follow=["b9af18af-55c8-4441-83e2-bfe6021235c4"] attributes=["contactSensor.contact"]/>
```

It asks every five minutes, or as `every` says. Served, an app holds SmartThings' [event stream](https://developer.smartthings.com/docs/service-integrations/sse-subscriptions) open too, and asks as soon as something is told there. The stream is part of a plan. Without one it is refused, and only the asking is left.

- An attribute told again as it was is a change too, so a button pressed twice is two. That SmartThings dates it anew then is assumed. A plug that tells its power every few seconds is as many, so name what you want in `attributes`.
- What is told twice between two looks is told once, as it was last: a door opened and shut within a second may be told as shut alone.
- **Each look is a call of the month's 100,000.** Asking every five minutes takes about 9,000 of them, and each event of a followed attribute one more.
- A thing taken out of the home is told by a resync alone, a warning saying meanwhile that it is gone.

## What it lacks

- Being told by webhook, which needs a public address. The stream needs none.
- The mode of the home, ie Away, and changing it.
- Making or changing scenes, rules, rooms, things and people, which the SmartThings app does.
- Pictures and live video.
- Things joining or leaving, and coming into reach or out of it, as changes.

## What it does not promise

- How often each request may be made is by its kind, and SmartThings' pages disagree on the numbers and on whether its header counts seconds or milliseconds. A request refused for it is sent again no sooner than SmartThings names, or answered with that time. A watch asks again by its own pause.
- A month's calls spent, or a plan lapsed, is one refusal, `402`, and the request is not sent again. A watch goes on asking, ever more slowly, up to every quarter of an hour, which SmartThings asks an app not to do: stop it until the plan is mended.
- SmartThings lets an app have [two event streams at once, and a token one](https://developer.smartthings.com/docs/service-integrations/sse-subscriptions), so of an app's installations no more than two are told of things as they happen.
- The stream repeats its welcome `periodically`. One silent for half an hour is taken for gone, which is assumed.
- That an app may read which home it was let into without a scope of its own is assumed, from the page that says to ask for it so.
