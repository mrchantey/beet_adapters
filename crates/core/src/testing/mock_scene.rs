//! [`MockScene`], a scene running over its mock.
use super::*;
use crate::prelude::*;
use beet::exports::futures_lite::FutureExt;
use beet::prelude::*;
use std::panic::AssertUnwindSafe;

/// A scene running over its mock, for as long as
/// [`MockTransport::run`] does.
#[derive(Clone)]
pub struct MockScene {
	world: AsyncWorld,
	root: Entity,
	pub mock: MockTransport,
}

/// How each load in a scene that ended asked its process to exit, kept from
/// that process: it is the suite's own, which would end there and fail.
#[derive(Default, Resource)]
struct MockExits(Vec<AppExit>);

impl MockExits {
	fn keep(mut kept: ResMut<Self>, mut exits: ResMut<Messages<AppExit>>) {
		if !exits.is_empty() {
			kept.0.extend(exits.drain());
		}
	}
}

impl MockScene {
	pub fn world(&self) -> AsyncWorld { self.world.clone() }

	/// The one handle of a contract in it.
	///
	/// # Errors
	/// Errors where no product in it lands one, or several do.
	pub async fn handle<T: Contract>(&self) -> Result<T> {
		self.only::<T>(T::PREFIX, |_| true).await
	}

	/// The one feed of `resource` in it.
	///
	/// # Errors
	/// Errors where no product in it watches one, or several do.
	pub async fn feed(&self, resource: &str) -> Result<ChangeFeed> {
		let resource = SmolStr::new(resource);
		let name = format!("a feed of {resource}");
		self.only::<ChangeFeed>(&name, move |feed| feed.resource() == resource)
			.await
	}

	/// The one hook in it.
	///
	/// # Errors
	/// Errors where no product in it lands one, or several do.
	pub async fn hook(&self) -> Result<ProductHook> {
		self.only::<ProductHook>("a hook", |_| true).await
	}

	/// What the one product in it lands for verbs of its own, by
	/// [`ProductMount::own`].
	///
	/// # Errors
	/// Errors where no product in it lands one, or several do.
	pub async fn own<T: Component + Clone>(&self) -> Result<T> {
		self.only::<T>(&TypeName::of::<T>().to_string(), |_| true)
			.await
	}

	/// How each load in it that ended asked its process to exit.
	pub(super) async fn exits(&self) -> Vec<AppExit> {
		self.world
			.with(|world| world.resource::<MockExits>().0.clone())
			.await
	}

	/// The tabs of its browser.
	pub(super) async fn pages(&self) -> Result<Vec<Page>> {
		self.world
			.with(|world| {
				world
					.query::<&Page>()
					.iter(world)
					.cloned()
					.collect::<Vec<_>>()
			})
			.await
			.xok()
	}

	/// The tables of its package, where receipts and feeds keep their rows.
	pub async fn tables(&self) -> Result<TableStore> {
		self.world
			.entity(self.root)
			.get_cloned::<TableStore>()
			.await
	}

	/// Clear every row that will have lapsed `later`.
	pub async fn pass_time(&self, later: Duration) -> Result {
		KeptRows::pass_time(&self.tables().await?, later).await
	}

	/// The router above its feed of `posts`, holding the thread `markup`, which
	/// an example ships as `templates/VendorThread.bsx`, its model scripted to
	/// say again what it was told.
	///
	/// # Errors
	/// Errors where no product in it watches `posts`, or none is in a router.
	pub async fn scripted_thread(&self, markup: &str) -> Result<AsyncEntity> {
		let tag = self.feed("posts").await?.tag().clone();
		let router = tag
			.with_state::<AncestorQuery<Entity, With<Router>>, _>(
				|entity, routers| routers.get(entity),
			)
			.await??;
		let package = self.world.with(PackageStore::get).await?;
		package
			.insert(
				&fwd_path!("templates/VendorThread.bsx"),
				markup.replace(
					"ModelStreamer{provider:OpenAi}",
					"MockPostStreamer",
				),
			)
			.await?;
		// its threads kept in the scene's tables, as an entry would declare
		self.world
			.spawn((ChildOf(self.root), DocFolder {
				path: fwd_path!("threads"),
				store: Some(self.root),
				partition: DocPartition::Child,
				backup: Duration::ZERO,
				..default()
			}))
			.await;
		let router = self.world.entity(router);
		router
			.insert(
				LinkedPackage::compile_documents(&self.world, &package).await?,
			)
			.await?;
		router.xok()
	}

