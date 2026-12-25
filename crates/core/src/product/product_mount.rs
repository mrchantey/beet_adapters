//! [`ProductMount`], what a product's tag resolved to and what it offers.
use super::verb_set::*;
use crate::prelude::*;
use beet::exports::bevy::ecs::lifecycle::HookContext;
use beet::exports::bevy::ecs::world::DeferredWorld;
use beet::prelude::*;
use std::sync::Arc;
use std::sync::OnceLock;

/// Hands a product what its tag resolved to, and takes what it offers.
///
/// Nothing offered lands until [`ProductTag::land`] has answered, so a product
/// that will not land leaves nothing behind.
pub struct ProductMount {
	product: &'static str,
	tag: AsyncEntity,
	source: MountSource,
	/// The store nearest the tag.
	secrets: SecretStore,
	/// Put above the product alone, winning over its account's.
	transport: Option<ApiTransport>,
	declared_tenant: Option<SmolStr>,
	/// Made as it is first asked for, one for all that ask.
	tenant: OnceLock<TenantRef>,
	every: Option<Duration>,
	kept: Option<Duration>,
	offers: Offers,
}

enum MountSource {
	Account(VendorAccount),
	Browser(Entity),
	Address,
}

/// What a product offered, in the order it did.
#[derive(Default)]
struct Offers {
	handles: Vec<LandHandle>,
	verbs: Vec<OfferedVerb>,
	feeds: Vec<ChangeFeed>,
	sockets: Vec<Arc<dyn ChangeSocket>>,
	hooks: Vec<Arc<dyn ChangeHook>>,
}

/// Inserts a handle on the tag, a contract's given its receipts.
type LandHandle = Box<dyn FnOnce(&mut EntityWorldMut, &CallReceipts)>;

impl ProductMount {
	/// The hook of every product tag: runs `land` once the account it names
	/// has landed, whichever came first, and records [`UsesVendorAccount`].
	pub fn on_insert<T: ProductTag>(mut world: DeferredWorld, cx: HookContext) {
		world.commands().queue(move |world: &mut World| {
			if let Err(err) = ProductLanding::declare::<T>(world, cx.entity) {
				world.handle_command_error::<T>(err);
			}
		});
	}

	/// The product's tag, for what a scene spreads beside it.
	pub fn tag(&self) -> &AsyncEntity { &self.tag }

	/// # Errors
	/// Errors for a product worked through a browser.
	pub fn account(&self) -> Result<&VendorAccount> {
		match &self.source {
			MountSource::Account(account) => account.xok(),
			MountSource::Browser(_) => bevybail!(
				"`{}` signs in with a browser and no account",
				self.product
			),
			MountSource::Address => {
				bevybail!("`{}` signs in with no account", self.product)
			}
		}
	}

	/// The account's own tag, for a field of it, ie Shopify's `shop`.
	///
	/// # Errors
	/// Errors where the account named is another vendor's.
	pub fn vendor<T: VendorAccountProvider + Component + Clone>(
		&self,
	) -> Result<T> {
		let account = self.account()?;
		account.tag::<T>().ok_or_else(|| {
			bevyhow!(
				"`{}` signs in with a `{}`, and `{}` is an account at {}",
				self.product,
				TypeName::of::<T>(),
				account.name(),
				account.vendor()
			)
		})
	}

	/// The tenant to work in, not yet asked for.
	///
	/// # Errors
	/// Errors for a product worked through a browser.
	pub fn tenant(&self) -> Result<TenantRef> {
		let account = self.account()?;
		self.tenant
			.get_or_init(|| {
				TenantRef::new(account.clone(), self.declared_tenant.clone())
			})
			.clone()
			.xok()
	}

	/// The site worked through the tag's browser.
	///
	/// # Errors
	/// Errors for a product that signs in with an account.
	pub fn site(&self) -> Result<SitePages> {
		match self.source {
			MountSource::Browser(browser) => {
				SitePages::new(self.tag.world().entity(browser), self.product)
					.xok()
			}
			MountSource::Account(_) => bevybail!(
				"`{}` signs in with an account and no browser",
				self.product
			),
			MountSource::Address => {
				bevybail!("`{}` is worked through no browser", self.product)
			}
		}
	}

