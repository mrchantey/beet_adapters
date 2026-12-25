# beet_adapters_home_assistant

A home by its [Home Assistant](https://www.home-assistant.io/): how each thing in it is and was, acting on it once a person allows it, and what changes as it happens, by verbs of its own. An independent project, neither made nor endorsed by Home Assistant or the Open Home Foundation.

State: `mocked`. Every verb is tested against a mock written from the server's own source, as the [`homeassistant` 2026.12.3 package](https://pypi.org/project/homeassistant/2026.12.3/) publishes it, and from the [documentation for its users](https://www.home-assistant.io/docs/), and none has been run against a real home. The guides to its API, on its developers' site, were not read.

```bsx
<HomeAssistantAccount bx:ref="home" name="home" secret="HOME_ASSISTANT" address="http://homeassistant.local:8123"/>
<HomeAssistant account=$entity:home verbs=["home_assistant/things", "home_assistant/act"] actions=["light", "scene.turn_on"]/>
```

## Setup

1. Open Home Assistant as the user this is to act as. In their profile, under Security, make a [long-lived access token](https://www.home-assistant.io/docs/authentication/).
2. Keep it as the secret the account's `secret` names, in the environment or in the entry's secrets document by `secrets/set HOME_ASSISTANT`.
3. Name as `address` what a browser opens it at, its port with it. `accounts/check home` then says what the home is called.

**The token does everything its user may**: Home Assistant gives one no scopes. Removing it in the same place ends it.

`address` is `https` anywhere. Plain `http`, which Home Assistant speaks until it is given a certificate, is taken only for an address of the home's own network: `localhost`, a private address such as `192.168.1.50`, a name with no dot, or one ending in `.local`, `.lan`, `.internal` or `.home.arpa`. There the token crosses that network in the clear, as a browser's own does. A home behind a path of another site is not reached. One behind a reverse proxy [refuses every request](https://www.home-assistant.io/integrations/http/) until it is told to trust the proxy. A user set to log in from the home's own network alone is refused from elsewhere.

Each request refused as `401` counts as a failed sign-in, and one for what the user may not have is refused so too. Where [IP banning](https://www.home-assistant.io/integrations/http/) is turned on, which it is not by default, a token that was removed and is still asked with takes this machine's address out, until it is removed from `ip_bans.yaml` and Home Assistant is restarted.

## Reading

A thing is what Home Assistant calls an entity, and its id is its kind and its name, ie `light.kitchen`. A room is an area.

- `home_assistant/things` lists every thing the user may see, by `--kind`, `--name` and `--room`. `home_assistant/thing/<id>` tells everything of one, but for what opens a camera or a player to whoever holds it, which is left out of what an action answers too: each `access_token`, and each address with a `token` or a signature in its query.
- `home_assistant/rooms` lists the rooms. **It takes an administrator's token**, as does every `--room` and every act on one, no other request telling of a room. A home of thousands of things may be too large for the answer, which Home Assistant holds to 256 KiB.
- `home_assistant/history/<id>` tells what one was, a day back or between `--since` and `--until`, its attributes left out. Home Assistant [keeps ten days](https://www.home-assistant.io/integrations/recorder/) unless told otherwise.
- `home_assistant/picture/<id>` is what a `camera` sees now or what an `image` shows, as the file itself.
- `home_assistant/forecast/<id>` is what a `weather` expects, `--by` day, hour or half day where its service tells each.
- `home_assistant/events/<id>` is what is on in a `calendar`, for a week from now unless told otherwise, and `home_assistant/items/<id>` what is on a `todo` list.

`unavailable` as a state is a thing Home Assistant cannot reach, and `unknown` one that has not said.

## Acting

`home_assistant/actions` lists what the home can be asked to do, by `--kind`, with what each takes. Its owner's own scripts are among them. `home_assistant/act` asks for one:

```json
{"action": "light.turn_on", "things": ["light.kitchen"], "rooms": ["Living room"], "data": {"brightness_pct": 40}}
```

It is held until the action is over, and answers each thing that changed by then, with what the action itself answers.

**An action may be anything, a door unlocked or a script run.** So an agent's every call is asked about by default. `actions` on the tag names those that may be, whole kinds or one action, and refuses any other from whoever asks. Consent to one of those may then be given for every later call, as [`VerbRules`](https://github.com/mrchantey/beet_adapters/tree/main/crates/core) have it. A script or a scene that is let through does whatever its owner wrote in it.

Home Assistant answers an act on a thing that is not there, is of another kind or is out of reach as done, and does nothing. So every thing and room is looked for first, and such an act is refused, as is one naming `things` or `rooms` for an action that does not say it is done to any, ie a script called by its own name. What to act on is said by `things` and `rooms` alone, never within `data`, so whoever is asked sees all of it.

An act that fails at a device may have been done to the others, as may one refused for one of several things, ie a lock wanting its code, and a script or a scene refused at a step. These say their outcome is unknown. One whose reply was lost is never sent again by itself, Home Assistant honoring no key for one, and goes on though nobody waits for it.

## Changes

`watch=["things"]` tells of the things `follow` names, each time the state of one is another. The change holds what it was then:

```bsx
<HomeAssistant account=$entity:home watch=["things"] follow=["binary_sensor.front_door"]/>
```

Served, it holds Home Assistant's own socket open, so a change is told as it happens. It asks once a minute besides, or as `every` says, which is all `changes/poll` does.

- A change of an attribute alone, ie a light made dimmer, is none, but for an entity [set to force its updates](https://www.home-assistant.io/docs/configuration/state_object/), ie some MQTT and KNX sensors, which is told each time it reports.
- A thing that came back as it was between two polls, with no socket held, is told once and not twice.
- When Home Assistant starts again, things may be told of though they are as they were.
- A thing removed is told by a resync alone.

## What it lacks

- Rooms for a user who is no administrator.
- Making or changing automations, scenes, rooms and users, which its own pages do.
- Acting on a device, a floor or a label.
- Live video, and speaking to its assistant.
- Its calendars and lists on the `calendars` and `tasks` contracts. An act of `calendar.create_event` or `todo.add_item` writes to one.

## What it does not promise

- `changed` holds what Home Assistant knew once the action was over. A device slow to say what it did is not in it, and `home_assistant/thing` tells later.
- A light that is already as it is asked to be changes nothing, and is not among them.
- An act on a room is done to what in it can be, and passes over without a word what is out of reach, hidden, or a setting or diagnostic of a device, each of which `home_assistant/rooms` still lists.
