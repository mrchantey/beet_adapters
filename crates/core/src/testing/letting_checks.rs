//! [`LettingChecks`], what every adapter of a letting site is checked for.
use super::*;
use crate::prelude::*;
use beet::exports::futures_lite::future;
use beet::prelude::*;
use std::sync::Arc;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::Ordering;

/// Checks an adapter of a letting site over its [`LettingMock`], in a headless
/// browser whose driver is on the path.
///
/// ```ignore
/// const CHECKS: LettingChecks = LettingChecks {
/// 	pages: AirbnbNames::pages,
/// 	install: |app| {
/// 		app.add_plugins(AirbnbPlugin);
/// 	},
/// 	tag: "Airbnb",
/// };
///
/// #[beet::test(timeout_ms = 120_000)]
/// #[ignore = "smoketest"]
/// async fn vendor_threads_conform() { CHECKS.vendor_threads().await.unwrap(); }
/// ```
#[derive(Debug, Clone, Copy)]
pub struct LettingChecks {
	pub pages: fn() -> LettingPages,
	/// Adds the adapter's plugin.
	pub install: fn(&mut App),
	/// Its tag, taking `browser`, `site`, `wait`, `every`, `verbs` and `watch`.
	pub tag: &'static str,
}

impl LettingChecks {
	const THREAD: &'static str = "t-1";

	/// The suite of [`VendorThreads`].
	pub async fn vendor_threads(self) -> Result {
		self.run(async |scene, mock| {
			let threads = scene.handle::<VendorThreads>().await?;
			let ids = mock.thread_ids(threads.provider().id());
			VendorThreads::run(threads, scene.mock.clone(), ids).await
		})
		.await
	}

	/// The suite of [`Bookings`].
	pub async fn bookings(self) -> Result {
		self.run(async |scene, mock| {
			let bookings = scene.handle::<Bookings>().await?;
			let ids = mock.booking_ids();
			Bookings::run(bookings, scene.mock.clone(), ids).await
		})
		.await
	}

	/// The checks of its feed of posts.
	pub async fn posts(self) -> Result {
		self.run(async |scene, _| {
			let feed = scene.feed("posts").await?;
			ChangeChecks::new(&scene.mock).feed(&feed).await
		})
		.await
	}

	/// The feed waits for what comes, telling each thing said once and in order,
	/// and nothing the host's own side said.
	pub async fn waits(self) -> Result {
		self.run(async |scene, mock| {
			let feed = scene.feed("posts").await?;
			let provider = feed.provider().unwrap();
			let mut cursor = provider.start().await?;
			// 1. a thread that was there, written in as it waits
			let arrives = {
				let mock = mock.clone();
				async move {
					time_ext::sleep(Duration::from_secs(2)).await;
					mock.host_writes("t-4", "Any time from two");
					mock.arrives("t-4", "Is *three* fine?");
					mock.arrives("t-4", "We bring a dog");
					OK
				}
			};
			let start = Instant::now();
			future::try_zip(provider.wait(cursor.clone()), arrives).await?;
			start.elapsed().as_secs().xpect_less_than(20);
			let changes = Self::changes(provider, &mut cursor).await?;
			changes.len().xpect_eq(2);
			changes[0].as_str().xpect_contains("Is *three* fine?");
			changes[1].as_str().xpect_contains("We bring a dog");
			// 2. the same thread again, and nothing twice
			mock.arrives("t-4", "And a cat");
			mock.arrives("t-4", "We bring a dog");
			mock.arrives("t-4", "And a bird");
			let changes = Self::changes(provider, &mut cursor).await?;
			changes[0].as_str().xpect_contains("And a cat");
			changes
				.last()
				.unwrap()
				.as_str()
				.xpect_contains("And a bird");
			Self::changes(provider, &mut cursor).await?.xpect_empty();
			OK
		})
		.await
	}

