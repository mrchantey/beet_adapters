//! A vendor's thread as a window onto ours: how what is said there enters it,
//! and when the window opens and leaves.
use super::sent::VendorThreadOutbox;
use crate::prelude::*;
use beet::exports::async_channel;
use beet::prelude::*;

/// Takes each arrival into the thread its route mounts and holds, answering
/// `202` once the posts are stored. Refuses a request that is no arrival.
///
/// Spread on a route naming the thread, beside its mount and its hold, in a
/// package keeping its folder `threads` in a store of its own:
///
/// ```bsx
/// <DocFolder path="threads" store=$entity:tables partition="Child"/>
/// <Route path="changes/posts/:product/:account/:thread" {(
/// 	VendorThreadRoute,
/// 	MountThreadStore{path:"threads/{product}/{account}/{thread}"},
/// 	HoldThread{source:Document("templates/VendorThread.bsx")},
/// )}/>
/// ```
#[action(no_default)]
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn VendorThreadRoute(
	/// How long a window stays after the newest post, no turn being open,
	/// thirty minutes by default.
	#[field]
	idle: Duration,
	cx: ActionContext<Request>,
) -> Result<Response> {
	let Some(arrival) = PostArrival::of(&cx.input).cloned() else {
		return Err(HttpError::new(
			StatusCode::BAD_REQUEST,
			"`VendorThreadRoute` is only for what is posted at a vendor, which \
			 a product with `watch=[\"posts\"]` sends it",
		)
		.into());
	};
	let route = cx.caller.clone();
	let address = arrival.address();
	// arriving, sending and leaving take turns
	let _turn = VendorThreadLocks::lock(route.world(), &address).await;
	match &arrival.event {
		PostEvent::Posted(post) => {
			let entry = cx
				.input
				.extensions
				.get::<EntryPosts>()
				.cloned()
				.unwrap_or_else(|| post.entry(&address, Vec::new()));
			if !entry.posts.is_empty() {
				VendorWindow::take_in(&route, &arrival, entry, idle).await?;
			}
		}
		PostEvent::Edited(post) => {
			VendorWindow::revise(&route, &address, &post.id, Some(&post.text))
				.await?
		}
		PostEvent::Deleted { post, .. } => {
			VendorWindow::revise(&route, &address, post, None).await?
		}
	}
	Response::from_status(StatusCode::ACCEPTED).xok()
}

impl Default for VendorThreadRoute {
	fn default() -> Self {
		Self {
			idle: Duration::from_secs(30 * 60),
		}
	}
}

/// A vendor's thread as a window onto ours, spawned beneath its route, as
/// Beet's [`PageWindow`] is a page's.
#[derive(Debug, Clone, PartialEq, Component)]
#[require(Thread)]
pub struct VendorWindow {
	pub address: VendorThreadAddress,
}

impl VendorWindow {
	/// The vendor's thread that the window holding `post` is onto, `None`
	/// where the post is in no thread a vendor holds.
	pub async fn holding(
		world: &AsyncWorld,
		post: PostId,
	) -> Option<VendorThreadAddress> {
		world
			.with(move |world: &mut World| {
				world
					.with_state::<Query<(&Thread, &ThreadRecords, Option<&VendorWindow>)>, _>(
						|windows| {
							// a call reaches the thread's other windows a frame later,
							// so the thread is found first, then its vendor's window
							let thread = windows
								.iter()
								.find(|(_, records, _)| {
									records.post(post).is_some()
								})
								.map(|(thread, ..)| thread.id())?;
							windows
								.iter()
								.filter(|(other, ..)| other.id() == thread)
								.find_map(|(_, _, window)| window)
								.map(|window| window.address.clone())
						},
					)
			})
			.await
	}

	/// Open again each window left open when the runtime last stopped, so the
	/// agent answers where a person is owed one and what was not sent is.
	///
	/// Asked of a [`VendorThreadRoute`] once its products have landed, and
	/// never by a command that only shares its scene.
	pub async fn reopen(route: &AsyncEntity) -> Result {
		let links = VendorThreadLink::tables(route)
			.await?
			.table::<VendorThreadLink>()
			.get_all()
			.await?;
		for link in links.into_iter().filter(|link| link.open) {
			Self::reopen_link(route, &link).await;
		}
		OK
	}

