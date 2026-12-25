//! A letting site's own pages for a host, ie `airbnb`'s: guests written to by
//! [`VendorThreads`](crate::contracts::VendorThreads), stays read and requests
//! answered by [`Bookings`](crate::contracts::Bookings).
//!
//! Letting sites differ in their names and hardly in what a host does there, so
//! an adapter of one is its tag and its [`LettingPages`], and what works them is
//! here:
//!
//! - **Vendor threads**: a thread is one guest's, its posts told by the id the
//!   site shows or a digest of what was said. A thread opened is taken for one
//!   read, there as here.
//! - **Nothing is typed or pressed** on a page whose address is not the thread's
//!   or the booking's own, nor taken from a user writing in it.
//! - **`watch=["posts"]`** watches the inbox, opening whichever thread of it
//!   changed. While the browser is closed nothing arrives, and on opening it
//!   reads what came since.
//! - **Bookings** are listed and read. A request is accepted or declined, and
//!   nothing else is changed: a cancellation may cost the host a penalty, which
//!   no contract explains.
//! - **Calendars** are an [`IcsFeed`](crate::contracts::IcsFeed) and a
//!   [`ServeBusyFeed`](crate::contracts::ServeBusyFeed) beside the site's tag.
mod letting_bookings;
mod letting_pages;
mod letting_posts;
mod letting_site;
mod letting_threads;

pub use letting_pages::*;
pub use letting_site::*;
