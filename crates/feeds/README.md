# beet_adapters_feeds

News, blogs and podcasts by the address of their feeds, whichever of RSS 2.0, Atom and JSON Feed each is written in, through the `feeds/` verbs. There is no vendor and nothing to sign in to: each publisher keeps a file at an address, and this reads it.

State: `mocked`. Every verb is tested against servers written from the published formats, and none has been run against a real feed.

```bsx
<Feeds
	feeds=[
		{name:"news", url:"https://www.example.com/news.xml"},
		{name:"members", secret:"MEMBERS_FEED"}
	]
	verbs=["feeds"]
	watch=["feed-items"]
/>
```

## Setup

1. Find the address of the feed, which a site links as its RSS or its feed, and give it a name in the tag. A web page's own address is refused, naming what it is.
2. Where the address is your own, ie a paid podcast's, store it as a secret and name that by `secret` instead. It and where it redirects are then in no error or log, are only asked for over https, and are given to no hub. What the items themselves say is answered as written, so a link of theirs may hold your key.

Only the feeds a scene names are asked for, so an agent given these verbs cannot have the runtime fetch an address of its choosing. A publisher chooses what else is asked for: up to ten redirects of a file, and the hub it names. None of them leaves https for http, or goes to another host written as `localhost` or as an address of a private network, though a name that resolves to one is not seen. In a browser, which follows redirects itself, only the hub is held to this.

## Its verbs

- `feeds/list` answers each feed and what it says of itself, one that cannot be read saying why.
- `feeds/items/<feed>` answers its items as the publisher orders them, most often the newest first, 50 at a time with the text of each cut short. `--page` goes on from the last page's `next`, through the older files a feed links.
- `feeds/item/<item>` answers one whole, by the id it was listed with. One listed on a later page wants that `--page` too, a feed having no way to ask for an item.

An item's `Html` is a stranger's, as its publisher wrote it, and is not made safe to show. Relative links within it are left as they are.

### Changes

`watch=["feed-items"]` tells of each item new or edited, as `feeds/item/<item>` reads it. Each feed is asked for once an hour, or as often as it suggests itself between a quarter of an hour and a day, or as `every` says, and its server answers in a line where nothing changed.

### Webhooks

Many publishers name a hub, which tells whoever asks as soon as there is something new ([WebSub](https://www.w3.org/TR/websub/)). Serve the scene at a public https address, and `changes/register --url=<that address>` asks the hub of each feed that names one to post to its `changes/hook/feeds`. A hub advertised by http is asked over https. A delivery is proven by its signature and is only ever a reason to read the feed, which goes on being polled. The feeds that name no hub are polled alone.

## What it lacks

- **RSS 1.0** and Atom from before 1.0, refused by name.
- **The `itunes:` elements of a podcast**, ie an episode's number, season, picture and length, but for the one naming a feed's new address. A length is read where Media RSS or JSON Feed gives it.
- **Finding a feed from a web page's address.**
- **A feed behind a user name and password**, or any other sign-in but a secret address.
- **What a feed says of when not to ask**, `skipHours` and `skipDays`, and `cloud`, RSS's own older way to be told.
- **Encodings** other than UTF-8, UTF-16 and ISO-8859-1, refused by name.
- **Removals.** An item leaves a feed as newer ones come, and nothing tells that from one withdrawn.

## What it does not promise

- An item that comes and goes between two polls is never told of. A busy feed wants a shorter `every`.
- An item whose publisher gives it no id is known by its link, with its title and files where others share that link, else by its words, so one edited may be told of as new. Those of a JSON Feed must have one, and are left out and shown by `changes/failed` where they have none.
- An edit is known by the date the publisher gives it, else by its title, link, text or files having changed. An Atom publisher moves that date only for what it finds significant.
- One gone from its feed for over a week is told of again when it is back.
- A feed that says it has moved gives that in `moved_to`, and only a redirect is followed there: change its address in the scene. A secret feed's `moved_to` is left out, and a warning logged.
- An RSS date in a zone its format does not name, ie `AEST`, is read as UTC, as [RFC 2822](https://www.rfc-editor.org/rfc/rfc2822.txt) has it, so it is hours out.
- No more than 100 files of one item are kept.
- Older items are read from the feed's own host alone, and from no more than 100 files.
- `changes/unregister` ends no hub's subscription at once: it is no longer renewed, and lapses with its lease, ten days being asked for and a hub free to give another, a delivery until then doing no more than have the feed read. A hub that gives less than the ten days asked for goes quiet until it is asked again, the feed being polled meanwhile. A hub that signs with SHA-384 or SHA-512 is not believed.

## Where it runs

On native and on wasm. Few feeds answer another site's page, so in a browser it needs an extension's permission or a worker.

## Examples

- [`news.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/feeds/examples/news.bsx), a few feeds as commands, and what is new in them

```sh
just cli --entry=crates/feeds/examples/news.bsx feeds/list
```
