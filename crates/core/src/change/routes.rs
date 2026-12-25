//! [`ChangeRoutes`], what is watched seen and worked by hand.
use super::watched::*;
use crate::prelude::*;
use beet::prelude::*;

/// The routes of whatever is watched beneath the same router.
///
/// - `changes/state`, where each feed and hook stands
/// - `changes/failed`, what nobody could handle, and `changes/retry <id>`
/// - `changes/poll`, once for every feed, for a schedule to ask in place of a
///   [`ChangeServer`], and for whoever has settled what [ended](WatchEnded) one
/// - `changes/resync --feed`, everything present told of again
/// - `changes/register --url` and `changes/unregister`, of webhooks
/// - `changes/hook/<product>`, where a vendor posts
///
/// Everything but the last refuses a stranger, as every verb does.
#[template]
pub fn ChangeRoutes() -> impl Bundle {
	OnSpawn::new(|entity: &mut EntityWorldMut| -> Result {
		let parent = entity.id();
		entity.world_scope(|world| {
			for verb in [
				Verb::read::<ChangesState>("changes/state"),
				Verb::read::<ChangesFailed>("changes/failed"),
				Verb::write::<ChangesPoll>("changes/poll"),
				Verb::write::<ChangesResync>("changes/resync"),
				Verb::write::<ChangesRetry>("changes/retry"),
				Verb::shared::<ChangesRegister>("changes/register"),
				Verb::shared::<ChangesUnregister>("changes/unregister"),
			] {
				verb.mount(world, parent)?;
			}
			// no verb: a vendor's alone, and a stranger
			world.spawn((
				ChildOf(parent),
				PathPartial::new("changes/hook"),
				ChangesHook::default(),
				RefuseAgents::default(),
			));
			OK
		})
	})
}

/// What `changes/state` and `changes/poll` answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChangesReport {
	pub feeds: Vec<ChangeFeedReport>,
	pub hooks: Vec<HookRegistration>,
}

/// Where one feed stands, or why it cannot say.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChangeFeedReport {
	/// Its key, as `changes/resync` takes it, else what it is of.
	pub feed: SmolStr,
	pub state: Option<ChangeFeedState>,
	/// Any failure, ie its account being signed out, or why its vendor is
	/// asked no more.
	pub error: Option<String>,
}

impl ChangeFeedReport {
	async fn new(feed: &ChangeFeed, result: Result) -> Self {
		let named = feed.key().await;
		let state = feed.state().await;
		let error = [
			result.err(),
			named.as_ref().err().map(|err| bevyhow!("{err}")),
			state.as_ref().err().map(|err| bevyhow!("{err}")),
		]
		.into_iter()
		.flatten()
		.map(|err| err.to_string())
		.next();
		Self {
			feed: named.unwrap_or_else(|_| format!("{feed:?}").into()),
			state: state.ok(),
			error,
		}
	}
}

impl Watched {
	/// The report of `feeds`, each beside what was done to it.
	async fn report(&self, feeds: Vec<ChangeFeedReport>) -> Result<MediaBytes> {
		let mut hooks = Vec::new();
		for (_, hook) in &self.hooks {
			hooks.extend(hook.registration().await?);
		}
		MediaBytes::serialize(MediaType::Json, &ChangesReport { feeds, hooks })
	}

	/// The hooks of `product`, or of every one, at least one.
	fn hooks_of(&self, product: Option<SmolStr>) -> Result<Vec<&ProductHook>> {
		let hooks = self
			.hooks
			.iter()
			.map(|(_, hook)| hook)
			.filter(|hook| {
				product
					.as_ref()
					.is_none_or(|product| hook.hook.id() == product.as_str())
			})
			.collect::<Vec<_>>();
		match (hooks.is_empty(), product) {
			(false, _) => hooks.xok(),
			(true, Some(product)) => {
				bevybail!("`{product}` has no webhook here: it is only polled")
			}
			(true, None) => {
				bevybail!("nothing here has a webhook: it is only polled")
			}
		}
	}
}

/// Where each feed and webhook stands.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn ChangesState(
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let watched = Watched::beside(&cx.caller).await?;
	let mut feeds = Vec::new();
	for watched in &watched.feeds {
		let ended = watched.feed.ended().map(|why| bevyhow!("{why}"));
		feeds.push(
			ChangeFeedReport::new(&watched.feed, ended.map_or(OK, Err)).await,
		);
	}
	watched.report(feeds).await
}

