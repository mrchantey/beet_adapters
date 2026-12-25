//! [`ChangeServer`], every feed beneath it kept running.
use super::watched::*;
use crate::prelude::*;
use beet::exports::bevy::tasks::Task;
use beet::exports::futures_lite::future;
use beet::prelude::*;

/// Polls every feed beneath it, holds every socket and dispatches to its
/// router, a [`RunningSet`] facet `changes`. As it starts, a window onto a
/// vendor's thread left open when it last stopped is opened again.
///
/// What fails is asked again after a longer pause each time, up to a quarter of
/// an hour. A vendor that says asking again cannot help, ie of a plan that ran
/// out, is asked no more ([`WatchEnded`]): `changes/state` says why, and once
/// `changes/poll` of the same runtime is answered it goes on.
///
/// ```bsx
/// <ChangeServer {CallOnReady}>
/// 	<XeroAccount bx:ref="books" name="books" client_id="YOUR_CLIENT_ID" secret="BOOKS_XERO"/>
/// 	<FsStore path="target/books" {(JsonTableStore, PackageTableStore)}/>
/// 	<Router>
/// 		<ChangeRoutes/>
/// 		<Xero account=$entity:books watch=["invoices"]/>
/// 		<Route path="changes/invoices" {ChaseInvoice}/>
/// 	</Router>
/// </ChangeServer>
/// ```
///
/// A runtime that sleeps asks for `changes/poll` on a schedule instead
/// ([`ChangeRoutes`]).
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component, Default)]
#[component(on_add = hook_ext::component_hook(ChangeServer::add_facet))]
pub struct ChangeServer {
	/// Whether a bare start boots this server, `true` by default; cleared,
	/// only `--server=changes` boots it.
	pub default_boot: bool,
}

impl Default for ChangeServer {
	fn default() -> Self { Self { default_boot: true } }
}

impl ChangeServer {
	/// How often what is beneath it is looked at again, a product landing only
	/// once its account has.
	const LOOKED: Duration = Duration::from_secs(1);
	/// How often each hook's registration is looked at.
	const KEPT: Duration = Duration::from_secs(5 * 60);
	/// How long a socket holds for its next failure to be its first.
	const STEADY: Duration = Duration::from_secs(60);

	fn add_facet(&self) -> impl FnOnce(&mut EntityCommands) + use<> {
		let default_boot = self.default_boot;
		move |entity: &mut EntityCommands| {
			RunningSet::<Request, Response>::add(
				entity,
				"changes",
				move |request: &Request| {
					ServerFilter::selects(
						request.params(),
						"changes",
						default_boot,
					)
				},
				|entity, _request, shutdown| {
					Box::pin(future::or(Self::serve(entity), async move {
						shutdown.wait().await;
						OK
					}))
				},
			);
		}
	}

	/// Run whatever is watched beneath `entity`, for as long as it is there.
	///
	/// Dropping this stops all of it. A change being handled then is sent again
	/// once its claim lapses.
	async fn serve(entity: AsyncEntity) -> Result {
		let mut running = HashMap::<(Entity, usize), Task<()>>::default();
		loop {
			let watched = Watched::beneath(&entity).await?;
			let mut present = HashSet::<(Entity, usize)>::default();
			// once its products have landed, so what was not sent can be
			if !watched.feeds.is_empty() {
				for route in watched.threads {
					let key = (route, 0);
					present.insert(key);
					running.entry(key).or_insert_with(|| {
						let route = entity.world().entity(route);
						async_ext::spawn_local(Self::reopen_windows(route))
					});
				}
			}
			for watched in watched.feeds {
				let key = (watched.entity, watched.feed.identity());
				present.insert(key);
				running.entry(key).or_insert_with(|| {
					async_ext::spawn_local(Self::run_feed(watched))
				});
			}
			for (entity, hook) in watched.hooks {
				let key = (entity, hook.identity());
				present.insert(key);
				running.entry(key).or_insert_with(|| {
					async_ext::spawn_local(Self::run_hook(hook))
				});
			}
			for (entity, socket) in watched.sockets {
				let key = (entity, socket.identity());
				present.insert(key);
				running.entry(key).or_insert_with(|| {
					async_ext::spawn_local(Self::run_socket(socket))
				});
			}
			// one gone, or landed anew, is stopped by dropping its task
			running.retain(|key, _| present.contains(key));
			time_ext::sleep(Self::LOOKED).await;
		}
	}

