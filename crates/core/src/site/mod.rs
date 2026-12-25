//! A product with no open API, worked through the user's own signed-in browser
//! and answering the same contracts as any other.
//!
//! ```bsx
//! <WebDriverBrowser bx:ref="browser" profile="airbnb"/>
//! <Router>
//! 	<Airbnb browser=$entity:browser verbs=["vendor-threads", "bookings"] watch=["posts"] {PostArrivals{answer:Nobody}}/>
//! </Router>
//! ```
//!
//! - **One tag for each site**, its [`ProductSource`] a
//!   [`Browser`](ProductSource::Browser). Whoever works the site waits for
//!   [`SitePages::with_page`] in turn, and no two products share a tab.
//! - **The provider is the contract's own trait** over [`SitePages`]. Every
//!   method opens its page by url where the site has one, since a url outlives a
//!   menu.
//! - **The site's names live in one file**, each a [`SiteName`]: a stable
//!   attribute first and a role and name second, since names change with the
//!   site's language. [`SitePages::find`] answers one that finds nothing, or
//!   several things, with an error naming it, never a guess at a button.
//! - **A text is sent once**: typed, sent, then waited for in the thread,
//!   answering what appeared, since a site may block or alter it. One that never
//!   appears is [`OutcomeUnknown`](ApiFailureKind::OutcomeUnknown) and is never
//!   sent again by itself.
//! - **A sign-in, a CAPTCHA or a security check stops it** and asks the user,
//!   each a [`gate`](SitePages::with_gate). It types no password.
//! - **It never knows which browser it has**, so it names no driver, extension,
//!   socket or machine, and assumes no process, file or port of its own.
//! - **It never reads a site's private endpoints** with the site's cookies,
//!   which would act as an app the user never signed in.
mod letting;
mod site_name;
mod site_pages;
mod site_rows;
mod site_tab;

pub use letting::*;
pub use site_name::*;
pub use site_pages::*;
pub use site_rows::*;
