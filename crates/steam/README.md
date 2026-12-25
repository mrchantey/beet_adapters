# beet_adapters_steam

Steam as one person has it: the games they own and how long they played each, their achievements, their friends, and the news of a game. It only reads. An independent project, neither made nor endorsed by Valve.

State: `mocked`. Every verb is tested against a mock written from Valve's published documentation and, where that is silent, from published clients, and none has been run against Steam.

```bsx
<SteamAccount bx:ref="steam" name="player" person="example_player" secret="PLAYER_STEAM"/>
<Steam account=$entity:steam games=[440] verbs=["steam"] watch=["news"]/>
```

## Setup

1. Read the terms of the Web API at `https://steamcommunity.com/dev/apiterms`, which making a key agrees to. Nobody read them for this adapter, so look there for what a key may be used for, how many requests a day it is good for, and what may be kept or shown of what it reads.
2. Make a key at `https://steamcommunity.com/dev/apikey`. By [Valve's documentation](https://partner.steamgames.com/doc/webapi_overview/auth) it needs a Steam account and a domain name to go with it.
3. `accounts/login player`, and paste it. It is kept in the secret that `secret` names.
4. Set `person` to your own Steam id, 17 digits, or to the name you chose for the address of your profile. A key names nobody, so Steam has to be told.

Valve names no scopes for a person's key, and it is not only for reading: with it the reference also [takes calls](https://partner.steamgames.com/doc/webapi/IGameServersService) that make and delete game server accounts. This adapter sends none of them, so keep the key as you would a password. `accounts/check` proves it by reading the profile of `person`, which is no proof that the key is theirs.

## Its verbs

| Verb | Answers |
| --- | --- |
| `steam/games --search=portal --limit=10` | the games they own, and the free ones they played, the most played first |
| `steam/recent` | what they played in the last two weeks |
| `steam/achievements/<game>` | every achievement of a game, and when they unlocked it, named in `--language` |
| `steam/friends` | their friends, by name, and what each is playing now |
| `steam/profile` | who they are, whether they are online and what they are playing |
| `steam/news/<game>` | what was posted about a game, the latest first, each text whole, or a blurb of at most `--length` characters |

A game goes by its number, which `steam/games` tells. All but the news take `--person`, to read of somebody else what they let be seen.

Play is counted in minutes, since early 2009.

## What is hidden

What a person hides is not read for anybody but them, so `steam/games` and `steam/recent` read a hidden library only where the key and `person` are the same person's. Hidden games and friends are errors and no empty list, and a hidden profile has no `state`, since Steam calls it offline whatever is so.

## Watching

`watch=["news"]` tells of each post about `games`, asking every half hour or as `every` says. A change holds the post with its text, or a blurb of at most 500 characters where it is longer. A post is told of by its own date, so one listed more than a day after it, or edited, is not. There is no webhook.

## Limits

Valve's documentation says that a request may be refused for asking too often, and not how often that is. The adapter asks twice a second at most, waits where it is refused for it, and leaves the day's allowance, which the terms may name, to `every`.

## What it lacks

- Trade offers and inventories: no page read shows what they answer.
- What is on the store, prices and a wishlist, which are of other interfaces.
- Anything a game's own maker may do, which takes a publisher's key.
- How rare an achievement is, a person's level and badges, and how many are playing a game.
- Watching what somebody plays or unlocks.

## What it does not promise

Valve's [reference](https://partner.steamgames.com/doc/webapi) says what each method takes and shows the answers of few, and its [wiki](https://developer.valvesoftware.com/wiki/Steam_Web_API) lists the fields of most without the object they are in. These are the word of published clients, [`steamapi`](https://www.npmjs.com/package/steamapi), [`steam-webapi-ts`](https://www.npmjs.com/package/@j4ckofalltrades/steam-webapi-ts) and [`steam-rs`](https://crates.io/crates/steam-rs), and not Valve's:

- The outer object of games, achievements and friends, and that achievements say `success` and why not.
- All of what a name is looked up by, `42` being that nobody has it, and that an id is 17 digits.
- When a game was last played, and the names of a profile's fields and states beyond the example Valve gives.
- That a hidden profile is answered as offline.
- That a list of friends may be answered with nothing where there are none.

And these are assumed:

- That an answer with neither games nor a count of them is of a hidden library.
- That a hidden list of friends, which Steam answers as it does a refused key, is told from one by the key still reading a profile.
- That an answer of no list of friends is of none, but where the profile is hidden too.
- That a refusal with no reason of its own is of the key, as [Valve's status codes](https://partner.steamgames.com/doc/webapi_overview/responses) have it.
- That the achievements of a game come with those still locked, the reference speaking of the unlocked ones and published clients of both.
- That posts are listed latest first where there are more than were asked for.

The text of a post is as its feed wrote it, HTML for one, so treat it as anything else a stranger wrote.

## Where it runs

On native and on wasm. Whether Steam lets a page of another site ask is unproven, and a key in a page is a key given away.

## Examples

- [`play.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/steam/examples/play.bsx), games, achievements and friends as commands
- [`news.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/steam/examples/news.bsx), the news of two games, watched

```sh
just cli --entry=crates/steam/examples/play.bsx steam/games --limit=10
```
