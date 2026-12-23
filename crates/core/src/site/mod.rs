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
//!   [`Browser`](ProductSource::Browser), so no two adapters queue against one
//!   tab.
//! - **The provider is the contract's own trait** over [`SitePages`]. Every
//!   method opens its page by url where the site has one, since a url outlives a
//!   menu.
//! - **The site's names live in one file**, a stable attribute first and a role
//!   and name second, since names change with the site's language. One that
//!   finds nothing is an error naming it, never a guess at another button.
//! - **A text is sent once**: typed, sent, then waited for in the thread,
//!   answering what appeared, since a site may block or alter it. One that never
//!   appears is [`OutcomeUnknown`](ApiFailureKind::OutcomeUnknown) and is never
//!   sent again by itself.
//! - **A sign-in, a CAPTCHA or a security check stops it** and asks the user. It
//!   types no password.
//! - **It never knows which browser it has**, so it names no driver, extension,
//!   socket or machine, and assumes no process, file or port of its own.
//! - **It never reads a site's private endpoints** with the site's cookies,
//!   which would act as an app the user never signed in.
use beet::prelude::*;

/// The tag's browser, and one site in it. Never says which browser.
#[derive(Clone)]
pub struct SitePages {
	browser: AsyncEntity,
	product: &'static str,
}

impl SitePages {
	/// The site of `product`, in the browser the entity `browser` is.
	pub fn new(browser: AsyncEntity, product: &'static str) -> Self {
		Self { browser, product }
	}

	/// The browser's entity.
	pub fn browser(&self) -> &AsyncEntity { &self.browser }

	/// The product the site is, ie `airbnb`.
	pub fn product(&self) -> &'static str { self.product }
}

impl core::fmt::Debug for SitePages {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		write!(f, "SitePages({})", self.product)
	}
}
