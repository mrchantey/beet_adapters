//! [`SitePages`], one site in a browser.
use super::site_name::SiteSighting;
use super::site_tab::*;
use crate::prelude::*;
use beet::prelude::*;
use std::sync::Arc;

/// The tag's browser, and one site in it. Never says which browser.
#[derive(Clone)]
pub struct SitePages {
	browser: AsyncEntity,
	product: &'static str,
	gates: Arc<Vec<SiteGate>>,
	/// What the site shows in place of a page there is none of.
	absent: Option<SiteName>,
	/// Where its user may be writing.
	drafts: Vec<SiteName>,
	timeout: Duration,
	launch: Duration,
}

/// What a site puts in the way until its user has dealt with it.
#[derive(Debug, Clone)]
struct SiteGate {
	name: SiteName,
	reason: &'static str,
}

impl SitePages {
	/// How long a page is waited for unless said, longer than a
	/// [`Page`]'s own, since a site signed in to loads more slowly than it
	/// answers.
	pub const TIMEOUT: Duration = Duration::from_secs(15);

	/// How long a browser is waited for unless said, which lands some time
	/// after its declaration does. Starting one is no part of it.
	pub const LAUNCH: Duration = Duration::from_secs(30);

	const TYPED: PageFunction = PageFunction::new(
		"beet-adapters/typed",
		"function(){ return this.value ?? this.innerText; }",
	);