	/// Open again, once, the windows onto a vendor's threads that were open
	/// when the runtime last stopped.
	async fn reopen_windows(route: AsyncEntity) {
		let mut failures = 0;
		while let Err(err) = VendorWindow::reopen(&route).await {
			warn!("no window onto a vendor's thread was opened again: {err}");
			time_ext::sleep(Self::pause(failures)).await;
			failures += 1;
		}
	}

	/// Poll and send apart, so a slow vendor holds up no handler, nor a slow
	/// handler the next poll.
	async fn run_feed(watched: WatchedFeed) {
		let WatchedFeed { feed, router, .. } = watched;
		let polls = Self::repeat("poll", &feed, || async {
			feed.pass().await?;
			feed.wait().await
		});
		let sends = Self::repeat("send the changes of", &feed, || async {
			feed.dispatch(&router).await?;
			feed.wait_to_send().await
		});
		future::zip(polls, sends).await;
	}

	async fn run_hook(hook: ProductHook) {
		loop {
			match (hook.keep().await, hook.feeds.first()) {
				(Err(err), Some(feed)) if WatchEnded::is(&err) => {
					feed.end("keep the webhook of", &err).await;
					continue;
				}
				(Err(err), _) => {
					warn!("the registration of {hook:?} was not kept: {err}");
				}
				(Ok(()), _) => {}
			}
			time_ext::sleep(Self::KEPT).await;
		}
	}

	async fn run_socket(socket: ProductSocket) {
		let ProductSocket { socket, feed } = socket;
		let mut failures = 0;
		loop {
			// what changed while it was closed
			feed.wake();
			let opened = Timestamp::now().millis();
			if let Err(err) = socket.run(feed.clone()).await {
				if WatchEnded::is(&err) {
					feed.end("hold the socket of", &err).await;
					failures = 0;
					continue;
				}
				warn!("the socket of {feed:?} closed: {err}");
			}
			let held = Timestamp::now().millis() - opened;
			if held > Self::STEADY.as_millis() as i64 {
				failures = 0;
			}
			time_ext::sleep(Self::pause(failures)).await;
			failures += 1;
		}
	}

	/// Do `work` for good, pausing longer at each failure in a row, and at one
	/// that ends it until it is asked for.
	async fn repeat<Fut>(what: &str, feed: &ChangeFeed, work: impl Fn() -> Fut)
	where
		Fut: Future<Output = Result>,
	{
		let mut failures = 0;
		loop {
			match work().await {
				Ok(()) => failures = 0,
				Err(err) if WatchEnded::is(&err) => {
					feed.end(what, &err).await;
					failures = 0;
				}
				Err(err) => {
					warn!("could not {what} {feed:?}: {err}");
					time_ext::sleep(Self::pause(failures)).await;
					failures += 1;
				}
			}
		}
	}

	/// How long to pause after `failures` before this one.
	fn pause(failures: u32) -> Duration {
		let longest = Duration::from_secs(15 * 60);
		Backoff::default()
			.with_max_attempts(u32::MAX)
			.with_min(Duration::from_secs(1))
			.with_max(longest)
			.iter()
			// past the tenth it is the longest anyway
			.nth(failures.min(12) as usize)
			.and_then(|frame| frame.next_attempt)
			.unwrap_or(longest)
	}
}

#[cfg(test)]
mod test {
	use super::super::feed::test::*;
	use super::*;
	use std::sync::Arc;
	use std::sync::atomic::AtomicU32;
	use std::sync::atomic::Ordering;

	/// A feed that lands after the server started is polled and sent.
	#[beet::test]
	async fn runs_what_lands_beneath_it() {
		let mut world = (AsyncPlugin, RouterPlugin).into_world();
		let server = world.spawn_empty().id();
		let router = world.spawn((ChildOf(server), Router::default())).id();
		world.spawn((
			ChildOf(router),
			PathPartial::new("changes/orders"),
			exchange_ext::handler(|_| Response::ok()),
		));
		let tag = world.spawn(ChildOf(router)).id();
		let script = ScriptedFeed::default();
		script.then(&[("a", 1), ("b", 1)], "1");
		let state = world
			.run_async_local_then(move |world| async move {
				let feed = feed(&world.entity(tag), &script, &tables());
				let landing = feed.clone();
				let handled = async {
					world
						.with(move |world: &mut World| {
							world.spawn((ChildOf(tag), landing));
						})
						.await;
					loop {
						let state = feed.state().await?;
						if state.landed == 2 && state.waiting == 0 {
							return state.xok();
						}
						time_ext::sleep_millis(10).await;
					}
				};
				let served = async {
					ChangeServer::serve(world.entity(server)).await?;
					bevybail!("it never ends")
				};
				future::or(handled, served).await.unwrap()
			})
			.await;
		state.parked.xpect_eq(0);
	}