/// The changes nobody could handle, each with its error.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn ChangesFailed(
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let mut parked = Vec::new();
	for watched in Watched::beside(&cx.caller).await?.feeds {
		parked.extend(watched.feed.parked().await?);
	}
	MediaBytes::serialize(MediaType::Json, &parked)
}

/// Poll every feed once and send what landed, answering when all of it is.
///
/// One feed failing stops no other, and is an error once they are done. One
/// answered goes on, whatever had [ended](WatchEnded) it.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn ChangesPoll(
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let watched = Watched::beside(&cx.caller).await?;
	for (_, hook) in &watched.hooks {
		if let Err(err) = hook.keep().await {
			warn!("the registration of {hook:?} was not kept: {err}");
		}
	}
	let feeds =
		async_ext::join_all(watched.feeds.iter().map(|watched| async move {
			let passed = watched.feed.pass().await;
			if passed.is_ok() {
				watched.feed.resume();
			}
			// what landed before is sent whatever the poll came to
			let sent = watched.feed.dispatch(&watched.router).await;
			ChangeFeedReport::new(&watched.feed, passed.and(sent)).await
		}))
		.await;
	let errors = feeds
		.iter()
		.filter_map(|report| {
			let error = report.error.as_ref()?;
			format!("{}: {error}", report.feed).xsome()
		})
		.collect::<Vec<_>>();
	if !errors.is_empty() {
		bevybail!("{}", errors.join("\n"));
	}
	watched.report(feeds).await
}

/// Tell of everything a feed has present, and then that it is all.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn ChangesResync(
	/// The feed, as `changes/state` names it.
	#[param]
	feed: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let watched = Watched::beside(&cx.caller).await?;
	let mut names = Vec::new();
	for watched in &watched.feeds {
		// one that cannot say its name is not the one asked for
		let Ok(name) = watched.feed.key().await else {
			continue;
		};
		if name == feed {
			let state = watched.feed.resync().await?;
			return MediaBytes::serialize(MediaType::Json, &state);
		}
		names.push(format!("`{name}`"));
	}
	bevybail!("no feed here is `{feed}`, only: {}", names.join(", "))
}

/// Send a change nobody could handle again.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn ChangesRetry(
	/// The change's id, as `changes/failed` lists it.
	#[param(path)]
	id: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let id = Tid::parse(&id)?;
	for watched in Watched::beside(&cx.caller).await?.feeds {
		if watched.feed.retry(id).await? {
			watched.feed.dispatch(&watched.router).await?;
			let state = watched.feed.state().await?;
			return MediaBytes::serialize(MediaType::Json, &state);
		}
	}
	Err(HttpError::new(
		StatusCode::NOT_FOUND,
		format!("no change `{id}` is parked here"),
	)
	.into())
}

/// Have vendors post what changes to this scene's public address.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn ChangesRegister(
	/// The address this scene's router answers at, ie `https://example.com`.
	#[param]
	url: Url,
	/// One product alone, ie `stripe`.
	#[param]
	product: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	if !url.scheme().is_secure() || url.host().is_none() {
		bevybail!("`{url}` is no public address: one begins with `https://`");
	}
	let mut registered = Vec::new();
	for hook in Watched::beside(&cx.caller).await?.hooks_of(product)? {
		registered.push(hook.register(url.clone()).await?);
	}
	MediaBytes::serialize(MediaType::Json, &registered)
}

/// Have vendors post here no more. Polling goes on.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn ChangesUnregister(
	/// One product alone, ie `stripe`.
	#[param]
	product: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let watched = Watched::beside(&cx.caller).await?;
	let mut ended = 0;
	for hook in watched.hooks_of(product)? {
		ended += hook.unregister().await? as usize;
	}
	MediaBytes::serialize(MediaType::Json, &ended)
}

#[cfg(test)]
mod test {
	use super::super::feed::test::*;
	use super::super::hook_registration::test::*;
	use super::*;