	/// What the account is told once and must give back later, kept for as
	/// long as the product may keep anything.
	pub fn notes(&self) -> KeptNotes {
		KeptNotes::new(
			self.tag.clone(),
			self.product,
			self.account_name(),
			self.kept.unwrap_or(CallReceipts::KEPT),
		)
	}

	/// The secret of this name in the store nearest the tag.
	pub fn secret(&self, name: &str) -> StoredSecret {
		StoredSecret::new(self.secrets.clone(), SecretRef::new(name))
	}

	/// A client for this product, authorized as `audience`.
	pub fn api(
		&self,
		base: Url,
		audience: Audience,
		reader: impl ReplyReader,
	) -> Result<ApiClient> {
		let auth = self.account()?.auth(audience);
		self.transported(ApiClient::new(self.product, base, auth, reader))
	}

	/// A client handed no credential, for an address the vendor signed itself,
	/// ie a link to a file.
	pub fn open_api(
		&self,
		base: Url,
		reader: impl ReplyReader,
	) -> Result<ApiClient> {
		let auth = Arc::new(NoAuth);
		self.transported(ApiClient::new(self.product, base, auth, reader))
	}

	/// A client handed no credential, for the whole addresses a vendor's replies
	/// name, each at a host of its own, ie the bucket an upload goes to.
	///
	/// A request to an address without TLS, or to none whole, errors.
	pub fn signed_api(&self, reader: impl ReplyReader) -> Result<ApiClient> {
		// takes the place of each address's own host
		let base = Url::parse("https://signed.invalid")?;
		self.open_api(base, reader)?
			.with_shaper(Arc::new(|mut shaped: ApiRequest| {
				Box::pin(async move {
					let url = shaped.request.url();
					let host = url
						.authority()
						.filter(|_| url.scheme().is_secure())
						.ok_or_else(|| {
							bevyhow!("the vendor named no secure address")
						})?;
					shaped.base = Url::parse(format!("https://{host}"))?;
					shaped.xok()
				})
			}))
			.xok()
	}

	/// A client authorized by a secret beside the account's own, ie the
	/// app-level token Slack's Socket Mode opens with.
	pub fn keyed_api(
		&self,
		base: Url,
		secret: &str,
		placement: KeyPlacement,
		reader: impl ReplyReader,
	) -> Result<ApiClient> {
		let auth = Arc::new(KeyAuth {
			secret: self.secret(secret),
			placement,
		});
		self.transported(ApiClient::new(self.product, base, auth, reader))
	}

	/// `client`, sent through whatever stands in for its vendor, else as it is:
	/// for a product that speaks no HTTP, whose client has a transport of its
	/// own.
	pub fn transported(&self, client: ApiClient) -> Result<ApiClient> {
		match &self.transport {
			Some(transport) => client.with_transport(transport.clone()),
			None => match &self.source {
				MountSource::Address | MountSource::Browser(_) => client,
				MountSource::Account(account) => account.transported(client),
			},
		}
		.xok()
	}

	/// Hold `client` and its clones to the pace its vendor publishes, unless a
	/// [`VendorTransport`] stands in for that vendor, counting nothing.
	///
	/// # Errors
	/// Errors for a product worked through a browser.
	pub fn paced(&self, client: ApiClient, pace: Pace) -> Result<ApiClient> {
		match self.transport.is_some() || self.account()?.is_transported() {
			true => client,
			false => client.with_pace(pace),
		}
		.xok()
	}

