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
| [`airbnb`](https://github.com/mrchantey/beet_adapters/tree/main/crates/airbnb) | a host's guests and bookings on Airbnb on the `vendor-threads` and `bookings` contracts, through the host's own browser, mocked, and of no use on the real site until its pages' names are read |
| [`airtable`](https://github.com/mrchantey/beet_adapters/tree/main/crates/airtable) | the tables of an Airtable base on the `table` contract, mocked |
| [`asana`](https://github.com/mrchantey/beet_adapters/tree/main/crates/asana) | the projects of an Asana account on the `tasks` contract, mocked |
| [`booking_com`](https://github.com/mrchantey/beet_adapters/tree/main/crates/booking_com) | the guests of a property on Booking.com and their bookings on the `vendor-threads` and `bookings` contracts, through the host's own browser, mocked, and of no use on the real site until its pages' names are read |
| [`caldav`](https://github.com/mrchantey/beet_adapters/tree/main/crates/caldav) | any calendar that speaks CalDAV on the `calendars` contract, mocked |
| [`calendly`](https://github.com/mrchantey/beet_adapters/tree/main/crates/calendly) | the meetings one person holds by Calendly on the `bookings` and `appointments` contracts, mocked |
| [`campaign_monitor`](https://github.com/mrchantey/beet_adapters/tree/main/crates/campaign_monitor) | the lists and campaigns of a Campaign Monitor client on the `newsletter` contract, mocked |
| [`cliniko`](https://github.com/mrchantey/beet_adapters/tree/main/crates/cliniko) | the appointments of a practice by Cliniko on the `bookings` and `appointments` contracts, mocked |
| [`cloudbeds`](https://github.com/mrchantey/beet_adapters/tree/main/crates/cloudbeds) | the reservations and nights of a Cloudbeds property on the `bookings` and `stays` contracts, mocked |
| [`deputy`](https://github.com/mrchantey/beet_adapters/tree/main/crates/deputy) | the roster of a business by Deputy on the `staff` contract, mocked |
| [`discord`](https://github.com/mrchantey/beet_adapters/tree/main/crates/discord) | a Discord bot on the `vendor-threads` contract, its commands requests to a router, mocked |
| [`dropbox`](https://github.com/mrchantey/beet_adapters/tree/main/crates/dropbox) | the files of a Dropbox on the `files` contract, mocked |
| [`employment_hero`](https://github.com/mrchantey/beet_adapters/tree/main/crates/employment_hero) | the roster of an organization by Employment Hero on the `staff` contract, mocked |
| [`eventbrite`](https://github.com/mrchantey/beet_adapters/tree/main/crates/eventbrite) | an organization's events on Eventbrite on the `ticketing` and `orders` contracts, and making one, mocked |
| [`excel`](https://github.com/mrchantey/beet_adapters/tree/main/crates/microsoft) | the tables of an Excel workbook on the `table` contract, mocked |
| [`facebook_pages`](https://github.com/mrchantey/beet_adapters/tree/main/crates/meta) | a Facebook Page's posts on the `social` contract, mocked |
| [`feeds`](https://github.com/mrchantey/beet_adapters/tree/main/crates/feeds) | news, blogs and podcasts by their RSS, Atom and JSON feeds, read and watched, mocked |
| [`github`](https://github.com/mrchantey/beet_adapters/tree/main/crates/github) | the issues and pull requests of GitHub repositories on the `tasks` contract, and their comments, labels and releases, mocked |
| [`gmail`](https://github.com/mrchantey/beet_adapters/tree/main/crates/google) | a Gmail mailbox on the `mail` contract, mocked |
| [`google_calendar`](https://github.com/mrchantey/beet_adapters/tree/main/crates/google) | a person's Google calendars on the `calendars` contract, mocked |
| [`google_chat`](https://github.com/mrchantey/beet_adapters/tree/main/crates/google) | the spaces and chats of a person in Google Chat on the `vendor-threads` contract, mocked |
| [`google_contacts`](https://github.com/mrchantey/beet_adapters/tree/main/crates/google) | the contacts of a Google account, and what changes among them, mocked |
| [`google_docs`](https://github.com/mrchantey/beet_adapters/tree/main/crates/google) | the documents of a person in Google Docs, read and written as Markdown by routes of its own, mocked |
| [`google_drive`](https://github.com/mrchantey/beet_adapters/tree/main/crates/google) | the files of a person's Google Drive on the `files` contract, mocked |
| [`google_forms`](https://github.com/mrchantey/beet_adapters/tree/main/crates/google) | the Google forms of a person and their answers on the `forms` contract, mocked |
| [`google_groups`](https://github.com/mrchantey/beet_adapters/tree/main/crates/google) | who is in the Google Groups of an organization, and somebody added, raised or taken out, mocked |
| [`google_meet`](https://github.com/mrchantey/beet_adapters/tree/main/crates/google) | the calls a person held on Google Meet, who came and what was said, and a meeting made or ended, mocked |
| [`google_photos`](https://github.com/mrchantey/beet_adapters/tree/main/crates/google) | the pictures a person picks from Google Photos, and those uploaded to it, mocked |
| [`google_sheets`](https://github.com/mrchantey/beet_adapters/tree/main/crates/google) | the tables of a Google spreadsheet on the `table` contract, mocked |
| [`google_slides`](https://github.com/mrchantey/beet_adapters/tree/main/crates/google) | the presentations of a person in Google Slides, what is on each slide read and written as Markdown by routes of its own, mocked |
| [`google_tasks`](https://github.com/mrchantey/beet_adapters/tree/main/crates/google) | the task lists of a person in Google Tasks on the `tasks` contract, mocked |
| [`google_translate`](https://github.com/mrchantey/beet_adapters/tree/main/crates/google) | texts and documents in another language by Google Translate, which charges for them, mocked |
| [`home_assistant`](https://github.com/mrchantey/beet_adapters/tree/main/crates/home_assistant) | a home by its Home Assistant: how each thing in it is, acting on it and what changes, by verbs of its own, mocked |
| [`hubspot`](https://github.com/mrchantey/beet_adapters/tree/main/crates/hubspot) | the people of a HubSpot account and its marketing emails on the `contacts` and `newsletter` contracts, mocked |
| [`humanitix`](https://github.com/mrchantey/beet_adapters/tree/main/crates/humanitix) | a host's events on Humanitix on the `ticketing` and `orders` contracts, and the door, mocked |
| [`imap`](https://github.com/mrchantey/beet_adapters/tree/main/crates/imap) | any mailbox that speaks IMAP on the `mail` contract, sending by SMTP, mocked |
| [`instagram`](https://github.com/mrchantey/beet_adapters/tree/main/crates/meta) | an Instagram professional account's posts on the `social` contract, and what people write to it on `vendor-threads`, mocked |
| [`jira`](https://github.com/mrchantey/beet_adapters/tree/main/crates/jira) | the projects of a Jira Cloud site on the `tasks` contract, mocked |
| [`jotform`](https://github.com/mrchantey/beet_adapters/tree/main/crates/jotform) | the forms of a Jotform account and their answers on the `forms` contract, mocked |
| [`klaviyo`](https://github.com/mrchantey/beet_adapters/tree/main/crates/klaviyo) | the lists, campaigns and profiles of a Klaviyo account on the `newsletter` and `contacts` contracts, mocked |
| [`line`](https://github.com/mrchantey/beet_adapters/tree/main/crates/line) | what people write to a LINE Official Account on the `vendor-threads` contract, by webhook alone, mocked |
| [`linkedin`](https://github.com/mrchantey/beet_adapters/tree/main/crates/linkedin) | the posts of a LinkedIn page or person on the `social` contract, mocked |
| [`mailchimp`](https://github.com/mrchantey/beet_adapters/tree/main/crates/mailchimp) | the audiences, campaigns and contacts of a Mailchimp account on the `newsletter` and `contacts` contracts, mocked |
| [`mastodon`](https://github.com/mrchantey/beet_adapters/tree/main/crates/mastodon) | the posts of an account on any Mastodon server on the `social` contract, mocked |
| [`matrix`](https://github.com/mrchantey/beet_adapters/tree/main/crates/matrix) | the rooms and direct messages of a Matrix account, as Element shows them, on the `vendor-threads` contract, mocked |
| [`messenger`](https://github.com/mrchantey/beet_adapters/tree/main/crates/meta) | what people write to a Facebook Page on the `vendor-threads` contract, mocked |
| [`microsoft_teams`](https://github.com/mrchantey/beet_adapters/tree/main/crates/microsoft) | the chats and channels of a person in Microsoft Teams on the `vendor-threads` contract, mocked |
| [`mindbody`](https://github.com/mrchantey/beet_adapters/tree/main/crates/mindbody) | the appointments and classes of a business by Mindbody on the `bookings` and `appointments` contracts, mocked |
| [`momence`](https://github.com/mrchantey/beet_adapters/tree/main/crates/momence) | the bookings and members of a studio by Momence on the `bookings` and `contacts` contracts, and its classes, check-ins and passes by verbs of its own, mocked |
| [`monday`](https://github.com/mrchantey/beet_adapters/tree/main/crates/monday) | the boards of a monday.com account on the `tasks` contract, mocked |
| [`myob`](https://github.com/mrchantey/beet_adapters/tree/main/crates/myob) | the books and contacts of a MYOB company file on the `accounting` and `contacts` contracts, mocked |
| [`notion`](https://github.com/mrchantey/beet_adapters/tree/main/crates/notion) | the databases of a Notion workspace on the `table` and `tasks` contracts, mocked |
| [`onedrive`](https://github.com/mrchantey/beet_adapters/tree/main/crates/microsoft) | the files of a person's OneDrive or of a SharePoint site on the `files` contract, mocked |
| [`outlook`](https://github.com/mrchantey/beet_adapters/tree/main/crates/microsoft) | the mail of a Microsoft account on the `mail` contract, mocked |
| [`outlook_calendar`](https://github.com/mrchantey/beet_adapters/tree/main/crates/microsoft) | a person's Outlook calendars on the `calendars` contract, mocked |
| [`paypal`](https://github.com/mrchantey/beet_adapters/tree/main/crates/paypal) | the payments of a PayPal business account on the `payments` contract, mocked |
| [`peertube`](https://github.com/mrchantey/beet_adapters/tree/main/crates/peertube) | the videos of a channel on MakerTube or any other PeerTube, on the `social` contract, mocked |
| [`pinterest`](https://github.com/mrchantey/beet_adapters/tree/main/crates/pinterest) | the pins of a Pinterest board on the `social` contract, and boards, search, saving and analytics by verbs of its own, mocked |
| [`quickbooks`](https://github.com/mrchantey/beet_adapters/tree/main/crates/quickbooks) | the books and contacts of a QuickBooks Online company on the `accounting` and `contacts` contracts, mocked |
| [`raisely`](https://github.com/mrchantey/beet_adapters/tree/main/crates/raisely) | the donations of a Raisely campaign on the `payments` contract, mocked |
| [`salesforce`](https://github.com/mrchantey/beet_adapters/tree/main/crates/salesforce) | the contacts of a Salesforce org on the `contacts` contract, mocked |
| [`shopify`](https://github.com/mrchantey/beet_adapters/tree/main/crates/shopify) | a Shopify shop on the `catalog`, `orders`, `payments`, `contacts` and `newsletter` contracts, mocked |
| [`slack`](https://github.com/mrchantey/beet_adapters/tree/main/crates/slack) | a Slack app's channels, threads and direct messages on the `vendor-threads` contract, mocked |
| [`smartthings`](https://github.com/mrchantey/beet_adapters/tree/main/crates/smartthings) | a home by Samsung SmartThings, how each thing in it is and was, acting on it and what changes, by verbs of its own, mocked |
| [`spotify`](https://github.com/mrchantey/beet_adapters/tree/main/crates/spotify) | what one person hears on Spotify, their library and their playlists, by verbs of its own, mocked |
| [`square`](https://github.com/mrchantey/beet_adapters/tree/main/crates/square) | a location of a Square seller on the `catalog`, `orders`, `payments`, `contacts`, `bookings`, `appointments` and `staff` contracts, mocked |
| [`squarespace`](https://github.com/mrchantey/beet_adapters/tree/main/crates/squarespace) | the store and people of a Squarespace site on the `catalog`, `orders`, `payments`, `contacts` and `newsletter` contracts, mocked |
| [`stack_exchange`](https://github.com/mrchantey/beet_adapters/tree/main/crates/stack_exchange) | the questions, answers and inbox of a user of Stack Overflow or any other Stack Exchange site, by verbs of its own, mocked |
| [`steam`](https://github.com/mrchantey/beet_adapters/tree/main/crates/steam) | the games, play time, achievements and friends of a person on Steam, and the news of a game, by verbs of its own, mocked |
| [`stripe`](https://github.com/mrchantey/beet_adapters/tree/main/crates/stripe) | the payments, products and customers of a Stripe account on the `payments`, `catalog` and `contacts` contracts, mocked |
| [`surveymonkey`](https://github.com/mrchantey/beet_adapters/tree/main/crates/surveymonkey) | the surveys of a SurveyMonkey account and their answers on the `forms` contract, mocked |
| [`telegram`](https://github.com/mrchantey/beet_adapters/tree/main/crates/telegram) | a Telegram bot's chats, groups and channels on the `vendor-threads` contract, mocked |
| [`ticket_tailor`](https://github.com/mrchantey/beet_adapters/tree/main/crates/ticket_tailor) | a box office's events on Ticket Tailor on the `ticketing` contract, the door, and giving or voiding a ticket, mocked |
| [`tiktok`](https://github.com/mrchantey/beet_adapters/tree/main/crates/tiktok) | the posts of a TikTok account on the `social` contract, mocked |
| [`transport_nsw`](https://github.com/mrchantey/beet_adapters/tree/main/crates/transport_nsw) | public transport across New South Wales, its trips, departures and alerts, by verbs of its own, mocked |
| [`trello`](https://github.com/mrchantey/beet_adapters/tree/main/crates/trello) | the boards of a Trello account on the `tasks` contract, mocked |
| [`twilio`](https://github.com/mrchantey/beet_adapters/tree/main/crates/twilio) | what people text to a number, write to it on WhatsApp or say in an account's own chat on the `vendor-threads` contract, mocked |
| [`twitch`](https://github.com/mrchantey/beet_adapters/tree/main/crates/twitch) | the chat rooms of Twitch channels on the `vendor-threads` contract, and who is live, a channel, its schedule and its clips by verbs of its own, mocked |
| [`typeform`](https://github.com/mrchantey/beet_adapters/tree/main/crates/typeform) | the forms of a Typeform account and their answers on the `forms` contract, mocked |
| [`webflow`](https://github.com/mrchantey/beet_adapters/tree/main/crates/webflow) | the articles and forms of a Webflow site on the `articles` and `forms` contracts, mocked |
| [`whatsapp`](https://github.com/mrchantey/beet_adapters/tree/main/crates/meta) | what people write to a business's WhatsApp number on the `vendor-threads` contract, by webhook alone, mocked |
| [`wix`](https://github.com/mrchantey/beet_adapters/tree/main/crates/wix) | a Wix site on the `articles`, `forms`, `catalog`, `orders`, `payments` and `contacts` contracts, mocked |
| [`woocommerce`](https://github.com/mrchantey/beet_adapters/tree/main/crates/woocommerce) | a WooCommerce shop on the `catalog`, `orders`, `payments` and `contacts` contracts, mocked |
| [`wordpress`](https://github.com/mrchantey/beet_adapters/tree/main/crates/wordpress) | the posts of a WordPress site on the `articles` contract, mocked |
| [`x`](https://github.com/mrchantey/beet_adapters/tree/main/crates/x) | the posts of an X account on the `social` contract, mocked |
| [`xero`](https://github.com/mrchantey/beet_adapters/tree/main/crates/xero) | a Xero organization's invoices, payments and contacts on the `accounting` and `contacts` contracts, mocked |
| [`youtube`](https://github.com/mrchantey/beet_adapters/tree/main/crates/google) | the videos of a YouTube channel on the `social` contract, mocked |
| [`zoom`](https://github.com/mrchantey/beet_adapters/tree/main/crates/zoom) | a Zoom user's calendars on the `calendars` contract, and their meetings, mocked |

A place offering no more than the address of a calendar, as most letting sites do, is read by `<IcsFeed/>` and told which nights are taken by `<ServeBusyFeed/>`, both of [`crates/core`](https://github.com/mrchantey/beet_adapters/tree/main/crates/core).

## Running

This repository's own beet binary (`just cli`) is the stock runner plus every adapter, serving `main.bsx`. An adapter's examples are scenes, each an entry of its own:

```sh
just cli --help
just cli --entry=crates/discord/examples/command_demo.bsx
just test
```