	/// What the box the cursor is in holds, wherever on the page it is.
	const WRITTEN: PageFunction = PageFunction::new(
		"beet-adapters/written",
		"function(){
		const box = document.activeElement;
		const typed = 'textarea, input:not([type=button], [type=checkbox], '
			+ '[type=radio], [type=submit])';
		if (!box?.isContentEditable && !box?.matches(typed)) return '';
		return box.value ?? box.innerText;
	}",
	);

	/// How long ago a page was loaded, in milliseconds.
	const AGE: PageFunction = PageFunction::new(
		"beet-adapters/page-age",
		"function(){ return performance.now(); }",
	);

	/// What the core asks of any page.
	pub(crate) fn functions() -> impl Iterator<Item = PageFunction> {
		SiteRows::FUNCTIONS.into_iter().chain([
			Self::TYPED,
			Self::WRITTEN,
			Self::AGE,
		])
	}

	/// The site of `product`, in the browser the entity `browser` is.
	pub fn new(browser: AsyncEntity, product: &'static str) -> Self {
		Self {
			browser,
			product,
			gates: default(),
			absent: None,
			drafts: Vec::new(),
			timeout: Self::TIMEOUT,
			launch: Self::LAUNCH,
		}
	}

	/// Stop wherever `name` is on the page, asking the user for `reason`, ie
	/// `a sign in`. It must match only while the site asks, never a form the
	/// page keeps hidden.
	pub fn with_gate(mut self, name: SiteName, reason: &'static str) -> Self {
		Arc::make_mut(&mut self.gates).push(SiteGate { name, reason });
		self
	}

	/// Answer [`NotFound`](ApiFailureKind::NotFound) wherever `name` is on the
	/// page, which a site shows for a thread or a booking there is none of.
	pub fn with_absent(mut self, name: SiteName) -> Self {
		self.absent = Some(name);
		self
	}

	/// Leave a tab alone while `name` in it holds a text, as one is whose cursor
	/// is in any box that does: its user may be in the middle of it, and the
	/// site is worked in another.
	pub fn with_draft(mut self, name: SiteName) -> Self {
		self.drafts.push(name);
		self
	}

	/// Wait this long for a page, or for what is looked for in one.
	pub fn with_timeout(mut self, timeout: Duration) -> Self {
		self.timeout = timeout;
		self
	}

	/// Wait this long for the browser to land.
	pub fn with_launch(mut self, launch: Duration) -> Self {
		self.launch = launch;
		self
	}

	/// The browser's entity.
	pub fn browser(&self) -> &AsyncEntity { &self.browser }

	/// The product the site is, ie `airbnb`.
	pub fn product(&self) -> &'static str { self.product }

	/// Work a tab of this site, found or opened at `url`, nobody else working
	/// the site until `work` ends. One already there is not loaded again, as
	/// [`with_fresh_page`](Self::with_fresh_page) has it.
	///
	/// Calling it within its own `work` waits for itself, for ever. A
	/// [`watch`](Page::watch) begun in one may be answered from it, and holds
	/// nobody up.
	///
	/// # Errors
	/// Errors as `work` does, with [`BrowserError::NeedsUser`] where the site
	/// asks for its user, its page left as it is, with
	/// [`BrowserError::TakenBack`] where the user took the tab back, or with
	/// [`BrowserError::NoTab`] where the browser is closed.
	pub async fn with_page<T, Fut>(
		&self,
		url: impl Into<Url>,
		work: impl FnOnce(Page) -> Fut,
	) -> Result<T>
	where
		Fut: Future<Output = Result<T>>,
	{
		let queue = SiteQueues::of(&self.browser, self.product).await?;
		let _turn = queue.lock_arc().await;
		let page = self.arrive(url.into(), None).await?;
		work(page).await
	}

	/// [`with_page`](Self::with_page), one already there loaded again, for a
	/// `work` wanting what is newest.
	///
	/// # Errors
	/// Errors as [`with_page`](Self::with_page) does.
	pub async fn with_fresh_page<T, Fut>(
		&self,
		url: impl Into<Url>,
		work: impl FnOnce(Page) -> Fut,
	) -> Result<T>
	where
		Fut: Future<Output = Result<T>>,
	{
		self.with_page_since(url, Duration::ZERO, work).await
	}

	/// [`with_page`](Self::with_page), one already there loaded again where it
	/// was longer than `stale` ago.
	///
	/// # Errors
	/// Errors as [`with_page`](Self::with_page) does.
	pub async fn with_page_since<T, Fut>(
		&self,
		url: impl Into<Url>,
		stale: Duration,
		work: impl FnOnce(Page) -> Fut,
	) -> Result<T>
	where
		Fut: Future<Output = Result<T>>,
	{
		let queue = SiteQueues::of(&self.browser, self.product).await?;
		let _turn = queue.lock_arc().await;
		let page = self.arrive(url.into(), Some(stale)).await?;
		work(page).await
	}

	/// The realm to read `page` through: Beet's own where its browser has one,
	/// so a site cannot redefine what it is read by.
	pub fn realm(page: &Page) -> Realm {
		match page.supports(PageAbility::IsolatedRealm) {
			true => Realm::Beet,
			false => Realm::Page,
		}
	}

	/// The site no longer holding what its adapter calls `name`.
	pub fn changed(&self, name: impl Into<SmolStr>) -> BevyError {
		BrowserError::SiteChanged {
			site: self.product.into(),
			name: name.into(),
		}
		.into()
	}

	/// A failure of the site's own kind, `action` being what was asked of it.
	pub fn failure(
		&self,
		action: &str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: self.product.into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}

	/// `err` as whoever asked for `action` is told of it once a button of it
	/// was pressed: [`OutcomeUnknown`](ApiFailureKind::OutcomeUnknown), whatever
	/// stopped the page being read, so nothing sends it again by itself.
	///
	/// A [`BrowserError`] of itself proves nothing was done, so every one that
	/// follows a press goes through here.
	pub fn unknown(&self, action: &str, err: BevyError) -> BevyError {
		self.failure(
			action,
			ApiFailureKind::OutcomeUnknown,
			format!("it was pressed, and then {err}"),
		)
	}

	/// The element of this name, waited for as long as `page` waits.
	///
	/// # Errors
	/// Errors with [`BrowserError::SiteChanged`] naming it where nothing
	/// matches or several things do, never a guess at one, and with
	/// [`BrowserError::NeedsUser`] where the site asks for its user instead.
	pub async fn find(
		&self,
		page: &Page,
		name: &SiteName,
	) -> Result<WebElement> {
		let start = Instant::now();
		loop {
			let is_last = start.elapsed() >= page.timeout();
			let sighting = name.look(page).await?;
			if let SiteSighting::One(element) = sighting {
				return element.xok();
			}
			self.pass_gates(page).await?;
			if is_last {
				return Err(match sighting {
					SiteSighting::Several(count) => {
						self.changed(format!("{name} alone, but {count}"))
					}
					_ => self.changed(name.name),
				});
			}
			time_ext::sleep(poll_ext::DEFAULT_INTERVAL).await;
		}
	}

	/// What is typed in `element`, a box or anything else its user may edit.
	///
	/// # Errors
	/// Errors where the page cannot be asked.
	pub async fn typed(element: &WebElement) -> Result<String> {
		let realm = Self::realm(element.page());
		let typed = element.call(realm, Self::TYPED, default()).await?;
		// what an empty one may hold
		typed.as_str()?.replace(['\u{200b}', '\u{feff}'], "").xok()
	}

	/// Whether somebody is writing on `page`.
	async fn is_drafting(&self, page: &Page) -> Result<bool> {
		for name in &self.drafts {
			if let SiteSighting::One(element) = name.look(page).await?
				&& !Self::typed(&element).await?.trim().is_empty()
			{
				return true.xok();
			}
		}
		let written = page
			.call(Self::realm(page), Self::WRITTEN, default())
			.await?;
		(!written.as_str()?.trim().is_empty()).xok()
	}

	/// Whether `page` was loaded longer than `stale` ago.
	async fn is_stale(page: &Page, stale: Duration) -> Result<bool> {
		let age = page
			.call(Self::realm(page), Self::AGE, default())
			.await?
			.as_f64()?;
		(Duration::from_secs_f64(age.max(0.) / 1_000.) >= stale).xok()
	}

	/// Whether `name` is on `page` now.
	///
	/// # Errors
	/// Errors where the page cannot be asked.
	pub async fn shows(&self, page: &Page, name: &SiteName) -> Result<bool> {
		(!matches!(name.look(page).await?, SiteSighting::Nothing)).xok()
	}

	/// The site's tab at `url`, past every gate, loaded again where it is
	/// already there and was loaded longer than `stale` ago, if ever it is.
	async fn arrive(&self, url: Url, stale: Option<Duration>) -> Result<Page> {
		let browser = self.landed_browser().await?;
		let found = SiteTab::find(&self.browser, self.product, &url).await?;
		// 1. the tab, there already unless it has to be sent
		let mut worked = None;
		if let Some((tab, page, held)) = found {
			let page = page.with_timeout(self.timeout);
			// whatever its user is in the middle of is not lost
			self.pass_user(&page).await?;
			let current = Url::parse(page.current_url().await?)?;
			let is_there = current == url
				|| held.is_some_and(|held| {
					held.asked == url && held.landed == current
				});
			let is_kept = is_there
				&& match stale {
					Some(stale) => !Self::is_stale(&page, stale).await?,
					None => true,
				};
			if is_kept {
				worked = Some((tab, page));
			} else if self.is_drafting(&page).await? {
				// its user's from now on
				tab.with(|mut tab| {
					tab.remove::<SiteTab>();
				})
				.await?;
			} else {
				page.navigate(&url.to_string()).await?;
				worked = Some((tab, page));
			}
		}
		let (tab, page) = match worked {
			Some(worked) => worked,
			None => {
				let id = browser.open(url.clone(), false).await?;
				let (tab, page) = self.landed_tab(id).await?;
				(tab, page.with_timeout(self.timeout))
			}
		};
		// 2. known by where it led
		tab.insert(SiteTab {
			product: self.product,
			asked: url,
			landed: Url::parse(page.current_url().await?)?,
		})
		.await?;
		self.pass_gates(&page).await?;
		page.xok()
	}

	/// Errors where the site asks for its user.
	async fn pass_user(&self, page: &Page) -> Result {
		for gate in self.gates.iter() {
			if !matches!(gate.name.look(page).await?, SiteSighting::Nothing) {
				return Err(BrowserError::NeedsUser {
					site: self.product.into(),
					reason: gate.reason.into(),
				}
				.into());
			}
		}
		OK
	}

	/// Errors where the site asks for its user, or says there is no such page.
	pub(super) async fn pass_gates(&self, page: &Page) -> Result {
		self.pass_user(page).await?;
		match &self.absent {
			Some(absent) if self.shows(page, absent).await? => Err(self
				.failure(
					"find",
					ApiFailureKind::NotFound,
					"the site says there is no such page",
				)),
			_ => OK,
		}
	}

	/// The browser, which lands some time after its declaration does.
	async fn landed_browser(&self) -> Result<Browser> {
		self.landed(self.launch, || {
			self.browser
				.with(|browser| browser.get::<Browser>().cloned())
		})
		.await
	}

	/// The tab `id`, whose entity follows its opening.
	async fn landed_tab(&self, id: TabId) -> Result<(AsyncEntity, Page)> {
		self.landed(self.timeout, || SiteTab::opened(&self.browser, id.clone()))
			.await
	}

	/// What `look` answers once it does, [`BrowserError::NoTab`] where it has
	/// not within `limit`.
	async fn landed<T, Fut>(
		&self,
		limit: Duration,
		look: impl Fn() -> Fut,
	) -> Result<T>
	where
		Fut: Future<Output = Result<Option<T>>>,
	{
		let start = Instant::now();
		loop {
			let is_last = start.elapsed() >= limit;
			if let Some(landed) = look().await? {
				return landed.xok();
			}
			if is_last {
				return Err(BrowserError::NoTab {
					site: self.product.into(),
				}
				.into());
			}
			time_ext::sleep(poll_ext::DEFAULT_INTERVAL).await;
		}
	}
}

