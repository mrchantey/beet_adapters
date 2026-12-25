//! `changes/hook/<product>`, where a vendor posts.
use super::watched::*;
use crate::prelude::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;

/// Take what a vendor posts, answering once its changes have landed and never
/// waiting for the scene's own route.
///
/// Mounted by [`ChangeRoutes`], and the one route of the adapters a stranger
/// may ask: a delivery whose proof fails is answered `401` and wakes nothing. A
/// `HEAD`, by which a vendor asks whether the address is served before it posts
/// there, is answered `200` where the product has a hook, saying no more than
/// the `401` does.
#[action(route)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn ChangesHook(
	/// The product it is of, ie `stripe`.
	#[param]
	product: SmolStr,
	cx: ActionContext<Request>,
) -> Result<Response> {
	let arrived = Timestamp::now();
	let hooks = Watched::beside(&cx.caller)
		.await?
		.hooks
		.into_iter()
		.map(|(_, hook)| hook)
		.filter(|hook| hook.hook.id() == product)
		.collect::<Vec<_>>();
	if hooks.is_empty() {
		return Response::from_status(StatusCode::NOT_FOUND).xok();
	}
	if *cx.input.method() == HttpMethod::Head {
		return Response::ok().xok();
	}
	let (parts, body) = cx.input.into_parts();
	let body = body.into_bytes_within(ProductHook::LARGEST).await?;
	// two accounts of a product share its address, each reading what is its own
	let mut answered = None;
	for hook in hooks {
		match hook.deliver(&parts, &body, arrived).await {
			Ok(None) => {}
			Ok(Some(response)) => answered = answered.or(Some(response)),
			Err(err) => {
				// told no more than to send it again
				error!("a delivery to {hook:?} could not be landed: {err}");
				return Response::from_status(StatusCode::SERVICE_UNAVAILABLE)
					.xok();
			}
		}
	}
	answered
		.unwrap_or_else(|| Response::from_status(StatusCode::UNAUTHORIZED))
		.xok()
}

impl ProductHook {
	/// The longest delivery read, 10 MB.
	pub const LARGEST: usize = 10 * 1024 * 1024;

	/// Check a delivery, land what it says and answer it, `None` where its
	/// proof fails.
	///
	/// # Errors
	/// Errors where it could not be read or landed, for the vendor to send it
	/// again.
	pub async fn deliver(
		&self,
		parts: &RequestParts,
		body: &Bytes,
		arrived: Timestamp,
	) -> Result<Option<Response>> {
		// 1. prove it, by the address the vendor was given
		let registration = self.registration().await?;
		let url = registration
			.as_ref()
			.map(|registration| registration.url.to_string())
			.unwrap_or_else(|| parts.url().to_string());
		let trust = self
			.hook
			.proof(self.minted.clone())
			.check(parts, body, &url, arrived)
			.await?;
		if trust == HookTrust::Refused {
			return Ok(None);
		}
		// 2. do what it says, one that proves nothing doing no more than wake
		match self.hook.read(parts.clone(), body.clone()).await? {
			HookDelivery::Answer(response) => return Ok(Some(response)),
			HookDelivery::Changes(changes) if trust == HookTrust::Proven => {
				self.land(None, changes).await?;
			}
			HookDelivery::Within { scope, changes }
				if trust == HookTrust::Proven =>
			{
				self.land(Some(scope), changes).await?;
			}
			HookDelivery::Changes(_)
			| HookDelivery::Within { .. }
			| HookDelivery::Wake => {
				for feed in &self.feeds {
					feed.wake();
				}
			}
		}
		if trust == HookTrust::Proven {
			self.heard(registration).await?;
		}
		Response::ok().xsome().xok()
	}

	/// Land each change in the feed of its resource, and of `scope` where one
	/// is said.
	///
	/// Where a resource has a feed for each of several things, ie a board, and
	/// the delivery does not say which, each is woken to read its own.
	async fn land(
		&self,
		scope: Option<SmolStr>,
		changes: Vec<Change>,
	) -> Result {
		let mut by_resource = BTreeMap::<SmolStr, Vec<Change>>::new();
		for change in changes {
			by_resource
				.entry(change.resource.clone())
				.or_default()
				.push(change);
		}
		for (resource, changes) in by_resource {
			let mut feeds = Vec::new();
			for feed in
				self.feeds.iter().filter(|feed| feed.resource() == resource)
			{
				let is_of = match &scope {
					Some(scope) => feed.scope().await? == *scope,
					None => true,
				};
				if is_of {
					feeds.push(feed);
				}
			}
			match feeds.as_slice() {
				// not watched
				[] => {}
				[feed] => feed.land(changes).await?,
				feeds => feeds.iter().for_each(|feed| feed.wake()),
			}
		}
		OK
	}
}

#[cfg(test)]
mod test {
	use super::super::feed::test::*;
	use super::super::hook_registration::test::*;
	use super::*;

