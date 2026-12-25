# beet_adapters_spotify

What one person is hearing on Spotify, their library and their playlists, through verbs of its own. An independent project, neither made nor endorsed by Spotify.

State: `mocked`. Every verb is tested against a mock written from [Spotify's documentation](https://developer.spotify.com/personal/documentation/web-api), and none has been run against a real account.

```bsx
<SpotifyAccount bx:ref="home" name="home" client_id="AppClientId" secret="HOME_SPOTIFY"/>
<Spotify account=$entity:home verbs=["spotify", "spotify/play", "spotify/pause"] watch=["history"]/>
```

## Setup

1. Create an app of your own in the [dashboard](https://developer.spotify.com/dashboard), which takes a Spotify account with Premium. It is of the [Personal tier](https://developer.spotify.com/personal/documentation/web-api/concepts/access-tiers), for you and for up to five people you list under **User Management**. Anybody else may sign in and is then refused everything.
2. Put `http://127.0.0.1:8000/oauth/callback` as its [redirect address](https://developer.spotify.com/personal/documentation/web-api/concepts/redirect_uri), a port being asked for there though any is taken after. `localhost` is refused.
3. Put its client id as the account's `client_id`, then `accounts/login home`. No client secret is asked for. The session is kept in the secret that `secret` names.

Every act on a player, ie `spotify/play`, needs Premium of whoever is signed in, a [listed user](https://developer.spotify.com/personal/documentation/web-api/concepts/user-management) too.

Spotify ends a session [180 days](https://developer.spotify.com/personal/documentation/web-api/concepts/refresh-tokens) after its sign-in however much it is used, so sign in again then.

| For | Scopes |
| --- | --- |
| every account, `spotify/search`, `spotify/item`, `spotify/playlist` | none |
| `spotify/contents` | `playlist-read-private` |
| `spotify/playing`, `spotify/devices`, `spotify/queue` | `user-read-playback-state` |
| `spotify/play` and every other act on a player | `user-modify-playback-state` |
| `spotify/history`, `watch` | `user-read-recently-played` |
| `spotify/library` | `user-library-read`, `user-follow-read` |
| `spotify/is-saved` | those two and `playlist-read-private` |
| `spotify/save`, `spotify/unsave` | `user-library-modify`, `user-follow-modify`, `playlist-modify-public` |
| `spotify/top` | `user-top-read` |
| `spotify/playlists` | `playlist-read-private`, `playlist-read-collaborative` |
| `spotify/create-playlist` | `playlist-modify-public`, `playlist-modify-private` |
| every other act on a playlist | those two and `playlist-read-private` |

`accounts/logout` forgets the session here, Spotify documenting no address to revoke one by. To take the app's access away for good, remove it at [your account's apps](https://www.spotify.com/account/apps/).

## Its verbs

Everything is named by its uri, ie `spotify:track:..`, or by the address it is shared by, `https://open.spotify.com/track/..`. `--item` is given once for each where a verb takes more than one.

What there is:

- `spotify/search --query="moonlight sonata" --kind=album` finds one kind of thing, ten to a page and a thousand in all.
- `spotify/item` is one thing, `null` where there is none.
- `spotify/contents` is what is in an album, a playlist, a show or an audiobook, or the albums of an artist. Each has its `index`, which counts what is gone from Spotify and so is left out. What is in a playlist of Spotify's own is told to nobody.

What the user hears:

- `spotify/playing`, `spotify/devices` and `spotify/queue` say what is on, where it may be, and what comes next.
- `spotify/play` plays an album, artist, playlist or show, from its `first` where that is given and it is an album or a playlist, or else tracks and episodes. With no `item` it goes on with what was paused.
- `spotify/pause`, `next`, `previous`, `seek`, `volume`, `shuffle`, `repeat`, `enqueue` and `transfer` do as they say, on the active device or the `device` named.
- `spotify/history` is the tracks heard and `spotify/top` the user's top tracks or artists, by what Spotify calls their affinity.

What the user keeps:

- `spotify/library` lists what is saved of one kind, and `spotify/is-saved`, `save` and `unsave` take up to forty things at once. An artist or a playlist is saved by following it.
- `spotify/playlists` and `spotify/playlist` say what a playlist is.
- `spotify/create-playlist` makes one that is private unless `--public`, where Spotify's own default is public.
- `spotify/update-playlist` renames or shows one the user owns. `add-to-playlist`, `remove-from-playlist` and `move-in-playlist` change what is in one they own, or one that is collaborative. An item is assumed to be removed from every place it is in. A move names the `snapshot` the playlist was read at, and is refused where it has changed since.

## Changes

`watch=["history"]` polls the history every five minutes, or as `every` says, and tells of each track heard by its uri. One heard again is another change of the same track, and one heard twice between two polls may be told of once. Podcasts are not in the history, Spotify leaving them out. It has no webhook.

## Limits

Spotify [publishes no number](https://developer.spotify.com/personal/documentation/web-api/concepts/rate-limits-personal), so the adapter holds to no pace and waits where it is told it was too often. A quota that is spent is said to be, and not asked for again. Quotas are shared by every app of one developer.

## What it lacks

- Deleting a playlist: Spotify has it that one is taken out of the library, by `spotify/unsave`, and never deleted.
- Files of the user's own: they are listed, and cannot be added, removed or played by name.
- Folders of playlists, which Spotify tells nothing of, and the picture of one.
- Following another user: `spotify/save` takes no `spotify:user:` uri.
- Writing a whole playlist over, and how far into an episode the user is.

## What it does not promise

- That a player has done as it was asked: no page says it has by the time it answers, and Spotify says "the order of execution is not guaranteed" of one player request beside another. `spotify/playing` says what came of it.
- An act that may have happened, its reply being lost, is never sent again where twice would differ, ie `next`, `enqueue`, `create-playlist` and `add-to-playlist`. It says its outcome is unknown and where to look.
- That a playlist is not changed by another between a move's look at its snapshot and the move, Spotify holding no write to one.
- That a chapter is read by the uri it is listed with: Spotify's reference names one by an episode's uri, so `spotify/item` asks for a chapter where there is no such episode, and no page says what the episode's address answers for one.
- `spotify/play` of a show or an episode: Spotify's reference names albums, artists, playlists and tracks, and says nothing of the other two.

## Terms

Spotify's [Developer Policy](https://developer.spotify.com/personal/documentation/policy) and [Developer Terms](https://developer.spotify.com/personal/documentation/terms) are the user's to keep to. They let no AI model take in what Spotify answers, and allow no agent or assistant, an AI one or not, nor control by voice or gesture, so the examples refuse every call of an agent's, by `VerbRules`. They also forbid analyzing what Spotify answers or building a profile of a user from it, any commercial use of a Personal app, keeping what it answers for longer than the app needs it, and raising counts by a script.

## Where it runs

On native and on wasm. A page of its own cannot sign in, the redirect being to the machine itself.

## Examples

- [`player.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/spotify/examples/player.bsx), what one person is hearing, and playing something else
- [`playlists.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/spotify/examples/playlists.bsx), their playlists, and making another

```sh
just cli --entry=crates/spotify/examples/player.bsx spotify/playing
```