impl core::fmt::Debug for SitePages {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		write!(f, "SitePages({})", self.product)
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use beet::exports::async_channel;
	use beet::exports::futures_lite::FutureExt;
	use beet::exports::futures_lite::stream;
	use beet::prelude::webdriver::WebDriverBrowser;
	use std::panic::AssertUnwindSafe;
	use std::sync::Mutex;

	/// The invented pages of a guest house, `localhost` being the country its
	/// front door sends everybody to.
	async fn serve() -> Url {
		let html = |body: &str| {
			let script = "<script>window.loaded = Math.random()</script>";
			Response::ok_body(
				format!("<!DOCTYPE html><body>{body}{script}</body>"),
				MediaType::Html,
			)
		};
		HttpServer::spawn_test(exchange_ext::handler(move |cx| {
			let request = cx.input;
			let host = request.headers.first_raw("host").unwrap_or_default();
			let port = host.rsplit(':').next().unwrap_or_default();
			match request.path_string().trim_matches('/') {
				"door" => Response::from_status(StatusCode::FOUND).with_header(
					"location",
					&format!("http://localhost:{port}/inbox"),
				),
				"inbox" => html(
					"<h1>Inbox</h1><button data-id=send>Senden</button>\
					 <button>Archive</button><button>Archive</button>\
					 <p id=late></p><script>setTimeout(() =>\
					 late.innerHTML = '<b class=slow>Here</b>', 300)</script>",
				),
				"locked" => html("<form id=sign-in><input id=user></form>"),
				_ => html("<h1>Elsewhere</h1>"),
			}
		}))
		.await
		.xmap(Url::coerce)
	}