	/// Insert the handle, its receipts with it, and mount those of its verbs
	/// asked for.
	///
	/// # Errors
	/// Errors where a verb is outside the contract's own paths.
	pub fn contract<T: Contract>(&mut self, handle: T) -> Result {
		for verb in T::verbs() {
			if !verb.is_under(T::PREFIX) {
				bevybail!(
					"the verb `{}` is not under its contract's `{}/`",
					verb.name(),
					T::PREFIX
				);
			}
			self.offers.verbs.push(OfferedVerb {
				group: T::PREFIX,
				able: handle.offers(&verb),
				verb,
				own: false,
			});
		}
		self.offers.handles.push(Box::new(
			|tag: &mut EntityWorldMut, receipts: &CallReceipts| {
				tag.insert(handle.with_receipts(receipts.clone()));
			},
		));
		OK
	}

	/// Offer a feed, polled only where `watch` names its resource.
	pub fn feed(&mut self, feed: impl ChangeFeedProvider) {
		let feed = ChangeFeed::new(self.tag.clone(), self.account_name(), feed)
			.with_every(self.every)
			.with_kept(self.kept);
		self.offers.feeds.push(feed);
	}

	/// Offer a socket, opened only where `watch` names its resource, landing
	/// in the feed of that resource where there is one.
	pub fn socket(&mut self, socket: impl ChangeSocket) {
		self.offers.sockets.push(Arc::new(socket));
	}

	/// Offer a hook, answered only for the resources `watch` names, landing in
	/// their feeds where there are any.
	pub fn hook(&mut self, hook: impl ChangeHook) {
		self.offers.hooks.push(Arc::new(hook));
	}

	/// Offer a verb of the product's own, `<product>/<verb>`.
	pub fn verb(&mut self, verb: Verb) {
		self.offers.verbs.push(OfferedVerb {
			group: self.product,
			verb,
			able: true,
			own: true,
		});
	}

	/// Insert the product's own component, which its own verbs resolve.
	pub fn own(&mut self, client: impl Component + Clone) {
		self.offers.handles.push(Box::new(
			|tag: &mut EntityWorldMut, _: &CallReceipts| {
				tag.insert(client);
			},
		));
	}

	/// The nearest `T` landed by [`Self::own`] at or above `caller`.
	pub fn own_of<T: Component + Clone>(caller: &AsyncEntity) -> Reply<T> {
		let caller = caller.clone();
		Box::pin(async move {
			caller
				.with_state::<AncestorQuery<&T>, _>(|entity, query| {
					query.get(entity).cloned()
				})
				.await?
				.map_err(|_| {
					bevyhow!(
						"no `{}` at or above {}: it lands with its product",
						TypeName::of::<T>(),
						caller.id()
					)
				})
		})
	}

	/// Land `T`'s tag on `product`.
	pub(super) fn land<T: ProductTag>(
		world: &mut World,
		product: Entity,
	) -> Result {
		let Some(tag) = world.get::<T>(product).cloned() else {
			return OK;
		};
		let source = match tag.source() {
			ProductSource::Browser(browser) => MountSource::Browser(browser),
			ProductSource::Address => MountSource::Address,
			ProductSource::Account(account) => world
				.get::<VendorAccount>(account)
				.cloned()
				.map(MountSource::Account)
				.ok_or_else(|| {
					bevyhow!("the account of `{}` has not landed", T::ID)
				})?,
		};
		let mut mount = Self {
			product: T::ID,
			tag: world.resource::<AsyncWorld>().entity(product),
			source,
			secrets: nearest_secrets(world, product),
			transport: VendorTransport::nearest(world, product),
			declared_tenant: tag.tenant().map(SmolStr::new),
			tenant: default(),
			every: tag.every(),
			kept: T::KEPT,
			offers: default(),
		};
		tag.land(&mut mount)?;
		mount.apply(world, product, tag.verbs(), tag.watch(), T::scopes())
	}