	/// A router with [`ChangeRoutes`], a watched product and a handler that
	/// fails on `bad`.
	fn scene(script: &ScriptedFeed) -> (World, Entity) {
		let mut app = App::new();
		app.add_plugins((AsyncPlugin, RouterPlugin))
			.install_types::<ChangeRoutes>();
		let mut world = core::mem::take(app.world_mut());
		let router = world.spawn(Router::with_defaults()).id();
		// built by its tag, as a scene builds it
		let routes = world.spawn(ChildOf(router)).id();
		let body = BsxParser::body(&world, "<ChangeRoutes/>").unwrap();
		world.entity_mut(routes).insert_template(body).unwrap();
		let tag = world.spawn(ChildOf(router)).id();
		let tag = world.resource::<AsyncWorld>().entity(tag);
		let feed = feed(&tag, script, &tables());
		world.spawn((ChildOf(tag.id()), feed.clone()));
		world.spawn((
			ChildOf(tag.id()),
			product_hook(ScriptedHook::default(), feed),
		));
		world.spawn((
			ChildOf(router),
			PathPartial::new("changes/orders"),
			exchange_ext::handler(|cx| {
				match cx.input.get_param("item") == Some("bad") {
					true => Response::from_status(StatusCode::BAD_REQUEST),
					false => Response::ok(),
				}
			}),
		));
		world.flush();
		(world, router)
	}

	async fn ask<T: DeserializeOwned>(
		world: &mut World,
		router: Entity,
		path: &str,
	) -> T {
		let response =
			world.entity_mut(router).exchange(Request::get(path)).await;
		response.into_result().await.unwrap().json().await.unwrap()
	}

	#[beet::test]
	async fn polls_and_reports() {
		let script = ScriptedFeed::default();
		script.then(&[("a", 1), ("bad", 1)], "1");
		let (mut world, router) = scene(&script);
		let report =
			ask::<ChangesReport>(&mut world, router, "changes/poll").await;
		let state = report.feeds[0].state.clone().unwrap();
		state.landed.xpect_eq(2);
		// the one refused waits for its next try
		state.waiting.xpect_eq(1);
		report.feeds[0]
			.feed
			.as_str()
			.xpect_eq("shop/main/orders/main");
		ask::<ChangesReport>(&mut world, router, "changes/state")
			.await
			.feeds
			.len()
			.xpect_eq(1);
		ask::<Vec<ParkedChange>>(&mut world, router, "changes/failed")
			.await
			.is_empty()
			.xpect_true();
	}

	/// What a vendor ended is told, until a poll by hand is answered.
	#[beet::test]
	async fn tells_what_ended() {
		let script = ScriptedFeed::default();
		let (mut world, router) = scene(&script);
		let feed = world.query::<&ChangeFeed>().single(&world).unwrap().clone();
		let ended = {
			let feed = feed.clone();
			async_ext::spawn_local(async move {
				feed.end("poll", &WatchEnded("unpaid".into()).into()).await;
			})
		};
		while feed.ended().is_none() {
			time_ext::sleep_millis(1).await;
		}
		let state =
			ask::<ChangesReport>(&mut world, router, "changes/state").await;
		state.feeds[0]
			.error
			.as_ref()
			.unwrap()
			.xpect_contains("unpaid");
		// a poll refused leaves it so
		script.with(|script| script.refuses = Some(402));
		world
			.entity_mut(router)
			.exchange(Request::get("changes/poll"))
			.await
			.into_result()
			.await
			.xpect_err();
		feed.ended().xpect_some();
		script.with(|script| script.refuses = None);
		ask::<ChangesReport>(&mut world, router, "changes/poll").await;
		ended.await;
		ask::<ChangesReport>(&mut world, router, "changes/state")
			.await
			.feeds[0]
			.error
			.as_ref()
			.xpect_none();
	}

	#[beet::test]
	async fn registers() {
		let (mut world, router) = scene(&default());
		let registered = ask::<Vec<HookRegistration>>(
			&mut world,
			router,
			"changes/register?url=https://us.example.com",
		)
		.await;
		registered[0]
			.url
			.to_string()
			.xpect_eq("https://us.example.com/changes/hook/shop");
		ask::<usize>(&mut world, router, "changes/unregister")
			.await
			.xpect_eq(1);
	}

	/// A stranger may ask for the hook, and nothing else.
	#[beet::test]
	async fn a_stranger_has_the_hook_alone() {
		let (mut world, router) = scene(&default());
		// one never registered has nothing to check a delivery by
		ask::<Vec<HookRegistration>>(
			&mut world,
			router,
			"changes/register?url=https://us.example.com",
		)
		.await;
		for (path, status) in [
			("changes/state", StatusCode::FORBIDDEN),
			("changes/poll", StatusCode::FORBIDDEN),
			("changes/hook/shop", StatusCode::UNAUTHORIZED),
		] {
			let request = Arrival::now().stamp(Request::get(path));
			world
				.entity_mut(router)
				.exchange(request)
				.await
				.status()
				.xpect_eq(status);
		}
	}
}