	/// Open `link`'s window where `route` serves it and none is open, one
	/// that fails stopping no other.
	async fn reopen_link(route: &AsyncEntity, link: &VendorThreadLink) {
		let address = &link.address;
		if Self::request_of(route, address).await.is_err() {
			return;
		}
		let _turn = VendorThreadLocks::lock(route.world(), address).await;
		if Self::find(route.world(), address).await.is_some() {
			return;
		}
		let started = async {
			let idle = route.get_cloned::<VendorThreadRoute>().await?.idle;
			Self::start(route, address, None, idle).await
		}
		.await;
		// what was said there and not sent stays so
		if let Err(err) = started {
			let id = link.thread.to_string();
			address.park(route.world(), "unopened", id, err).await;
		}
	}

	/// Post what was sent by `vendor-threads/send` in the thread here too,
	/// where there is one, by the account and as already sent.
	pub(super) async fn post_sent(
		caller: &AsyncEntity,
		threads: &VendorThreads,
		thread: VendorThreadId,
		posts: Vec<IntoPost>,
		sent: &[VendorPostId],
		reply_to: Option<VendorPostId>,
	) -> Result {
		let Some(first) = sent.first() else {
			return OK;
		};
		let Some(account) = VendorThreadAddress::account_of(caller).await
		else {
			return OK;
		};
		let address = VendorThreadAddress {
			product: threads.provider().id().into(),
			account,
			thread,
		};
		let Some(route) = Self::route_of(caller.world(), &address).await else {
			return OK;
		};
		let me = threads.me().await?;
		let _turn = VendorThreadLocks::lock(caller.world(), &address).await;
		let Some(window) = OpenWindow::find(&route, &address).await? else {
			return OK;
		};
		let origin = address.origin(first);
		let entry = EntryPosts {
			author: me,
			posts,
			origin: Some(origin.clone()),
			reply_to: reply_to.map(|post| address.origin(&post)),
		};
		let posted = async {
			entry.apply(&window.window).await?;
			let posts = Self::read_back_to(&window.window, &origin).await?;
			let Some(post) = posts.first() else {
				bevybail!("`{origin}` was not posted");
			};
			let post = SentPost::path_of(&window.window, post.id()).await?;
			SentPost::record(&route, &address, post, sent).await
		}
		.await;
		window.close().await?;
		posted
	}

	/// Post `entry` in the thread, its window opened where none is.
	async fn take_in(
		route: &AsyncEntity,
		arrival: &PostArrival,
		entry: EntryPosts,
		idle: Duration,
	) -> Result {
		let address = arrival.address();
		let window = match Self::find(route.world(), &address).await {
			Some(window) => window,
			None => {
				let spawned_by = Self::spawned_by(route, arrival).await?;
				Self::start(route, &address, spawned_by, idle).await?
			}
		};
		entry.apply(&window).await?;
		ThreadStore::flush(&window).await
	}

	/// Make an edit, or for no `text` a deletion, of a post the thread holds,
	/// by its author. One of a post it never held is dropped.
	async fn revise(
		route: &AsyncEntity,
		address: &VendorThreadAddress,
		post: &VendorPostId,
		text: Option<&str>,
	) -> Result {
		let Some(window) = OpenWindow::find(route, address).await? else {
			return OK;
		};
		let origin = address.origin(post);
		let revised = async {
			let posts = Self::read_back_to(&window.window, &origin).await?;
			let posts = posts.into_iter().filter(|post| !post.is_deleted());
			for post in posts {
				let author = post.author().clone();
				match text {
					// told twice, or a caption taken away, is no edit
					Some(text)
						if post.is::<PostText>()
							&& !text.trim().is_empty()
							&& post.text() != Some(text.trim()) =>
					{
						EditPost::new(author, post.id(), text.trim())
							.apply(&window.window)
							.await?
					}
					Some(_) => {}
					None => {
						DeletePost::new(author, post.id())
							.apply(&window.window)
							.await?
					}
				}
			}
			OK
		}
		.await;
		window.close().await?;
		revised
	}

