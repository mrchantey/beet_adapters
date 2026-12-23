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
| [`asana`](https://github.com/mrchantey/beet_adapters/tree/main/crates/asana) | the projects of an Asana account on the `tasks` contract, mocked |
| [`campaign_monitor`](https://github.com/mrchantey/beet_adapters/tree/main/crates/campaign_monitor) | the lists and campaigns of a Campaign Monitor client on the `newsletter` contract, mocked |
| [`discord`](https://github.com/mrchantey/beet_adapters/tree/main/crates/discord) | a Discord bot on the `vendor-threads` contract, its commands requests to a router, mocked |
| [`dropbox`](https://github.com/mrchantey/beet_adapters/tree/main/crates/dropbox) | the files of a Dropbox on the `files` contract, mocked |
| [`facebook_pages`](https://github.com/mrchantey/beet_adapters/tree/main/crates/meta) | a Facebook Page's posts on the `social` contract, mocked |
| [`gmail`](https://github.com/mrchantey/beet_adapters/tree/main/crates/google) | a Gmail mailbox on the `mail` contract, mocked |
| [`hubspot`](https://github.com/mrchantey/beet_adapters/tree/main/crates/hubspot) | the people of a HubSpot account and its marketing emails on the `contacts` and `newsletter` contracts, mocked |
| [`instagram`](https://github.com/mrchantey/beet_adapters/tree/main/crates/meta) | an Instagram professional account's posts on the `social` contract, and what people write to it on `vendor-threads`, mocked |
| [`jira`](https://github.com/mrchantey/beet_adapters/tree/main/crates/jira) | the projects of a Jira Cloud site on the `tasks` contract, mocked |
| [`jotform`](https://github.com/mrchantey/beet_adapters/tree/main/crates/jotform) | the forms of a Jotform account and their answers on the `forms` contract, mocked |
| [`klaviyo`](https://github.com/mrchantey/beet_adapters/tree/main/crates/klaviyo) | the lists, campaigns and profiles of a Klaviyo account on the `newsletter` and `contacts` contracts, mocked |
| [`linkedin`](https://github.com/mrchantey/beet_adapters/tree/main/crates/linkedin) | the posts of a LinkedIn page or person on the `social` contract, mocked |
| [`mailchimp`](https://github.com/mrchantey/beet_adapters/tree/main/crates/mailchimp) | the audiences, campaigns and contacts of a Mailchimp account on the `newsletter` and `contacts` contracts, mocked |
| [`messenger`](https://github.com/mrchantey/beet_adapters/tree/main/crates/meta) | what people write to a Facebook Page on the `vendor-threads` contract, mocked |
| [`monday`](https://github.com/mrchantey/beet_adapters/tree/main/crates/monday) | the boards of a monday.com account on the `tasks` contract, mocked |
| [`salesforce`](https://github.com/mrchantey/beet_adapters/tree/main/crates/salesforce) | the contacts of a Salesforce org on the `contacts` contract, mocked |
| [`slack`](https://github.com/mrchantey/beet_adapters/tree/main/crates/slack) | a Slack app's channels, threads and direct messages on the `vendor-threads` contract, mocked |
| [`surveymonkey`](https://github.com/mrchantey/beet_adapters/tree/main/crates/surveymonkey) | the surveys of a SurveyMonkey account and their answers on the `forms` contract, mocked |
| [`telegram`](https://github.com/mrchantey/beet_adapters/tree/main/crates/telegram) | a Telegram bot's chats, groups and channels on the `vendor-threads` contract, mocked |
| [`tiktok`](https://github.com/mrchantey/beet_adapters/tree/main/crates/tiktok) | the posts of a TikTok account on the `social` contract, mocked |
| [`trello`](https://github.com/mrchantey/beet_adapters/tree/main/crates/trello) | the boards of a Trello account on the `tasks` contract, mocked |
| [`twilio`](https://github.com/mrchantey/beet_adapters/tree/main/crates/twilio) | what people text to a number, write to it on WhatsApp or say in an account's own chat on the `vendor-threads` contract, mocked |
| [`typeform`](https://github.com/mrchantey/beet_adapters/tree/main/crates/typeform) | the forms of a Typeform account and their answers on the `forms` contract, mocked |
| [`whatsapp`](https://github.com/mrchantey/beet_adapters/tree/main/crates/meta) | what people write to a business's WhatsApp number on the `vendor-threads` contract, by webhook alone, mocked |
| [`xero`](https://github.com/mrchantey/beet_adapters/tree/main/crates/xero) | a Xero organization's invoices, payments and contacts on the `accounting` and `contacts` contracts, mocked |
| [`zoom`](https://github.com/mrchantey/beet_adapters/tree/main/crates/zoom) | a Zoom user's calendars on the `calendars` contract, and their meetings, mocked |

## Running

This repository's own beet binary (`just cli`) is the stock runner plus every adapter, serving `main.bsx`. An adapter's examples are scenes, each an entry of its own:

```sh
just cli --help
just cli --entry=crates/discord/examples/command_demo.bsx
just test
```