	/// Run `test` beside an entity holding `browser`.
	async fn run<Fut>(
		browser: impl Bundle,
		test: impl 'static + FnOnce(AsyncEntity) -> Fut,
	) where
		Fut: 'static + Future<Output = Result>,
	{
		let mut app = App::new();
		app.add_plugins((MinimalPlugins, AsyncPlugin));
		app.init();
		let entity = app.world_mut().spawn(browser).id();
		// an assertion that fails is raised here, a task's going unheard
		app.world_mut()
			.run_async_local_then(move |world| {
				AssertUnwindSafe(test(world.entity(entity))).catch_unwind()
			})
			.await
			.unwrap_or_else(|panic| std::panic::resume_unwind(panic))
			.unwrap();
	}

	fn chromium() -> WebDriverBrowser {
		WebDriverBrowser {
			headless: true,
			..default()
		}
	}

	fn send() -> SiteName {
		SiteName::new("send button", [
			Locator::css("[data-test=send]"),
			Locator::css("[data-id=send]"),
		])
	}

	/// What tells one load of a page from the next.
	async fn loaded(page: Page) -> Result<Value> {
		page.evaluate("window.loaded").await
	}

	async fn tabs(browser: &AsyncEntity) -> usize {
		browser
			.with_state::<Query<&Children>, _>(|browser, children| {
				children.get(browser).map(|tabs| tabs.len()).unwrap_or(0)
			})
			.await
			.unwrap()
	}

