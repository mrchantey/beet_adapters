# beet_adapters_booking_com

The guests of a property on Booking.com and their bookings, worked through the browser the host is signed in with: what guests write through the `vendor-threads/` verbs, who stays when through `bookings/`. An independent project, neither made nor endorsed by Booking.com.

State: `mocked`, **and not yet able to work the real site**. None of Booking.com's pages was read in making it, so every address and name the adapter looks for is invented and kept in one file, [`names.rs`](https://github.com/mrchantey/beet_adapters/blob/main/crates/booking_com/src/names.rs), marked unconfirmed. Each is such as no real page holds, so against Booking.com a verb that works a page answers `SiteChanged` naming what it did not find, and presses nothing. The rest is tested in a real browser against an invented site made of those same names, which says nothing of Booking.com's. The calendars need no browser and none of this.

```bsx
<WebDriverBrowser bx:ref="browser" profile="booking_com"/>
<BookingCom browser=$entity:browser verbs=["vendor-threads", "bookings"] watch=["posts"] {PostArrivals{answer:Nobody}}/>
```

## Setup

1. Have a browser and its driver, ie Chromium and `chromedriver`, on the path.
2. Run `inbox.bsx`, below, whose window stays open for as long as it runs. That of a command closes as the command ends.
3. Sign in to Booking.com in that window yourself. The browser keeps the sign in under its profile, `booking_com`, and the adapter neither asks for a password nor sees one.

Until the names are read, `inbox.bsx` cannot tell that page from any other and loads its own in that window again and again.

Once they are, a sign in that lapsed, a CAPTCHA or a security check stops every verb with `NeedsUser` and leaves the page as it is, for the host to see to. The site must be shown in English, which its words are read in.

`site` names another address of the extranet's where the host uses one. `wait` is how long a page may take, and `every` how often the inbox is loaded again.

### Watching

`watch=["posts"]` keeps the inbox open in a tab and tells of what comes as it comes, loading the page again every ten minutes. While the browser is closed nothing arrives, and what came meanwhile is read when it next opens.

**A thread that is opened is taken to be marked read** by the site itself, for the host too, and the adapter opens each thread something new came in.

One thread that will not read, twice over, is parked for `changes/failed` to show, and stops no other. Where none of those written in reads, nothing is passed over and all are tried again.

### Calendars

Booking.com is reported to export a room's calendar as a file and to import others, under `Rates & Availability`, `Sync calendars`. [`<IcsFeed/>`](https://github.com/mrchantey/beet_adapters/tree/main/crates/core) reads the one and `<ServeBusyFeed/>` serves the other, as `calendar.bsx` does. Its own help was closed to whoever read for this, so what follows is told by others and unconfirmed:

- An imported calendar is read [every few hours](https://rentalbeam.com/blog/how-to-sync-booking-com-calendar), on no schedule it publishes, so a night sold elsewhere is open to a second booking until then.
- It is offered to a property of [20 room types or fewer, one unit of each](https://keystay.app/blog/booking-com-ical-link-sync-calendar), and not to one joined through a channel manager or other software of its own. That is unconfirmed by whoever wrote it, and [another](https://rentalbeam.com/blog/how-to-sync-booking-com-calendar) says it is for properties let as holiday homes are.
- What is exported holds the nights that are booked, and those closed where that is asked for.

## Its own verbs

- `booking_com/thread-for/<booking>` answers the thread a booking's guest writes in, to be read or written to by `vendor-threads/`.

## Terms worth knowing

- **[Booking.com's terms for its customers](https://www.booking.com/content/terms.html) bar automated access** without its permission. In what was read of [those for a property](https://admin.booking.com/hotelreg/terms-and-conditions.html), some two thirds, no clause names it, and harming how the extranet works is barred, tampering with it and reverse engineering among that. Whatever it costs falls on the account used, so use one you do not depend on, or the calendars alone.
- Its API is for [approved partners](https://connect.booking.com/) and closed to a single property, which is why this works its pages.
- A message the site would not send answers `Forbidden`, and one it altered is sent as Booking.com has it, with a warning in the log. Where less than half of what shows is of what was sent, or the site was refusing something before it, that answers `OutcomeUnknown`.

## What it lacks

None of what follows was looked for on the site, so some of it may be there.

- `bookings/cancel`: what a cancellation costs a host is not read, so it is made on the site by whoever reads what it says.
- `bookings/reschedule`: whether a guest must agree to it first is not read either.
- `vendor-threads/{open,edit,delete,actors,show-typing}`, a reply quoting a message, and sending a file.
- `stays/`: prices and open nights are on pages the adapter does not work.

## What it does not promise

- A message is sent once, and one that does not then show in the thread answers `OutcomeUnknown`: look in the thread before sending it again. The same goes for an answer to a request.
- It works in a tab of Booking.com's that is open where there is one. One whose message box holds a text, or any box the cursor is in, is left to whoever is writing, and another opened beside it. Nothing is sent where the thread's box already holds a text.
- Where the site gives a message no id, two alike said by one person in the same minute are taken for one, and the second of two so sent answers `OutcomeUnknown`. A message that leaves its thread's row in the inbox as it was is not noticed until another follows.
- Whose thread or booking a page is, is told by its address alone, looked at as it is read and before each press. A site whose address and content change at different moments could be read wrongly in between.
- A tab in a text is typed as a space, since it would leave the box.
- The end of a thread is taken for its beginning where nothing older shows for as long as `wait`.
- A picture is asked for beside the browser, without the sign in, from the site's own address or a host `names.rs` lists.
- `bookings/list` reads every reservation there is to find those of the days asked for, so it takes as long as there are pages.
- A booking's `total` is what the guest pays as the site shows it, and is left out where that names no currency by its three letters.
- One browser signed in as one host. A second account is a scene of its own. Whether an account of several properties shows them all at one address is not read.

## Where it runs

Wherever the browser does: on native, through its driver.

## Examples

- [`hosting.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/booking_com/examples/hosting.bsx), guests and bookings as commands
- [`inbox.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/booking_com/examples/inbox.bsx), what guests write kept as threads here
- [`calendar.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/booking_com/examples/calendar.bsx), the nights taken, read and served

```sh
just cli --entry=crates/booking_com/examples/hosting.bsx vendor-threads/list
```