	/// The app is no task of its own, since bevy's local pool runs whatever is
	/// ready before going on, and an app always is.
	pub(super) async fn run<T, Fut>(
		mock: MockTransport,
		scene: &str,
		test: impl 'static + FnOnce(Self) -> Fut,
	) -> Result<T>
	where
		T: 'static,
		Fut: 'static + Future<Output = Result<T>>,
	{
		// 1. an app of the adapter's own tags
		let mut app = App::new();
		app.add_plugins(BeetPlugins)
			.install_types::<AdaptersCorePlugin>();
		mock.install(&mut app);
		app.init_resource::<MockExits>()
			.add_systems(Last, MockExits::keep.before(AppExitSet));
		app.init();
		// 2. what stands above the scene, there before any of it lands
		let secrets = mock
			.secrets
			.iter()
			.fold(MockSecrets::default(), |secrets, (name, value)| {
				secrets.with_value(name, value)
			});
		let world = app.world_mut();
		let root = world
			.spawn((
				PackageStore::root(BlobStore::temp()),
				SecretStore::new(secrets),
				TableStore::new(InMemoryTableStore::new()),
				PackageTableStore,
				mock.clone(),
			))
			.id();
		world.flush();
		// 3. the scene
		let body = BsxParser::body(world, scene)?;
		let child = world.spawn(ChildOf(root)).id();
		world.entity_mut(child).insert_template(body)?;
		world.with_state::<UnregisteredQuery, _>(|query| query.refuse(root))?;
		world.flush();
		// 4. everybody signed in, before anything runs
		let accounts = world
			.query::<&VendorAccount>()
			.iter(world)
			.cloned()
			.collect::<Vec<_>>();
		for account in &accounts {
			Self::sign_in(&mock, account).await?;
		}
		// 5. the test, a task of this world's, which is updated until it is
		// done. An assertion of it that fails is raised here, since nobody
		// would hear of it from a task and the world would be updated for ever
		let answer = world
			.run_async_local_then(move |world| {
				AssertUnwindSafe(test(Self { world, root, mock }))
					.catch_unwind()
			})
			.await;
		match answer {
			Ok(answer) => answer,
			Err(panic) => std::panic::resume_unwind(panic),
		}
	}

	/// Write the session a person would have been granted, a key's being
	/// invented by the store.
	async fn sign_in(mock: &MockTransport, account: &VendorAccount) -> Result {
		if account.sign_in_method().is_none() {
			return OK;
		}
		let session = |client_id: SmolStr| OAuthSession {
			client_id,
			tokens: OAuthTokens::signed_in(
				format!("{}access-0", MockTransport::CREDENTIAL),
				Some(format!("{}refresh-0", MockTransport::CREDENTIAL).into()),
				None,
				Timestamp::now(),
			),
			// what no server says is never found to be missing
			granted: None,
			facts: mock.facts.clone(),
		};
		// a session names its client, which only refusing another's tells
		Self::keep(account, session("nobody".into())).await?;
		let client_id = match account.state().await {
			Ok(_) => return OK,
			Err(err) => match err.downcast_ref::<OAuthSessionError>() {
				Some(OAuthSessionError::AnotherClient {
					client_id, ..
				}) => client_id.clone(),
				_ => return Err(err),
			},
		};
		Self::keep(account, session(client_id)).await
	}

	async fn keep(account: &VendorAccount, session: OAuthSession) -> Result {
		let secret = account.secret();
		secret
			.store()
			.overwrite(
				secret.secret(),
				&json_ext::to_string(&session)?,
				None,
				None,
			)
			.await
	}

	/// The one `T` beneath the scene's root that `fits`.
	async fn only<T: Component + Clone>(
		&self,
		name: &str,
		fits: impl 'static + Send + Fn(&T) -> bool,
	) -> Result<T> {
		let mut found = self
			.world
			.entity(self.root)
			.with_state::<(Query<(Entity, &T)>, Query<&ChildOf>), _>(
				move |root, (found, parents)| {
					found
						.iter()
						.filter(|(entity, item)| {
							fits(item)
								&& parents
									.iter_ancestors(*entity)
									.any(|above| above == root)
						})
						.map(|(_, item)| item.clone())
						.collect::<Vec<_>>()
				},
			)
			.await?;
		match found.len() {
			1 => found.remove(0).xok(),
			0 => bevybail!("no product in the scene lands `{name}`"),
			count => bevybail!("{count} products in the scene land `{name}`"),
		}
	}
}