	/// The posts that came from `origin`, older ones read back to it, empty
	/// where the thread holds none.
	async fn read_back_to(
		window: &AsyncEntity,
		origin: &SmolStr,
	) -> Result<Vec<LoadedPost>> {
		loop {
			let origin = origin.clone();
			let posts = window
				.get::<ThreadRecords, _>(move |records| {
					records
						.posts()
						.iter()
						.filter(|post| post.origin() == Some(&origin))
						.map(|post| LoadedPost::clone(post))
						.collect::<Vec<_>>()
				})
				.await?;
			if !posts.is_empty()
				|| ThreadStore::read_older_into(window).await? == 0
			{
				return posts.xok();
			}
		}
	}

	/// The post a new subthread hangs from, where a thread here holds it.
	async fn spawned_by(
		route: &AsyncEntity,
		arrival: &PostArrival,
	) -> Result<Option<DocPath>> {
		let VendorThreadKind::Subthread {
			parent,
			beneath: Some(beneath),
		} = &arrival.thread.kind
		else {
			return Ok(None);
		};
		let parent = VendorThreadAddress {
			thread: parent.clone(),
			..arrival.address()
		};
		let origin = parent.origin(beneath);
		let tables = VendorThreadLink::tables(route).await?;
		// one the account sent
		if let Some(sent) =
			tables.table::<SentPost>().get(origin.clone()).await?
		{
			return Ok(Some(sent.post));
		}
		// one somebody else said
		let link = tables
			.table::<VendorThreadLink>()
			.get(parent.to_string())
			.await?;
		let resolved = Self::resolve(route, &parent, None).await?;
		let (Some(link), Some(store)) = (link, resolved.store()) else {
			return Ok(None);
		};
		let Some(thread) = store.thread(link.thread).await? else {
			return Ok(None);
		};
		store
			.posts(link.thread)
			.await?
			.iter()
			.find(|post| post.origin() == Some(&origin))
			.map(|post| thread.post_path(post.id()))
			.transpose()
	}

	/// Open the window onto `address` through its route's hold, and send what
	/// is said in the thread from now on.
	async fn start(
		route: &AsyncEntity,
		address: &VendorThreadAddress,
		spawned_by: Option<DocPath>,
		idle: Duration,
	) -> Result<AsyncEntity> {
		let tables = VendorThreadLink::tables(route).await?;
		let links = tables.table::<VendorThreadLink>();
		let resolved = Self::resolve(route, address, spawned_by).await?;
		// 1. where sending goes on from: a thread older than its link was
		// never the vendor's, so nothing already in it is sent
		let sent = match links.get(address.to_string()).await? {
			Some(link) => link.sent,
			None => match (resolved.store(), resolved.thread()) {
				(Some(store), Some(thread)) => {
					store.posts(thread.id()).await?.last().map(LoadedPost::id)
				}
				_ => None,
			},
		};
		// 2. join
		let hold = route.get_cloned::<HoldThread>().await.ok();
		let window = Self::join(route, address, resolved, hold).await?;
		// 3. remember it is open, before anything is sent
		let link = VendorThreadLink {
			address: address.clone(),
			thread: window.get::<Thread, _>(Thread::id).await?,
			sent,
			open: true,
		};
		links.put(link.clone()).await?;
		window
			.run_async_local(move |window| {
				VendorThreadOutbox::new(window, tables, link, idle).run()
			})
			.await?;
		window.xok()
	}

	/// A window beneath `route` joined onto `resolved`, despawned again where
	/// it cannot be.
	async fn join(
		route: &AsyncEntity,
		address: &VendorThreadAddress,
		resolved: ResolvedThread,
		hold: Option<HoldThread>,
	) -> Result<AsyncEntity> {
		let world = route.world();
		let window = route
			.spawn_child((Thread::default(), VendorWindow {
				address: address.clone(),
			}))
			.await;
		let hold = hold.map(|hold| (hold, route.id()));
		let joined = ThreadJoins::join(world, window, resolved, hold).await;
		let window = world.entity(window);
		match joined {
			Ok(()) => window.xok(),
			Err(err) => {
				window.despawn().await.ok();
				Err(err)
			}
		}
	}