	/// One thread that will not read stops no other, and every one of them does.
	pub async fn passes_over(self) -> Result {
		self.run(async move |scene, mock| {
			let feed = scene.feed("posts").await?;
			let provider = feed.provider().unwrap();
			let mut cursor = provider.start().await?;
			// 1. more threads written in than are shown at once, one of them
			// slow to show anything
			mock.unsign("t-9");
			mock.blank("t-1");
			mock.arrives("t-1", "One");
			mock.arrives("t-9", "Two");
			mock.arrives("t-4", "Three");
			let changes = Self::changes(provider, &mut cursor).await?;
			changes.len().xpect_eq(3);
			changes[0].as_str().xpect_contains("One");
			changes[1]
				.as_str()
				.xpect_contains("Unread")
				.xnot()
				.xpect_contains("Two");
			changes[2].as_str().xpect_contains("Three");
			// 2. no thread nothing was written in is opened
			let opened = |id: &str| {
				let path = (self.pages)().thread.path.url(&Url::ROOT, id);
				scene
					.mock
					.calls()
					.iter()
					.any(|call| call.path.contains(&path.to_string()))
			};
			opened("t-4").xpect_true();
			opened("t-8").xpect_false();
			opened("t-7").xpect_false();
			// 3. alone, it is the site that changed
			mock.arrives("t-9", "Four");
			let held = cursor.clone();
			provider.poll(cursor.clone()).await.unwrap_err();
			mock.unsign("");
			let changes = Self::changes(provider, &mut cursor).await?;
			cursor.xpect_not_eq(held);
			changes.len().xpect_eq(2);
			changes[0].as_str().xpect_contains("Two");
			changes[1].as_str().xpect_contains("Four");
			OK
		})
		.await
	}

	/// What a guest writes is kept in a thread held as `template` is, the one
	/// an example ships as `templates/VendorThread.bsx`.
	pub async fn keeps(self, template: &'static str) -> Result {
		self.run(async move |scene, mock| {
			let router = scene.scripted_thread(template).await?;
			let poll = || Request::get("changes/poll");
			router.exchange(poll()).await.into_result().await?;
			mock.arrives("t-4", "We are at the gate");
			router.exchange(poll()).await.into_result().await?;
			let feed = scene.feed("posts").await?;
			let state = feed.state().await?;
			state.landed.xpect_eq(1);
			state.waiting.xpect_eq(0);
			state.parked.xpect_eq(0);
			OK
		})
		.await
	}

	/// A text is sent as it was written, or not at all.
	pub async fn sends(self) -> Result {
		self.run(async |scene, mock| {
			let threads = scene.handle::<VendorThreads>().await?;
			let send = |text: &str| {
				threads.send(
					VendorThreadId::from_parts(&[Self::THREAD]).unwrap(),
					vec![text.into()],
					None,
					CallToken::mint(),
				)
			};
			// 1. of several lines, which is one message and no markup
			send("The **blue** door.\n\nRing twice.").await?;
			mock.count(Self::THREAD, "The blue door.\n\nRing twice.")
				.xpect_eq(1);
			// 2. one the site will not send, nor leave behind for the next
			let refused = send("Write to host@example.com").await;
			Self::kind(refused).xpect_eq(Some(ApiFailureKind::Forbidden));
			mock.count(Self::THREAD, "Write to host@example.com")
				.xpect_eq(0);
			// 3. one it altered, which was sent
			send("Call 0400 000 000 on the day")
				.await?
				.len()
				.xpect_eq(1);
			mock.count(Self::THREAD, "Call (hidden) on the day")
				.xpect_eq(1);
			// 4. one with what a box takes for a key and not for a letter
			send("Bring\tthe key\u{200b}s").await?;
			mock.count(Self::THREAD, "Bring the keys").xpect_eq(1);
			// 5. a part of it that went is said to be, though nothing shows it
			mock.send_eagerly(true);
			let unknown = send("First\nSecond\nThird").await;
			Self::kind(unknown).xpect_eq(Some(ApiFailureKind::OutcomeUnknown));
			mock.count(Self::THREAD, "First").xpect_eq(1);
			mock.count(Self::THREAD, "Second").xpect_eq(0);
			// even where the next line begins as the one that went, nothing of
			// the last being left behind
			let unknown = send("Yes\nYes please, at noon").await;
			Self::kind(unknown).xpect_eq(Some(ApiFailureKind::OutcomeUnknown));
			mock.count(Self::THREAD, "Yes").xpect_eq(1);
			mock.send_eagerly(false);
			// 6. one whose page is loaded again
			mock.reload_once_sent();
			send("At noon then").await?;
			mock.count(Self::THREAD, "At noon then").xpect_eq(1);
			// 7. never beside what somebody was writing
			mock.leave_draft("Dear Mira, about the");
			let refused = send("See you soon").await;
			Self::kind(refused).xpect_eq(Some(ApiFailureKind::Conflict));
			mock.count(Self::THREAD, "See you soon").xpect_eq(0);
			// 8. nor to whoever the site shows in their place
			mock.leave_draft("");
			mock.move_thread(Self::THREAD, "t-9");
			let refused = send("See you soon").await.unwrap_err();
			refused.to_string().xpect_contains("address of the page");
			mock.count("t-9", "See you soon").xpect_eq(0);
			OK
		})
		.await
	}