	#[beet::test(timeout_ms = 60_000)]
	#[ignore = "smoketest"]
	async fn works_one_tab_of_a_site() {
		let base = serve().await;
		run(chromium(), async move |browser| {
			let site = SitePages::new(browser.clone(), "guest-house");
			let door = base.clone().push("door");
			// the browser is waited for, and its tab opened
			let first = site.with_page(&door, loaded).await?;
			let open = tabs(&browser).await;
			// where the front door led is where it is found again, unloaded
			site.with_page(&door, loaded).await?.xpect_eq(first.clone());
			let elsewhere = base.clone().push("elsewhere");
			site.with_page(&elsewhere, async |page| page.current_url().await)
				.await?
				.xpect_eq(elsewhere.to_string());
			site.with_page(&door, loaded).await?.xpect_not_eq(first);
			tabs(&browser).await.xpect_eq(open);
			OK
		})
		.await;
	}

	#[beet::test(timeout_ms = 60_000)]
	#[ignore = "smoketest"]
	async fn finds_by_name() {
		let base = serve().await;
		run(chromium(), async move |browser| {
			let site = SitePages::new(browser, "guest-house");
			let page = site
				.with_page(base.push("inbox"), async |page| page.xok())
				.await?;
			// by its second locator
			let text = site.find(&page, &send()).await?.inner_text().await?;
			text.xpect_eq("Senden");
			// a role goes unanswered in a tab behind another, and is not taken
			// for one that is not there
			let role = Locator::role("button").named("Senden");
			let first = SiteName::new("send button", [
				role.clone(),
				Locator::css("[data-id=send]"),
			]);
			site.find(&page, &first).await?;
			site.find(&page, &SiteName::new("send button", [role]))
				.await
				.unwrap_err()
				.xmap(|err| BrowserError::is_unsupported(&err))
				.xpect_true();
			// waited for
			let late = SiteName::new("late word", [Locator::css(".slow")]);
			site.find(&page, &late).await?;
			// neither what is gone nor one of several is guessed at
			let page = page.with_timeout(Duration::from_millis(200));
			for (name, selector, said) in [
				("menu", "#menu", "nothing matches its menu"),
				(
					"buttons",
					"button",
					"nothing matches its buttons alone, but 3",
				),
			] {
				let name = SiteName::new(name, [Locator::css(selector)]);
				let err = site.find(&page, &name).await.unwrap_err();
				err.downcast_ref::<BrowserError>()
					.unwrap()
					.to_string()
					.xpect_contains("guest-house has changed")
					.xpect_contains(said);
			}
			OK
		})
		.await;
	}