	/// The thread `route` mounts for `address`.
	async fn resolve(
		route: &AsyncEntity,
		address: &VendorThreadAddress,
		spawned_by: Option<DocPath>,
	) -> Result<ResolvedThread> {
		let mount =
			route.get_cloned::<MountThreadStore>().await.map_err(|_| {
				bevyhow!(
					"the `VendorThreadRoute` for `{address}` mounts no store: \
					 declare a `MountThreadStore` beside it, ie \
					 `MountThreadStore{{path:\"threads/{{product}}/{{account}}/{{thread}}\"}}`"
				)
			})?;
		let request = Self::request_of(route, address).await?;
		let entry = ThreadEntry::new(request, ThreadEntryParams {
			spawned_by,
			..default()
		});
		Thread::resolve(route.world(), route.id(), Some(&mount), &entry).await
	}

	/// What `route` would be asked for `address`, its captures filled, so a
	/// window opened with no arrival mounts the same thread.
	///
	/// # Errors
	/// Errors where `route` does not serve it.
	async fn request_of(
		route: &AsyncEntity,
		address: &VendorThreadAddress,
	) -> Result<RequestParts> {
		let path = address.route();
		route
			.get::<PathPattern, _>(move |pattern| {
				Self::captured(pattern, &path)
			})
			.await?
	}

	fn captured(pattern: &PathPattern, path: &str) -> Result<RequestParts> {
		let mut parts = Request::post(path).parts().clone();
		let matched = pattern.parse_path(parts.path())?;
		if !matched.exact_match() {
			bevybail!("the route does not serve `{path}`");
		}
		parts.set_captures(matched.captures);
		parts.xok()
	}

	/// The [`VendorThreadRoute`] serving `address`.
	async fn route_of(
		world: &AsyncWorld,
		address: &VendorThreadAddress,
	) -> Option<AsyncEntity> {
		let path = address.route();
		world
			.with(move |world: &mut World| {
				world
					.with_state::<Query<(Entity, &PathPattern), With<VendorThreadRoute>>, _>(
						|routes| {
							routes
								.iter()
								.find(|(_, pattern)| {
									Self::captured(pattern, &path).is_ok()
								})
								.map(|(route, _)| route)
						},
					)
			})
			.await
			.map(|route| world.entity(route))
	}

	/// The open window onto `address`.
	async fn find(
		world: &AsyncWorld,
		address: &VendorThreadAddress,
	) -> Option<AsyncEntity> {
		let address = address.clone();
		world
			.with(move |world: &mut World| {
				world
					.with_state::<Query<(Entity, &VendorWindow), With<ThreadRecords>>, _>(
						|windows| {
							windows
								.iter()
								.find(|(_, window)| window.address == address)
								.map(|(window, _)| window)
						},
					)
			})
			.await
			.map(|window| world.entity(window))
	}
}

/// A window to change a thread through: the one open, else one opened for it
/// alone that starts no behavior.
struct OpenWindow {
	window: AsyncEntity,
	/// Whether it was opened for this alone.
	is_own: bool,
}

impl OpenWindow {
	/// `None` where the vendor's thread is none here.
	async fn find(
		route: &AsyncEntity,
		address: &VendorThreadAddress,
	) -> Result<Option<Self>> {
		if let Some(window) = VendorWindow::find(route.world(), address).await {
			return Ok(Some(Self {
				window,
				is_own: false,
			}));
		}
		let resolved = VendorWindow::resolve(route, address, None).await?;
		if resolved.thread().is_none() {
			return Ok(None);
		}
		let window = VendorWindow::join(route, address, resolved, None).await?;
		Ok(Some(Self {
			window,
			is_own: true,
		}))
	}

	/// Store what was changed, and leave where it was opened for that.
	async fn close(self) -> Result {
		let flushed = ThreadStore::flush(&self.window).await;
		if self.is_own {
			self.window.despawn().await.ok();
		}
		flushed
	}
}

/// A lock for each vendor's thread, so that arriving, sending and leaving take
/// turns.
#[derive(Default, Resource)]
pub(super) struct VendorThreadLocks(
	HashMap<VendorThreadAddress, VendorThreadLock>,
);

/// A channel of one place, held while it is full.
#[derive(Clone)]
struct VendorThreadLock(async_channel::Sender<()>, async_channel::Receiver<()>);

/// Gives the thread up when dropped.
pub(super) struct VendorThreadTurn(VendorThreadLock);

impl VendorThreadLocks {
	/// Wait for `address` to be nobody else's.
	pub async fn lock(
		world: &AsyncWorld,
		address: &VendorThreadAddress,
	) -> VendorThreadTurn {
		let address = address.clone();
		world
			.with(move |world: &mut World| {
				world.get_resource_or_init::<Self>().of(address)
			})
			.await
			.take()
			.await
	}