	/// A page that becomes another guest's is neither read, written in nor
	/// answered as the one it was.
	pub async fn drifts(self) -> Result {
		const MOVED: &str = "address of the page";
		self.run(async |scene, mock| {
			let threads = scene.handle::<VendorThreads>().await?;
			let bookings = scene.handle::<Bookings>().await?;
			let thread = VendorThreadId::from_parts(&[Self::THREAD])?;
			let (request, other) =
				(BookingId::parse("HB05")?, BookingId::parse("HB06")?);
			// 1. as its messages come
			mock.drift(MockMoment::Loading, Self::THREAD, "t-9");
			let read = threads.history(thread.clone(), None).await;
			read.unwrap_err().to_string().xpect_contains(MOVED);
			// 2. as it is written in
			mock.drift(MockMoment::Typing, Self::THREAD, "t-9");
			let text = "See you soon";
			threads
				.send(thread, vec![text.into()], None, CallToken::mint())
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains(MOVED);
			mock.count(Self::THREAD, text).xpect_eq(0);
			mock.count("t-9", text).xpect_eq(0);
			// 3. as a booking is read
			mock.drift(MockMoment::Loading, "HB05", "HB06");
			let read = bookings.get(request.clone()).await;
			read.unwrap_err().to_string().xpect_contains(MOVED);
			// 4. between the buttons that answer it
			mock.drift(MockMoment::Answering, "HB05", "HB06");
			let answer = bookings.answer(request, RequestAnswer::Accept).await;
			Self::kind(answer).xpect_eq(Some(ApiFailureKind::OutcomeUnknown));
			let other = bookings.get(other).await?.unwrap();
			matches!(other.status, BookingStatus::Requested { .. })
				.xpect_true();
			OK
		})
		.await
	}

	/// A tab its user is writing in is left to them.
	pub async fn leaves_drafts(self) -> Result {
		let pages = (self.pages)();
		let composer = MockHtml::selector(&pages.thread.composer);
		// the thread's own box, and any other
		for written in [composer, "[data-mock-note]"] {
			self.leaves_draft(written.into()).await?;
		}
		OK
	}

	async fn leaves_draft(self, written: SmolStr) -> Result {
		const DRAFT: &str = "Dear Mira, about the";
		self.run(async move |scene, _| {
			let threads = scene.handle::<VendorThreads>().await?;
			let thread = VendorThreadId::from_parts(&[Self::THREAD])?;
			threads.history(thread.clone(), None).await?;
			// 1. they write in the tab it opened
			let tabs = scene.pages().await?;
			let mut boxes = Vec::new();
			for page in &tabs {
				boxes.extend(page.locate(written.as_str()).await?);
			}
			boxes.len().xpect_eq(1);
			let written = boxes.remove(0);
			written.click().await?;
			written
				.page()
				.provider()
				.input(InputAction::text(DRAFT).collect())
				.await?;
			// 2. all else goes on beside them
			threads.list(None).await?;
			threads
				.send(
					thread,
					vec!["See you soon".into()],
					None,
					CallToken::mint(),
				)
				.await?;
			SitePages::typed(&written).await?.xpect_eq(DRAFT);
			scene.pages().await?.len().xpect_eq(tabs.len() + 1);
			OK
		})
		.await
	}

