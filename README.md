# beet_adapters

Adapters connecting [Beet](https://github.com/mrchantey/beet) to the services an organization already uses, each in the same shape.

A downstream of Beet, depended on by path, so clone the two side by side, with `beet_fork`, which Beet itself depends on:

```sh
git clone https://github.com/mrchantey/beet
git clone https://github.com/mrchantey/beet_fork
git clone https://github.com/mrchantey/beet_adapters
```

## Layout

- `beet_adapters`: the root crate, re-exporting each adapter behind a feature named for its product. Nothing is on by default, and `AdaptersPlugin` registers whatever is enabled.
- `crates/core`: what every adapter shares.
- `crates/<name>`: an adapter, its README holding its setup and examples.

## Adapters

| feature | what it is |
| --- | --- |
| [`discord`](https://github.com/mrchantey/beet_adapters/tree/main/crates/discord) | a Discord bot on the `vendor-threads` contract, its commands requests to a router, mocked |
| [`facebook_pages`](https://github.com/mrchantey/beet_adapters/tree/main/crates/meta) | a Facebook Page's posts on the `social` contract, mocked |
| [`gmail`](https://github.com/mrchantey/beet_adapters/tree/main/crates/google) | a Gmail mailbox on the `mail` contract, mocked |
| [`instagram`](https://github.com/mrchantey/beet_adapters/tree/main/crates/meta) | an Instagram professional account's posts on the `social` contract, and what people write to it on `vendor-threads`, mocked |
| [`linkedin`](https://github.com/mrchantey/beet_adapters/tree/main/crates/linkedin) | the posts of a LinkedIn page or person on the `social` contract, mocked |
| [`messenger`](https://github.com/mrchantey/beet_adapters/tree/main/crates/meta) | what people write to a Facebook Page on the `vendor-threads` contract, mocked |
| [`slack`](https://github.com/mrchantey/beet_adapters/tree/main/crates/slack) | a Slack app's channels, threads and direct messages on the `vendor-threads` contract, mocked |
| [`telegram`](https://github.com/mrchantey/beet_adapters/tree/main/crates/telegram) | a Telegram bot's chats, groups and channels on the `vendor-threads` contract, mocked |
| [`twilio`](https://github.com/mrchantey/beet_adapters/tree/main/crates/twilio) | what people text to a number, write to it on WhatsApp or say in an account's own chat on the `vendor-threads` contract, mocked |
| [`whatsapp`](https://github.com/mrchantey/beet_adapters/tree/main/crates/meta) | what people write to a business's WhatsApp number on the `vendor-threads` contract, by webhook alone, mocked |
| [`xero`](https://github.com/mrchantey/beet_adapters/tree/main/crates/xero) | a Xero organization's invoices, payments and contacts on the `accounting` and `contacts` contracts, mocked |

## Running

This repository's own beet binary (`just cli`) is the stock runner plus every adapter, serving `main.bsx`. An adapter's examples are scenes, each an entry of its own:

```sh
just cli --help
just cli --entry=crates/discord/examples/command_demo.bsx
just test
```