	/// A vendor whose plan ran out is asked once, what had landed being sent
	/// all the same, and asked again once somebody says to and is answered. One
	/// that fails in passing is asked again by itself.
	#[beet::test(timeout_ms = 20_000)]
	async fn asks_no_more_once_ended() {
		let mut world = (AsyncPlugin, RouterPlugin).into_world();
		let router = world.spawn(Router::default()).id();
		world.spawn((
			ChildOf(router),
			PathPartial::new("changes/orders"),
			exchange_ext::handler(|_| Response::ok()),
		));
		let tag = world.spawn(ChildOf(router)).id();
		world
			.run_async_local_then(move |world| async move {
				let script = ScriptedFeed::default();
				let polled = || script.with(|script| script.polled);
				let feed = feed(&world.entity(tag), &script, &tables());
				let watched = WatchedFeed {
					entity: tag,
					feed: feed.clone(),
					router: world.entity(router),
				};
				let checks = async {
					let until = async |is_so: &dyn Fn() -> bool| {
						while !is_so() {
							time_ext::sleep_millis(10).await;
						}
					};
					// 1. ended
					script.with(|script| script.refuses = Some(402));
					until(&|| feed.ended().is_some()).await;
					let asked = polled();
					feed.ended().unwrap().xpect_contains("402");
					feed.land(vec![Change::changed("orders", "a", 1)]).await?;
					while feed.state().await?.waiting > 0 {
						time_ext::sleep_millis(10).await;
					}
					// longer than it pauses after a first failure
					time_ext::sleep(ChangeServer::pause(0) * 2).await;
					polled().xpect_eq(asked);
					// 2. settled, and then failing in passing
					script.with(|script| script.refuses = Some(503));
					feed.resume();
					until(&|| polled() >= asked + 2).await;
					feed.ended().xpect_none();
					OK
				};
				let served = async {
					ChangeServer::run_feed(watched).await;
					bevybail!("it never ends")
				};
				future::or(checks, served).await.unwrap()
			})
			.await;
	}

	/// A socket refused for good is opened once, its feed asked meanwhile.
	#[beet::test(timeout_ms = 20_000)]
	async fn opens_no_more_once_ended() {
		#[derive(Clone, Default)]
		struct Refused(Arc<AtomicU32>);
		impl ProductProvider for Refused {
			fn id(&self) -> &'static str { "shop" }
			fn describe(&self) -> String { "shop (test)".into() }
		}
		impl ChangeSocket for Refused {
			fn resource(&self) -> SmolStr { "orders".into() }
			fn run(&self, _: ChangeFeed) -> Reply {
				self.0.fetch_add(1, Ordering::SeqCst);
				Box::pin(async { Err(WatchEnded("turned off".into()).into()) })
			}
		}
		let (_world, tag) = tag();
		let feed = feed(&tag, &ScriptedFeed::default(), &tables());
		let refused = Refused::default();
		let opened = || refused.0.load(Ordering::SeqCst);
		let socket = ProductSocket {
			socket: Arc::new(refused.clone()),
			feed: feed.clone(),
		};
		let checks = async {
			time_ext::sleep(ChangeServer::pause(0) * 2).await;
			opened().xpect_eq(1);
			feed.ended().unwrap().xpect_contains("turned off");
			feed.resume();
			while opened() < 2 {
				time_ext::sleep_millis(10).await;
			}
		};
		future::or(checks, ChangeServer::run_socket(socket)).await;
		// whoever waited for it is gone
		feed.ended().xpect_none();
	}

	#[beet::test]
	fn pauses_longer_each_time() {
		(ChangeServer::pause(0) < Duration::from_secs(3)).xpect_true();
		ChangeServer::pause(1000).xpect_eq(Duration::from_secs(15 * 60));
	}
}