	#[beet::test(timeout_ms = 60_000)]
	#[ignore = "smoketest"]
	async fn stops_for_its_user() {
		let base = serve().await;
		run(chromium(), async move |browser| {
			let site = SitePages::new(browser.clone(), "guest-house")
				.with_gate(
					SiteName::new("sign in", [Locator::css("#sign-in")]),
					"a sign in",
				);
			let needs_user = BrowserError::NeedsUser {
				site: "guest-house".into(),
				reason: "a sign in".into(),
			};
			let asked = async |path: &str| {
				site.with_page(base.clone().push(path), loaded)
					.await
					.map_err(|err| {
						err.downcast_ref::<BrowserError>().unwrap().clone()
					})
			};
			asked("locked")
				.await
				.unwrap_err()
				.xpect_eq(needs_user.clone());
			// what its user has typed is left alone
			let page = browser
				.with_state::<(Query<&Children>, Query<&Page>), _>(
					|browser, (children, pages)| {
						let tabs = children.get(browser).unwrap();
						tabs.iter()
							.rev()
							.find_map(|tab| pages.get(tab).ok())
							.cloned()
							.unwrap()
					},
				)
				.await?;
			page.evaluate("document.querySelector('#user').value = 'mira'")
				.await?;
			asked("inbox").await.unwrap_err().xpect_eq(needs_user);
			page.evaluate("document.querySelector('#user').value")
				.await?
				.xpect_eq(value!("mira"));
			// and once they have signed in, the site is worked again
			page.evaluate("document.querySelector('#sign-in').remove()")
				.await?;
			asked("inbox").await.xpect_ok();
			OK
		})
		.await;
	}

	/// A browser whose user takes a tab back, and which knows of no roles.
	#[derive(Clone)]
	struct LentBrowser {
		opened: Arc<Mutex<Vec<TabId>>>,
		/// Every change, kept until somebody follows them.
		sender: async_channel::Sender<TabChange>,
		changes: async_channel::Receiver<TabChange>,
	}

	impl Default for LentBrowser {
		fn default() -> Self {
			let (sender, changes) = async_channel::unbounded();
			Self {
				opened: default(),
				sender,
				changes,
			}
		}
	}

	impl BrowserProvider for LentBrowser {
		fn box_clone(&self) -> Box<dyn BrowserProvider> {
			Box::new(self.clone())
		}
		fn id(&self) -> SmolStr { "lent".into() }
		fn describe(&self) -> String { "a lent browser".into() }
		fn open(
			&self,
			url: &Url,
			_focus: bool,
		) -> SendBoxedFuture<Result<TabId>> {
			let mut opened = self.opened.lock().unwrap();
			let id = TabId::new(format!("lent-{}", opened.len()));
			opened.push(id.clone());
			let change = TabChange::Opened {
				tab: Tab {
					id: id.clone(),
					url: url.clone(),
					..default()
				},
				page: Page::new(LentPage(url.clone())),
			};
			let sender = self.sender.clone();
			Box::pin(async move {
				sender.send(change).await?;
				id.xok()
			})
		}
		fn close(&self, _tab: &TabId) -> SendBoxedFuture<Result> {
			Box::pin(async { OK })
		}
		fn changes(&self) -> SendBoxedFuture<Result<TabChanges>> {
			let changes: TabChanges =
				Box::pin(self.changes.clone().map(|change| change.xok()));
			Box::pin(async move { changes.xok() })
		}
	}

	/// A page taken back the moment it is asked to look for anything.
	#[derive(Clone)]
	struct LentPage(Url);