	/// Land what was offered and is asked for.
	fn apply(
		mut self,
		world: &mut World,
		product: Entity,
		verbs: &[SmolStr],
		watch: &[SmolStr],
		scopes: Vec<ScopeNeed>,
	) -> Result {
		let offers = core::mem::take(&mut self.offers);

		// 1. everything a scene could have misspelled, before anything lands
		if let Some(stray) = offers
			.verbs
			.iter()
			.find(|offer| offer.own && !offer.verb.is_under(self.product))
		{
			bevybail!(
				"the verb `{}` is `{}`'s own, so its name starts `{}/`",
				stray.verb.name(),
				self.product,
				self.product
			);
		}
		let verbs = VerbSet::new(verbs).select(offers.verbs)?;
		Self::check_watch(
			watch,
			offers
				.feeds
				.iter()
				.map(ChangeFeed::resource)
				.chain(offers.sockets.iter().map(|socket| socket.resource()))
				.chain(offers.hooks.iter().flat_map(|hook| hook.resources()))
				.collect(),
		)?;

		// 2. the handles, and what this use of them needs of the grant
		let mut receipts = CallReceipts::nearest(
			self.tag.clone(),
			self.product,
			self.account_name(),
		)
		.with_kept(self.kept.unwrap_or(CallReceipts::KEPT));
		if let Some(tenant) = self.tenant.get() {
			receipts = receipts.with_tenant(tenant.clone());
		}
		let scopes = scopes
			.into_iter()
			.filter(|need| match need.used_by.strip_prefix("watch/") {
				Some(resource) => watch.iter().any(|named| named == resource),
				None => verbs.iter().any(|verb| verb.name() == need.used_by),
			})
			.collect::<Vec<_>>();
		let mut tag = world.entity_mut(product);
		for land in offers.handles {
			land(&mut tag, &receipts);
		}
		tag.insert(ProductScopes(scopes));

		// 3. its verbs, whatever brings the changes watched, and the clearing of
		// the rows all of them keep
		for verb in &verbs {
			verb.mount(world, product)?;
		}
		let feeds = self.watched_feeds(
			&offers.sockets,
			&offers.hooks,
			watch,
			offers.feeds,
		);
		self.land_changes(world, product, offers.sockets, offers.hooks, feeds);
		KeptRows::keep(world, product);
		OK
	}

	/// # Errors
	/// Errors where `watch` names what nothing offers, listing what is.
	fn check_watch(watch: &[SmolStr], offered: Vec<SmolStr>) -> Result {
		let Some(unknown) = watch.iter().find(|name| !offered.contains(name))
		else {
			return OK;
		};
		let mut offered = offered
			.iter()
			.map(|name| format!("`{name}`"))
			.collect::<Vec<_>>();
		offered.sort();
		offered.dedup();
		bevybail!("nothing here watches `{unknown}`, only {}", match offered
			.is_empty()
		{
			true => "verbs are offered".into(),
			false => offered.join(", "),
		})
	}

	/// The feeds of every resource watched, one of rows alone standing in for
	/// a resource only ever sent.
	fn watched_feeds(
		&self,
		sockets: &[Arc<dyn ChangeSocket>],
		hooks: &[Arc<dyn ChangeHook>],
		watch: &[SmolStr],
		offered: Vec<ChangeFeed>,
	) -> Vec<ChangeFeed> {
		let mut feeds = offered
			.into_iter()
			.filter(|feed| watch.contains(&feed.resource()))
			.collect::<Vec<_>>();
		let sent = sockets
			.iter()
			.map(|socket| socket.resource())
			.chain(hooks.iter().flat_map(|hook| hook.resources()));
		for resource in sent {
			if watch.contains(&resource)
				&& !feeds.iter().any(|feed| feed.resource() == resource)
			{
				feeds.push(
					ChangeFeed::rows_alone(
						self.tag.clone(),
						self.account_name(),
						self.product,
						resource,
					)
					.with_kept(self.kept),
				);
			}
		}
		feeds
	}