	/// A request is answered once, whether or not its page then says so, and a
	/// booking leads to its thread.
	pub async fn answers(self) -> Result {
		self.run(async |scene, mock| {
			let bookings = scene.handle::<Bookings>().await?;
			let site = scene.own::<LettingSite>().await?;
			let request = BookingId::parse("HB05")?;
			mock.hide_answers();
			let answer =
				|| bookings.answer(request.clone(), RequestAnswer::Accept);
			answer().await?.status.xpect_eq(BookingStatus::Confirmed);
			Self::kind(answer().await).xpect_eq(Some(ApiFailureKind::Conflict));
			site.thread_for(request)
				.await?
				.unwrap()
				.id
				.xpect_eq(VendorThreadId::from_parts(&["t-4"])?);
			site.thread_for(BookingId::parse("HB99")?)
				.await?
				.xpect_none();
			// wherever it stands, and whatever is not said of it
			for (id, status) in [
				("HB09", BookingStatus::Declined),
				("HB10", BookingStatus::Started),
				("HB11", BookingStatus::Finished),
			] {
				let booking =
					bookings.get(BookingId::parse(id)?).await?.unwrap();
				booking.status.xpect_eq(status);
				booking.total.xpect_none();
			}
			OK
		})
		.await
	}

	/// A sign in stops everything until its user has seen to it.
	pub async fn asks_its_user(self) -> Result {
		self.run(async |scene, mock| {
			let threads = scene.handle::<VendorThreads>().await?;
			mock.sign_out(true);
			let refused = threads.list(None).await.unwrap_err();
			refused
				.downcast_ref::<BrowserError>()
				.is_some_and(|err| {
					matches!(err, BrowserError::NeedsUser { .. })
				})
				.xpect_true();
			let asked = scene.mock.calls().len();
			// the page is left as it is, for whoever is to sign in there
			threads.list(None).await.unwrap_err();
			scene.mock.calls().len().xpect_eq(asked);
			OK
		})
		.await
	}

	/// A runtime of changes asked for its help says what it takes and opens
	/// nothing. A verb that needs a page opens one, as does the runtime once it
	/// is started.
	///
	/// It wants no driver, its browser only counting what it is asked to open.
	pub async fn help_opens_nothing(self) -> Result {
		let mock = LettingMock::new((self.pages)(), self.install);
		let tag = self.tag;
		// in a store, as the examples have it
		let scene = format!(
			"<ChangeServer><Entity bx:ref=\"browser\" {{Name(\"browser\")}}/>\
			 <Entity><Router {{HelpHandler}}>\
			 <{tag} browser=$entity:browser site=\"https://house.example\" \
			 wait=\"1s\" every=\"0s\" verbs=[\"vendor-threads\"] \
			 watch=[\"posts\"]/>\
			 </Router></Entity></ChangeServer>"
		);
		mock.transport()
			.run(&scene, |scene| Self::counts_opened(scene))
			.await
	}

	async fn counts_opened(scene: MockScene) -> Result {
		// what the site's verbs and feed are made of has landed
		scene.handle::<VendorThreads>().await?;
		scene.feed("posts").await?;
		let browser = CountedBrowser::default();
		let opened = browser.0.clone();
		let opened = || opened.load(Ordering::SeqCst);
		let (server, router) = scene
			.world()
			.with(move |world: &mut World| -> Result<_> {
				let named = world
					.query::<(Entity, &Name)>()
					.iter(world)
					.find(|(_, name)| name.as_str() == "browser")
					.map(|(entity, _)| entity)
					.ok_or_else(|| bevyhow!("the scene has no browser"))?;
				world.entity_mut(named).insert(Browser::new(browser));
				let server = world
					.query_filtered::<Entity, With<ChangeServer>>()
					.single(world)?;
				let router = world
					.query_filtered::<Entity, With<Router>>()
					.single(world)?;
				(server, router).xok()
			})
			.await?;
		let (server, router) =
			(scene.world().entity(server), scene.world().entity(router));
		let start = |args: &str| {
			CallOnReady::call(server.clone(), Request::from_cli_str(args))
		};
		// 1. its help, which ends
		start("--help").await?;
		while scene.exits().await.is_empty() {
			time_ext::sleep_millis(1).await;
		}
		scene.exits().await.xpect_eq(vec![AppExit::Success]);
		opened().xpect_eq(0);
		router
			.exchange_str(Request::from_cli_str("--help"))
			.await
			.xpect_contains("vendor-threads/list");
		opened().xpect_eq(0);
		// 2. a verb
		router
			.exchange(Request::get("vendor-threads/list"))
			.await
			.status()
			.is_ok()
			.xpect_false();
		let by_verb = opened();
		by_verb.xpect_greater_than(0);
		// 3. the runtime itself, which goes on until it is stopped
		let watches = async {
			while opened() == by_verb {
				time_ext::sleep_millis(10).await;
			}
			OK
		};
		future::or(watches, start("")).await
	}