	/// A router with one hooked product, registered, and its secret.
	async fn hooked(
		vendor: ScriptedHook,
	) -> (World, Entity, ChangeFeed, String) {
		let mut world = (AsyncPlugin, RouterPlugin).into_world();
		let router = world.spawn(Router::with_defaults()).id();
		let tag = world.spawn(ChildOf(router)).id();
		let tag = world.resource::<AsyncWorld>().entity(tag);
		let feed = feed(&tag, &default(), &tables());
		let hook = product_hook(vendor, feed.clone());
		hook.register(Url::parse("https://us.example.com").unwrap())
			.await
			.unwrap();
		let secret = hook.minted.get().await.unwrap().unwrap();
		world.spawn((ChildOf(tag.id()), feed.clone()));
		world.spawn((ChildOf(tag.id()), hook));
		world.spawn((
			ChildOf(router),
			PathPartial::new("changes/hook/:product"),
			ChangesHook::default(),
		));
		world.flush();
		(world, router, feed, secret.expose().to_string())
	}

	async fn post(
		world: &mut World,
		router: Entity,
		product: &str,
		token: &str,
		body: &'static str,
	) -> Response {
		// as a vendor's comes, from nobody known
		let request = Arrival::now().stamp(
			Request::post(format!("/changes/hook/{product}"))
				.with_header_raw("x-token", token)
				.with_body(body),
		);
		world.entity_mut(router).exchange(request).await
	}

	#[beet::test]
	async fn lands_what_is_proven() {
		let (mut world, router, feed, secret) =
			hooked(ScriptedHook::default()).await;
		let world = &mut world;
		post(world, router, "shop", &secret, "a")
			.await
			.status()
			.xpect_eq(StatusCode::OK);
		feed.state().await.unwrap().landed.xpect_eq(1);
		// told twice it lands once
		post(world, router, "shop", &secret, "a").await;
		feed.state().await.unwrap().landed.xpect_eq(1);
		// another tenant's is answered and dropped
		post(world, router, "shop", &secret, "")
			.await
			.status()
			.xpect_eq(StatusCode::OK);
		// a handshake is answered as its vendor asks
		post(world, router, "shop", &secret, "hello")
			.await
			.text()
			.await
			.unwrap()
			.xpect_eq("hello yourself");
	}

	/// Of several feeds of a resource, that of what changed alone.
	#[beet::test]
	async fn lands_in_the_feed_it_is_of() {
		let mut world = AsyncPlugin::world();
		let tag = world.spawn_empty().id();
		let tag = world.resource::<AsyncWorld>().entity(tag);
		let tables = tables();
		let garden = feed(&tag, &default(), &tables);
		let script = ScriptedFeed::default();
		script.with(|script| script.scope = Some("attic".into()));
		let attic = feed(&tag, &script, &tables);
		let mut hook = product_hook(ScriptedHook::default(), garden.clone());
		hook.feeds.push(attic.clone());
		hook.register(Url::parse("https://us.example.com").unwrap())
			.await
			.unwrap();
		let secret = hook.minted.get().await.unwrap().unwrap();
		let landed = async || {
			let of =
				async |feed: &ChangeFeed| feed.state().await.unwrap().landed;
			(of(&garden).await, of(&attic).await)
		};
		let deliver = async |body: &'static str| {
			let mut parts = RequestParts::post("/changes/hook/shop");
			parts.headers_mut().set_raw("x-token", secret.expose());
			hook.deliver(
				&parts,
				&Bytes::from_static(body.as_bytes()),
				Timestamp::now(),
			)
			.await
			.unwrap()
			.xpect_some();
		};
		deliver("attic:a").await;
		landed().await.xpect_eq((0, 1));
		// one of nothing watched, and one that does not say
		deliver("shed:a").await;
		deliver("a").await;
		landed().await.xpect_eq((0, 1));
	}

	#[beet::test]
	async fn refuses_what_is_not() {
		let (mut world, router, feed, _) =
			hooked(ScriptedHook::default()).await;
		post(&mut world, router, "shop", "guessed", "a")
			.await
			.status()
			.xpect_eq(StatusCode::UNAUTHORIZED);
		post(&mut world, router, "another", "guessed", "a")
			.await
			.status()
			.xpect_eq(StatusCode::NOT_FOUND);
		feed.state().await.unwrap().landed.xpect_eq(0);
	}

	/// A vendor asking whether anything is there is told so, and proves nothing
	/// by it.
	#[beet::test]
	async fn is_there_to_be_asked() {
		let (mut world, router, feed, _) =
			hooked(ScriptedHook::default()).await;
		for (product, status) in
			[("shop", StatusCode::OK), ("another", StatusCode::NOT_FOUND)]
		{
			let request = Request::new(
				HttpMethod::Head,
				format!("/changes/hook/{product}"),
			);
			world
				.entity_mut(router)
				.exchange(Arrival::now().stamp(request))
				.await
				.status()
				.xpect_eq(status);
		}
		feed.state().await.unwrap().landed.xpect_eq(0);
	}

	/// A vendor that proves nothing may wake a feed and land nothing.
	#[beet::test]
	async fn the_unproven_only_wake() {
		let (mut world, router, feed, _) = hooked(ScriptedHook {
			unproven: true,
			..default()
		})
		.await;
		post(&mut world, router, "shop", "", "a")
			.await
			.status()
			.xpect_eq(StatusCode::OK);
		feed.state().await.unwrap().landed.xpect_eq(0);
		// woken, it need not wait for its interval
		feed.with_every(Some(Duration::from_secs(60 * 60)))
			.wait()
			.await
			.unwrap();
	}
}