	/// Spawn each beneath the tag, a hook and a socket sharing the feeds they
	/// land in.
	fn land_changes(
		&self,
		world: &mut World,
		product: Entity,
		sockets: Vec<Arc<dyn ChangeSocket>>,
		hooks: Vec<Arc<dyn ChangeHook>>,
		feeds: Vec<ChangeFeed>,
	) {
		let of = |resource: &SmolStr| {
			feeds
				.iter()
				.filter(|feed| &feed.resource() == resource)
				.cloned()
				.collect::<Vec<_>>()
		};
		for socket in sockets {
			// several feeds of one resource each hold a part of it, and which
			// part a socket sends is its own to say
			if let Some(feed) = of(&socket.resource()).into_iter().next() {
				world.spawn((ChildOf(product), ProductSocket { socket, feed }));
			}
		}
		for hook in hooks {
			let feeds = hook
				.resources()
				.iter()
				.flat_map(|resource| of(resource))
				.collect::<Vec<_>>();
			if feeds.is_empty() {
				continue;
			}
			world.spawn((ChildOf(product), ProductHook {
				hook,
				minted: self.secret(&format!(
					"{}-{}-hook",
					self.product,
					self.account_name()
				)),
				feeds,
			}));
		}
		for feed in feeds {
			world.spawn((ChildOf(product), feed));
		}
	}

	/// What its rows and receipts are kept under.
	/// What its feeds and its posts are addressed by.
	pub fn account_name(&self) -> SmolStr {
		match &self.source {
			MountSource::Account(account) => account.name().into(),
			MountSource::Browser(_) => "browser".into(),
			MountSource::Address => "address".into(),
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// The vendor both products are of.
	#[derive(Debug, Clone, Component)]
	#[component(on_insert = VendorAccount::on_insert::<BeetmaniaAccount>)]
	struct BeetmaniaAccount {
		name: SmolStr,
		shop: SmolStr,
	}

	impl BeetmaniaAccount {
		fn office() -> Self {
			Self {
				name: "office".into(),
				shop: "acme".into(),
			}
		}
	}

	impl VendorAccountProvider for BeetmaniaAccount {
		fn vendor(&self) -> &'static str { "beetmania" }
		fn name(&self) -> &SmolStr { &self.name }
		fn secret(&self) -> &SmolStr { &self.name }
		fn sign_in(&self, _secrets: &SecretStore) -> Result<VendorSignIn> {
			VendorSignIn::Key(KeyPlacement::Bearer).xok()
		}
		fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
			ApiClient::new(
				"beetmania",
				Url::parse("https://api.beet.example")?,
				auth,
				StatusReader,
			)
			.xok()
		}
		fn identity(&self, _api: ApiClient) -> Reply<VendorAccountIdentity> {
			Box::pin(async { VendorAccountIdentity::default().xok() })
		}
	}

	/// A product of one contract, and a verb and a feed of its own.
	#[derive(Debug, Clone, Component, Reflect)]
	#[reflect(Component)]
	#[component(on_insert = ProductMount::on_insert::<Beetmania>)]
	struct Beetmania {
		#[entities]
		account: Entity,
		verbs: Vec<SmolStr>,
		watch: Vec<SmolStr>,
	}

	impl ProductTag for Beetmania {
		const ID: &'static str = "beetmania";
		fn source(&self) -> ProductSource {
			ProductSource::Account(self.account)
		}
		fn verbs(&self) -> &[SmolStr] { &self.verbs }
		fn watch(&self) -> &[SmolStr] { &self.watch }
		fn scopes() -> Vec<ScopeNeed> {
			["songs/list", "songs/add", "watch/songs"]
				.into_iter()
				.map(|used_by| ScopeNeed {
					used_by,
					any_of: vec![ScopeSet::from_iter([used_by])],
				})
				.collect()
		}
		fn land(&self, mount: &mut ProductMount) -> Result {
			mount.contract(Songs {
				shop: mount.vendor::<BeetmaniaAccount>()?.shop,
				receipts: None,
			})?;
			mount.verb(Verb::read::<Ran>("beetmania/charts"));
			mount.own(Charts);
			mount.feed(SongFeed);
			OK
		}
	}

	/// Its own client.
	#[derive(Debug, Clone, Component)]
	struct Charts;

	/// Its contract's handle.
	#[derive(Clone, Component)]
	struct Songs {
		shop: SmolStr,
		receipts: Option<CallReceipts>,
	}

	impl Contract for Songs {
		const PREFIX: &'static str = "songs";
		fn verbs() -> Vec<Verb> {
			vec![
				Verb::read::<Ran>("songs/list"),
				Verb::write::<Ran>("songs/add"),
			]
		}
		fn provider(&self) -> &dyn ProductProvider { &SongFeed }
		fn with_receipts(mut self, receipts: CallReceipts) -> Self {
			self.receipts = Some(receipts);
			self
		}
	}

	#[action(exchange)]
	#[derive(Debug, Default, Clone, Component, Reflect)]
	#[reflect(Component, Default)]
	async fn Ran(_cx: ActionContext<RequestParts>) -> Result<MediaBytes> {
		MediaBytes::new_text("ran").xok()
	}

	struct SongFeed;

	impl ProductProvider for SongFeed {
		fn id(&self) -> &'static str { "beetmania" }
		fn describe(&self) -> String { "beetmania".into() }
	}

	impl ChangeFeedProvider for SongFeed {
		fn lacks(&self, _: ChangeAbility) -> Option<&'static str> {
			Some("it is a test")
		}
		fn resource(&self) -> SmolStr { "songs".into() }
		fn scope(&self) -> Reply<SmolStr> {
			Box::pin(async { SmolStr::new("all").xok() })
		}
		fn interval(&self) -> Duration { Duration::from_secs(60) }
		fn start(&self) -> Reply<ChangeCursor> {
			Box::pin(async { bevybail!("the vendor was asked") })
		}
		fn poll(&self, _: ChangeCursor) -> Reply<ChangePoll> {
			Box::pin(async { bevybail!("the vendor was asked") })
		}
	}