	// ---- what the checks are made of ----

	/// What comes past `cursor`, as text.
	async fn changes(
		feed: &dyn ChangeFeedProvider,
		cursor: &mut ChangeCursor,
	) -> Result<Vec<String>> {
		match feed.poll(cursor.clone()).await? {
			ChangePoll::Changes {
				changes,
				cursor: next,
				..
			} => {
				*cursor = next;
				changes
					.iter()
					.map(|change| format!("{change:?}"))
					.collect::<Vec<_>>()
					.xok()
			}
			ChangePoll::Expired => bevybail!("the cursor is no longer good"),
		}
	}

	fn kind<T>(answer: Result<T>) -> Option<ApiFailureKind> {
		answer
			.err()?
			.downcast_ref::<ApiError>()
			.map(|err| err.failure.kind)
	}

	/// Run `test` over a scene of the adapter's one tag.
	async fn run<Fut>(
		self,
		test: impl 'static + FnOnce(MockScene, LettingMock) -> Fut,
	) -> Result
	where
		Fut: 'static + Future<Output = Result>,
	{
		let mock = LettingMock::new((self.pages)(), self.install);
		let transport = mock.transport();
		let site = mock.serve(&transport).await;
		let tag = self.tag;
		let scene = format!(
			"<Router><ChangeRoutes/><WebDriverBrowser bx:ref=\"browser\" headless=true/>\
			 <{tag} browser=$entity:browser site=\"{site}\" wait=\"3s\" \
			 every=\"0s\" verbs=[\"vendor-threads\", \"bookings\"] \
			 watch=[\"posts\"] {{PostArrivals{{answer:Nobody}}}}/>\
			 <Route path=\"changes/posts/:product/:account/:thread\" \
			 {{(VendorThreadRoute, MountThreadStore{{\
			 path:\"threads/{{product}}/{{account}}/{{thread}}\"}}, \
			 HoldThread{{source:Document(\"templates/VendorThread.bsx\")}}\
			 )}}/></Router>"
		);
		transport.run(&scene, move |scene| test(scene, mock)).await
	}
}

/// A browser that counts the tabs it is asked for and opens none.
#[derive(Debug, Default, Clone)]
struct CountedBrowser(Arc<AtomicU32>);

impl BrowserProvider for CountedBrowser {
	fn box_clone(&self) -> Box<dyn BrowserProvider> { Box::new(self.clone()) }
	fn id(&self) -> SmolStr { "counted".into() }
	fn describe(&self) -> String { "a browser that opens nothing".into() }
	fn open(&self, url: &Url, _focus: bool) -> SendBoxedFuture<Result<TabId>> {
		self.0.fetch_add(1, Ordering::SeqCst);
		let url = url.clone();
		Box::pin(async move { bevybail!("nothing is opened, {url} included") })
	}
	fn close(&self, _tab: &TabId) -> SendBoxedFuture<Result> {
		Box::pin(async { OK })
	}
	fn changes(&self) -> SendBoxedFuture<Result<TabChanges>> {
		let none: TabChanges =
			Box::pin(beet::exports::futures_lite::stream::pending());
		Box::pin(async move { none.xok() })
	}
}