	impl PageProvider for LentPage {
		fn box_clone(&self) -> Box<dyn PageProvider> { Box::new(self.clone()) }
		fn id(&self) -> SmolStr { "lent".into() }
		fn describe(&self) -> String { "a lent page".into() }
		fn supports(&self, _ability: PageAbility) -> bool { false }
		fn navigate(&self, _url: &Url) -> SendBoxedFuture<Result> {
			Box::pin(async { OK })
		}
		fn locate(
			&self,
			_locator: Locator,
			_within: Option<NodeRef>,
			_limit: Option<u32>,
		) -> SendBoxedFuture<Result<Vec<NodeRef>>> {
			Box::pin(async { Err(BrowserError::TakenBack.into()) })
		}
		fn call(
			&self,
			_realm: Realm,
			_function: PageFunction,
			_this: Option<NodeRef>,
			_args: Vec<Value>,
		) -> SendBoxedFuture<Result<Value>> {
			let url = self.0.to_string();
			Box::pin(async move { Value::from(url).xok() })
		}
		fn input(&self, _actions: Vec<InputAction>) -> SendBoxedFuture<Result> {
			Box::pin(async { OK })
		}
		fn watch(
			&self,
			_locator: Locator,
		) -> SendBoxedFuture<Result<PageChanges>> {
			let none: PageChanges = Box::pin(stream::empty());
			Box::pin(async move { none.xok() })
		}
	}

	fn error(err: BevyError) -> BrowserError {
		err.downcast_ref::<BrowserError>().unwrap().clone()
	}

	#[beet::test]
	async fn takes_turns() {
		let lent = LentBrowser::default();
		run(Browser::new(lent.clone()), async move |browser| {
			let url = "https://house.example/inbox";
			let site = |product| SitePages::new(browser.clone(), product);
			// two of one product never work it together
			let working = Arc::new(async_lock::Mutex::new(()));
			let alone = |site: SitePages| {
				let working = working.clone();
				async move {
					site.with_page(url, async |_| {
						let alone = working.try_lock();
						time_ext::sleep_millis(10).await;
						alone.is_some().xok()
					})
					.await
				}
			};
			async_ext::try_join_all([
				alone(site("house")),
				alone(site("house")),
			])
			.await?
			.xpect_eq(vec![true, true]);
			lent.opened.lock().unwrap().len().xpect_eq(1);
			// and two products do, neither ending before the other is in
			let both = Arc::new(async_lock::Barrier::new(2));
			let together = |site: SitePages| {
				let both = both.clone();
				async move {
					site.with_page(url, async |_| {
						both.wait().await;
						OK
					})
					.await
				}
			};
			async_ext::try_join_all([
				together(site("house")),
				together(site("barn")),
			])
			.await?;
			lent.opened.lock().unwrap().len().xpect_eq(2);
			OK
		})
		.await;
	}

	#[beet::test]
	async fn says_what_stopped_it() {
		run(Browser::new(LentBrowser::default()), async move |browser| {
			let site = SitePages::new(browser, "house");
			let url = "https://house.example/inbox";
			let page = site.with_page(url, async |page| page.xok()).await?;
			// taken back as it is worked
			site.find(&page, &send())
				.await
				.unwrap_err()
				.xmap(error)
				.xpect_eq(BrowserError::TakenBack);
			// a name of roles alone, in a browser that knows of none
			let role = SiteName::new("send button", [Locator::role("button")]);
			site.find(&page, &role)
				.await
				.unwrap_err()
				.xmap(|err| BrowserError::is_unsupported(&err))
				.xpect_true();
			OK
		})
		.await;
		// no browser
		run((), async move |browser| {
			SitePages::new(browser, "house")
				.with_launch(Duration::from_millis(100))
				.with_page("https://house.example", loaded)
				.await
				.unwrap_err()
				.xmap(error)
				.xpect_eq(BrowserError::NoTab {
					site: "house".into(),
				});
			OK
		})
		.await;
	}

	/// How long a page may take says nothing of a browser still starting.
	#[beet::test]
	async fn waits_for_a_browser_to_start() {
		run((), async move |browser| {
			// far sooner than the browser is there
			let site = SitePages::new(browser.clone(), "house")
				.with_timeout(Duration::from_millis(100));
			let starts = async {
				time_ext::sleep(Duration::from_millis(400)).await;
				browser.insert(Browser::new(LentBrowser::default())).await?;
				OK
			};
			let url = "https://house.example/inbox";
			let work = site.with_page(url, async |page| page.xok());
			beet::exports::futures_lite::future::try_zip(starts, work).await?;
			OK
		})
		.await;
	}
}