	fn world() -> World { (AsyncPlugin, RouterPlugin).into_world() }

	fn product(account: Entity, verbs: &[&str], watch: &[&str]) -> Beetmania {
		let names = |names: &[&str]| {
			names.iter().copied().map(SmolStr::new).collect::<Vec<_>>()
		};
		Beetmania {
			account,
			verbs: names(verbs),
			watch: names(watch),
		}
	}

	/// The names of the verbs mounted.
	fn mounted(world: &mut World) -> Vec<&'static str> {
		let mut names = world
			.query::<&Verb>()
			.iter(world)
			.map(Verb::name)
			.collect::<Vec<_>>();
		names.sort();
		names
	}

	#[beet::test]
	fn lands_whichever_came_first() {
		// the account first
		let mut account_first = world();
		let account = account_first.spawn(BeetmaniaAccount::office()).id();
		let tag = account_first.spawn(product(account, &[], &[])).id();
		account_first.flush();

		// the product first
		let mut product_first = world();
		let account = product_first.spawn_empty().id();
		let late = product_first.spawn(product(account, &[], &[])).id();
		product_first.flush();
		product_first.entity(late).contains::<Songs>().xpect_false();
		product_first
			.entity_mut(account)
			.insert(BeetmaniaAccount::office());
		product_first.flush();

		for (mut world, tag) in [(account_first, tag), (product_first, late)] {
			let songs = world.entity(tag).get::<Songs>().unwrap();
			songs.shop.as_str().xpect_eq("acme");
			songs.receipts.is_some().xpect_true();
			world.entity(tag).contains::<Charts>().xpect_true();
			// reads alone, the product's own only by name, nothing watched
			mounted(&mut world).xpect_eq(vec!["songs/list"]);
			world
				.query::<&ChangeFeed>()
				.iter(&world)
				.count()
				.xpect_eq(0);
		}
	}

	/// An account declared anew lands its products anew, and once.
	#[beet::test]
	fn lands_again_in_place() {
		let mut world = world();
		let account = world.spawn(BeetmaniaAccount::office()).id();
		let tag = world.spawn(product(account, &[], &["songs"])).id();
		world.flush();
		world.entity_mut(account).insert(BeetmaniaAccount {
			shop: "globex".into(),
			..BeetmaniaAccount::office()
		});
		world.flush();
		world
			.entity(tag)
			.get::<Songs>()
			.unwrap()
			.shop
			.as_str()
			.xpect_eq("globex");
		mounted(&mut world).xpect_eq(vec!["songs/list"]);
		// declared anew with other verbs
		world.entity_mut(tag).insert(product(
			account,
			&["songs/add", "beetmania"],
			&["songs"],
		));
		world.flush();
		mounted(&mut world).xpect_eq(vec!["beetmania/charts", "songs/add"]);
		world
			.query::<&ChangeFeed>()
			.iter(&world)
			.count()
			.xpect_eq(1);
	}

	/// A login asks for what is mounted and watched, and no more.
	#[beet::test]
	fn needs_what_it_uses() {
		let mut world = world();
		let account = world.spawn(BeetmaniaAccount::office()).id();
		world.spawn(product(account, &["songs/list"], &["songs"]));
		world.flush();
		world
			.with_state::<VendorAccountQuery, _>(|query| query.scopes(account))
			.xpect_eq(ScopeSet::from_iter(["songs/list", "watch/songs"]));
	}

	/// What a scene misspells is said, and leaves nothing half landed.
	#[beet::test]
	fn a_misspelling_lands_nothing() {
		let mut world = world();
		let account = world.spawn(BeetmaniaAccount::office()).id();
		world.flush();
		for (verbs, watch, offered) in [
			(&["songs/remove"], &[][..], "`songs/add`"),
			(&["songs"], &["albums"][..], "`songs`"),
		] {
			// without its hook, which would raise this in place of answering it
			let tag = world.spawn(UsesVendorAccount(account)).id();
			let mut mount = ProductMount {
				product: "beetmania",
				tag: world.resource::<AsyncWorld>().entity(tag),
				source: MountSource::Account(
					world.get::<VendorAccount>(account).unwrap().clone(),
				),
				secrets: SecretStore::new(EnvSecretStore),
				transport: None,
				declared_tenant: None,
				tenant: default(),
				every: None,
				kept: None,
				offers: default(),
			};
			let declared = product(account, verbs, watch);
			declared.land(&mut mount).unwrap();
			mount
				.apply(
					&mut world,
					tag,
					&declared.verbs,
					&declared.watch,
					Vec::new(),
				)
				.unwrap_err()
				.to_string()
				.xpect_contains(offered);
			world.entity(tag).contains::<Songs>().xpect_false();
			world.entity(tag).contains::<Children>().xpect_false();
		}
	}

	/// A mock counts nothing, so what a vendor allows once a minute is asked of
	/// it at will.
	#[beet::test]
	async fn paces_no_mock() {
		let mut world = world();
		let secrets = SecretStore::new(MemorySecretStore::default());
		secrets
			.overwrite(&SecretRef::new("office"), "key-1", None, None)
			.await
			.unwrap();
		let transport: ApiTransport =
			Arc::new(|_| Box::pin(async { Response::ok().xok() }));
		let root = world
			.spawn((secrets.clone(), VendorTransport(transport)))
			.id();
		let account = world
			.spawn((ChildOf(root), BeetmaniaAccount::office()))
			.id();
		let tag = world.spawn(UsesVendorAccount(account)).id();
		world.flush();
		let mount = ProductMount {
			product: "beetmania",
			tag: world.resource::<AsyncWorld>().entity(tag),
			source: MountSource::Account(
				world.get::<VendorAccount>(account).unwrap().clone(),
			),
			secrets,
			transport: None,
			declared_tenant: None,
			tenant: default(),
			every: None,
			kept: None,
			offers: default(),
		};
		let url = Url::parse("https://api.beet.example").unwrap();
		let client = mount.api(url, Audience::Account, StatusReader).unwrap();
		let client = mount
			.paced(client, Pace {
				at_once: 1,
				per_minute: 1,
				..Pace::UNLIMITED
			})
			.unwrap();
		for _ in 0..3 {
			client
				.send("list songs", Request::get("songs"), Resend::Safe)
				.await
				.unwrap();
		}
	}
}