	/// The lock of `address`, forgetting those nobody holds or waits for.
	fn of(&mut self, address: VendorThreadAddress) -> VendorThreadLock {
		self.0.retain(|_, lock| lock.1.receiver_count() > 1);
		self.0
			.entry(address)
			.or_insert_with(|| {
				let (send, receive) = async_channel::bounded(1);
				VendorThreadLock(send, receive)
			})
			.clone()
	}
}

impl VendorThreadLock {
	async fn take(self) -> VendorThreadTurn {
		// never closed, as it holds both ends
		self.0.send(()).await.ok();
		VendorThreadTurn(self)
	}
}

impl Drop for VendorThreadTurn {
	fn drop(&mut self) { self.0.1.try_recv().ok(); }
}

/// The systems a [`VendorWindow`] needs, and what a scene names by tag.
#[derive(Default)]
pub struct VendorThreadPlugin;

impl Plugin for VendorThreadPlugin {
	fn build(&self, app: &mut App) {
		app.init_resource::<VendorThreadLocks>()
			.register_type::<VendorThreadRoute>()
			.register_type::<PostArrivals>()
			.register_type::<KeepToOwnThread>()
			.add_observer(reopen_attended)
			.add_systems(PostUpdate, VendorThreadOutbox::wake);
	}
}

/// Another window joined a thread a vendor holds, ie its owner's page: open the
/// vendor's again, so what is said there is sent.
fn reopen_attended(
	ev: On<Add<AttendeeOf>>,
	joined: Query<&Thread, Without<VendorWindow>>,
	routes: Query<Entity, With<VendorThreadRoute>>,
	mut commands: Commands,
) {
	let Ok(thread) = joined.get(ev.entity).map(Thread::id) else {
		return;
	};
	for route in routes.iter() {
		commands.queue(move |world: &mut World| {
			world.run_async_local(async move |world: AsyncWorld| -> Result {
				let route = world.entity(route);
				let links = VendorThreadLink::tables(&route)
					.await?
					.table::<VendorThreadLink>()
					.scan_index(
						"by_thread",
						IndexScan::default().eq([thread.to_string()]),
					)
					.await?;
				for link in links.rows {
					VendorWindow::reopen_link(&route, &link).await;
				}
				OK
			});
		});
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn address() -> VendorThreadAddress {
		VendorThreadAddress {
			product: "slack".into(),
			account: "work".into(),
			thread: VendorThreadId::parse("C123").unwrap(),
		}
	}

	/// A window opened with no arrival mounts what an arrival's would.
	#[beet::test]
	fn an_address_fills_its_route() {
		let pattern =
			PathPattern::new("changes/posts/:product/:account/:thread")
				.unwrap();
		let parts =
			VendorWindow::captured(&pattern, &address().route()).unwrap();
		parts
			.captures()
			.joined("product")
			.xpect_eq(Some("slack".to_string()));
		parts
			.captures()
			.joined("thread")
			.xpect_eq(Some("C123".to_string()));
		let other =
			PathPattern::new("changes/posts/discord/:account/:thread").unwrap();
		VendorWindow::captured(&other, &address().route()).unwrap_err();
	}

	#[beet::test]
	async fn one_thread_takes_turns() {
		let mut locks = VendorThreadLocks::default();
		let turn = locks.of(address()).take().await;
		let mut waiting = Box::pin(locks.of(address()).take());
		let is_waiting = matches!(
			async_ext::select(
				&mut waiting,
				core::pin::pin!(async_ext::yield_now()),
			)
			.await,
			Either::Right(_)
		);
		is_waiting.xpect_true();
		drop(turn);
		drop(waiting.await);
		// what nobody holds is forgotten
		locks.of(VendorThreadAddress {
			thread: VendorThreadId::parse("C456").unwrap(),
			..address()
		});
		locks.0.len().xpect_eq(1);
	}

	#[beet::test]
	async fn refuses_what_is_no_arrival() {
		(AsyncPlugin, RouterPlugin)
			.into_world()
			.spawn(VendorThreadRoute::default())
			.call::<Request, Response>(Request::post("changes/posts"))
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("only for what is posted at a vendor");
	}
}
