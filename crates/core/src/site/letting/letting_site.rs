//! [`LettingSite`], one letting site as its host works it.
use super::letting_bookings::*;
use super::letting_posts::*;
use super::letting_threads::*;
use super::*;
use crate::prelude::*;
use beet::prelude::*;
use std::sync::Arc;

/// A letting site as its host works it, which its tag lands: its threads, its
/// bookings, and what arrives in its inbox.
#[derive(Clone, Component)]
pub struct LettingSite {
	pub(super) site: SitePages,
	pub(super) pages: Arc<LettingPages>,
	pub(super) home: Url,
	/// What reads a picture from each host it may be at, handed no credential.
	pub(super) files: Vec<(Url, ApiClient)>,
	/// As the tag's `every`.
	pub(super) every: Duration,
	/// What its posts are addressed by.
	pub(super) account: SmolStr,
}

impl LettingSite {
	/// How often the inbox is loaded again unless its tag says, what arrives in
	/// between being watched for.
	pub const EVERY: Duration = Duration::from_secs(10 * 60);

	/// What it asks of a page.
	pub(crate) fn functions() -> impl Iterator<Item = PageFunction> {
		LettingThreads::FUNCTIONS.into_iter()
	}

	/// The site whose pages are `pages`, at `home` where that is not its own
	/// first address, ie a country's.
	///
	/// # Errors
	/// Errors where `home` is no address, or the product is worked through no
	/// browser.
	pub fn new(
		mount: &ProductMount,
		pages: LettingPages,
		home: Option<&str>,
	) -> Result<Self> {
		let home = Url::parse_absolute(home.unwrap_or(pages.home))?;
		let site = pages
			.gates
			.iter()
			.cloned()
			.fold(mount.site()?, |site, (name, reason)| {
				site.with_gate(name, reason)
			})
			.with_absent(pages.absent.clone())
			.with_draft(pages.thread.composer.clone());
		let hosts = pages.thread.file_hosts.iter();
		let files = hosts
			.map(|host| Url::coerce(format!("https://{host}")))
			.chain([home.clone()])
			.map(|host| {
				(host.clone(), mount.open_api(host, StatusReader)?).xok()
			})
			.collect::<Result<Vec<_>>>()?;
		Self {
			files,
			account: mount.account_name(),
			every: Self::EVERY,
			pages: Arc::new(pages),
			site,
			home,
		}
		.xok()
	}

	/// Load the inbox again this often, [`EVERY`](Self::EVERY) for none.
	pub fn with_every(mut self, every: Option<Duration>) -> Self {
		self.every = every.unwrap_or(Self::EVERY);
		self
	}

	/// Wait this long for a page, [`SitePages::TIMEOUT`] for none.
	pub fn with_wait(mut self, wait: Option<Duration>) -> Self {
		self.site = self.site.with_timeout(wait.unwrap_or(SitePages::TIMEOUT));
		self
	}

	/// Offer everything it answers, `thread_for` being its product's own verb of
	/// [`LettingThreadFor`], ie `airbnb/thread-for/:booking`.
	///
	/// # Errors
	/// Errors as [`ProductMount::contract`] does.
	pub fn land(
		self,
		mount: &mut ProductMount,
		thread_for: &'static str,
	) -> Result {
		mount.contract(VendorThreads::new(LettingThreads(self.clone())))?;
		mount.contract(Bookings::new(LettingBookings(self.clone())))?;
		mount.feed(LettingPosts(self.clone()));
		mount.verb(Verb::read::<LettingThreadFor>(thread_for));
		mount.own(self);
		OK
	}

	/// The thread its guest writes in, `None` where there is no such booking.
	///
	/// # Errors
	/// Errors with [`BrowserError::SiteChanged`] where the booking has no link to
	/// its thread.
	pub async fn thread_for(
		&self,
		booking: BookingId,
	) -> Result<Option<VendorThread>> {
		let Some((_, row)) = self.reservation(&booking).await? else {
			return None.xok();
		};
		let id = row
			.get("thread")
			.and_then(|link| self.pages.thread.path.id_in(link))
			.ok_or_else(|| {
				self.site.changed("link from a booking to its thread")
			})?;
		VendorThread {
			id: VendorThreadId::from_parts(&[&id])?,
			name: row.get("guest").map(SmolStr::new),
			kind: VendorThreadKind::Direct,
		}
		.xsome()
		.xok()
	}

	/// Errors where `page` is not the one of `id` at `path`, a site that moved
	/// it being free to show another's in its place.
	pub(super) async fn check_address(
		&self,
		page: &Page,
		path: &SitePath,
		id: &str,
	) -> Result {
		let current = page.current_url().await?;
		match path.id_in(&current).is_some_and(|held| held == id) {
			true => OK,
			false => Err(self
				.site
				.changed("address of the page, it having led elsewhere")),
		}
	}

	/// The rows of the inbox past the thread `after`, the newest for none, each
	/// by the site's id for its thread. A page loaded longer than `stale` ago is
	/// loaded again.
	pub(super) async fn inbox(
		&self,
		after: Option<&str>,
		stale: Duration,
	) -> Result<Vec<(SmolStr, SiteRow)>> {
		let page = &self.pages.inbox;
		let list = SiteList {
			rows: page.threads.clone(),
			keys: Self::keys(&self.pages.thread.path),
			none: page.none.clone().xsome(),
			more: page.more.clone(),
			from_end: false,
		};
		let url = page.path.url(&self.home, "");
		let work =
			async |page: Page| self.site.rows_past(&page, &list, after).await;
		let rows = match after {
			Some(_) => self.site.with_page(url, work).await?,
			None => self.site.with_page_since(url, stale, work).await?,
		};
		self.identified(rows, &self.pages.thread.path, &page.threads)
	}

	/// What tells each row of a list by where it leads.
	pub(super) fn keys(
		path: &SitePath,
	) -> Arc<dyn Fn(&[SiteRow]) -> Vec<SmolStr> + Send + Sync> {
		let path = path.clone();
		Arc::new(move |rows| {
			rows.iter()
				.map(|row| path.id_in(row.text("link")).unwrap_or_default())
				.collect()
		})
	}

	/// Each of `rows` by the id its link to a page at `path` holds.
	pub(super) fn identified(
		&self,
		rows: Vec<SiteRow>,
		path: &SitePath,
		names: &SiteRows,
	) -> Result<Vec<(SmolStr, SiteRow)>> {
		rows.into_iter()
			.map(|row| match path.id_in(row.text("link")) {
				Some(id) => (id, row).xok(),
				None => Err(self
					.site
					.changed(format!("link of each {}", names.name))),
			})
			.collect()
	}

	pub(super) fn describe(&self) -> String {
		format!("{} through a browser", self.site.product())
	}
}

/// The thread of a booking's guest, or nothing where there is no such booking.
#[action(route)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn LettingThreadFor(
	/// The booking's id, as `bookings/list` has it.
	#[param]
	booking: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let thread = ProductMount::own_of::<LettingSite>(&cx.caller)
		.await?
		.thread_for(BookingId::parse(&booking)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &thread)
}
