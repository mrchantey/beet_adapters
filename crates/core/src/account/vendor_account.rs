//! [`VendorAccount`], one credential with one vendor.
use crate::prelude::*;
use beet::exports::bevy::ecs::lifecycle::HookContext;
use beet::exports::bevy::ecs::world::DeferredWorld;
use beet::prelude::*;
use std::any::Any;
use std::collections::BTreeMap;
use std::sync::Arc;

/// A credential held with one vendor, shared by every product naming it.
///
/// Inserted by the vendor's account tag, whose hook is
/// `#[component(on_insert = VendorAccount::on_insert::<GoogleAccount>)]`. It
/// asks the vendor nothing until it is used, so a scene loads signed out or
/// offline.
#[derive(Clone, Component)]
pub struct VendorAccount {
	provider: Arc<dyn VendorAccountProvider>,
	/// The same tag, for a product that reads a field of it.
	tag: Arc<dyn Any + Send + Sync>,
	secret: StoredSecret,
	credential: Credential,
	transport: Option<ApiTransport>,
}

/// What is held, without asking the vendor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum VendorAccountState {
	/// A key, or a client that trades for its own tokens, `granted` where the
	/// vendor says what it was given.
	Ready {
		granted: Option<ScopeSet>,
	},
	SignedIn {
		granted: Option<ScopeSet>,
		facts: BTreeMap<SmolStr, SmolStr>,
		signed_in_at: Timestamp,
		/// When the session ends if it is not used before, `None` where it
		/// never does.
		idle_until: Option<Timestamp>,
		/// When the session ends however much it is used, `None` where no time is
		/// known.
		ends_at: Option<Timestamp>,
	},
	SignedOut,
}

/// What signing out did.
#[derive(Debug, Clone, PartialEq)]
pub enum VendorSignOut {
	/// The vendor ended the grant.
	Revoked,
	/// Forgotten here, still open there: end it at this page.
	ForgottenOnly { page: Option<Url> },
}

/// What every request of the accounts and products at or beneath it is sent
/// through, in place of the network, ie a mock's. No vendor counts what goes
/// through it, so no client is held to a [`Pace`].
#[derive(Clone, Component)]
pub struct VendorTransport(pub ApiTransport);

/// How an account signs its requests.
#[derive(Clone)]
enum Credential {
	Key(KeyAuth),
	Client(TradedSession),
	Person {
		flow: OAuthFlow,
		session: RolledSession,
		methods: Vec<SignInMethod>,
		scopes: ScopeSet,
	},
	Custom(Arc<dyn RequestAuth>),
}

impl VendorAccount {
	/// The hook of every account tag, as `BlobStore::on_insert` is a store's.
	pub fn on_insert<T: Component + Clone + VendorAccountProvider>(
		mut world: DeferredWorld,
		cx: HookContext,
	) {
		// once its ancestors are there, the store its secret is in among them
		world.commands().queue(move |world: &mut World| {
			if let Err(err) = Self::land::<T>(world, cx.entity) {
				world.handle_command_error::<T>(err);
			}
		});
	}

	pub fn name(&self) -> &str { self.provider.name() }
	/// The vendor, ie `google`.
	pub fn vendor(&self) -> &'static str { self.provider.vendor() }
	/// Where its key, pair or session is kept.
	pub fn secret(&self) -> &StoredSecret { &self.secret }
	/// The name of the secret webhooks are signed with, where the vendor issues
	/// one.
	pub fn hook_secret(&self) -> Option<&SmolStr> {
		self.provider.hook_secret()
	}

	pub fn supports(&self, ability: VendorAccountAbility) -> bool {
		match (ability, &self.credential) {
			(VendorAccountAbility::Tenants, _) => self.provider.has_tenants(),
			(
				VendorAccountAbility::GrantedScopes,
				Credential::Client(_) | Credential::Person { .. },
			) => true,
			(VendorAccountAbility::Revoke, Credential::Person { flow, .. }) => {
				flow.client().revoke.is_some()
			}
			(ability, Credential::Person { methods, .. }) => {
				methods.iter().any(|method| method.ability() == ability)
			}
			_ => false,
		}
	}

	/// What authorizes a request to `audience`, refreshing as needed.
	pub fn auth(&self, audience: Audience) -> Arc<dyn RequestAuth> {
		let own: Arc<dyn RequestAuth> = match &self.credential {
			Credential::Key(key) => Arc::new(key.clone()),
			Credential::Client(session) => Arc::new(session.clone()),
			Credential::Person { session, .. } => Arc::new(session.clone()),
			Credential::Custom(auth) => auth.clone(),
		};
		self.provider.audience(
			Arc::new(AccountAuth {
				account: self.provider.name().clone(),
				own,
			}),
			audience,
		)
	}

	/// What is held, without asking the vendor.
	pub async fn state(&self) -> Result<VendorAccountState> {
		let Credential::Person { flow, session, .. } = &self.credential else {
			return match self.secret.get().await? {
				Some(_) => VendorAccountState::Ready { granted: None },
				None => VendorAccountState::SignedOut,
			}
			.xok();
		};
		let Some(session) = session.session().await? else {
			return VendorAccountState::SignedOut.xok();
		};
		let signed_in_at = session.tokens.signed_in_at();
		// each use leaves a token lapsing after it, so this is never early
		let used = session.tokens.expires_at().unwrap_or(signed_in_at);
		VendorAccountState::SignedIn {
			granted: session.granted,
			facts: session.facts,
			signed_in_at,
			idle_until: flow.client().idle.map(|idle| used + idle),
			ends_at: self
				.provider
				.session_lasts()
				.map(|lasts| signed_in_at + lasts),
		}
		.xok()
	}

	/// Who the vendor says this is, proving the credential works.
	pub async fn check(&self) -> Result<VendorAccountIdentity> {
		self.provider.identity(self.api()?).await
	}

	/// Everything the grant reaches that a product must choose among, empty
	/// where there is nothing to choose.
	pub async fn tenants(&self) -> Result<Vec<Tenant>> {
		if !self.provider.has_tenants() {
			return Vec::new().xok();
		}
		let facts = match &self.credential {
			Credential::Person { .. } => self.session().await?.facts,
			Credential::Client(session) => session.session().await?.facts,
			Credential::Key(_) | Credential::Custom(_) => default(),
		};
		self.provider.tenants(self.api()?, facts).await
	}

	/// `declared`, or the only tenant there is.
	///
	/// # Errors
	/// Errors with a [`VendorAccountError`] listing those the grant reaches.
	pub async fn tenant(&self, declared: Option<&str>) -> Result<Tenant> {
		Tenant::choose(self.tenants().await?, declared)?.xok()
	}

	/// Refuse before a request the grant is known not to cover.
	///
	/// # Errors
	/// Errors with [`VendorAccountError::ScopeMissing`], or
	/// [`SignedOut`](VendorAccountError::SignedOut) where a person must sign in
	/// first.
	pub async fn require(&self, need: &ScopeNeed) -> Result {
		let granted = match &self.credential {
			Credential::Person { .. } => self.session().await?.granted,
			// nothing to check, so no tokens are traded for
			_ if need.any_of.is_empty() => None,
			Credential::Client(session) => session.session().await?.granted,
			Credential::Key(_) | Credential::Custom(_) => None,
		};
		match (granted, need.any_of.first()) {
			(Some(granted), Some(narrowest)) if !need.is_met(&granted) => {
				Err(VendorAccountError::ScopeMissing {
					account: self.provider.name().clone(),
					missing: narrowest.missing_from(&granted),
				}
				.into())
			}
			_ => OK,
		}
	}

	/// Ask a person for `scopes` and what signing in itself needs, keeping the
	/// session they grant.
	///
	/// # Errors
	/// Errors before anybody is asked where the account signs nobody in, has
	/// not got `method`, or keeps its secret where a session that rolls would
	/// be lost.
	pub async fn sign_in(
		&self,
		world: &AsyncWorld,
		scopes: ScopeSet,
		method: SignInMethod,
	) -> Result<VendorAccountState> {
		let name = self.name();
		let Credential::Person {
			flow,
			session,
			methods,
			scopes: own,
		} = &self.credential
		else {
			bevybail!(
				"`{name}` signs nobody in: its secret is {}, which \
				 `secrets/set` writes",
				self.secret.describe()
			);
		};
		if !methods.contains(&method) {
			bevybail!(
				"`{name}` does not sign in by `{}`, only by {}",
				method.as_str(),
				methods
					.iter()
					.map(|method| format!("`{}`", method.as_str()))
					.collect::<Vec<_>>()
					.join(", ")
			);
		}
		if matches!(flow.client().refresh, RefreshRule::Rolls { .. })
			&& !self.is_lockable().await?
		{
			return Err(VendorAccountError::SessionNotKept {
				store: self.secret.store().describe().into(),
			}
			.into());
		}
		let scopes = scopes.union(own);
		let granted = match method {
			SignInMethod::Loopback => {
				Self::sign_in_loopback(flow, world, &scopes).await
			}
			SignInMethod::DeviceGrant => flow.sign_in_device(&scopes).await,
			SignInMethod::PastedRedirect => flow.sign_in_pasted(&scopes).await,
		}?;
		session.keep(granted).await?;
		self.state().await
	}

	/// The first way it offers to sign in, `None` where nobody does.
	pub fn sign_in_method(&self) -> Option<SignInMethod> {
		match &self.credential {
			Credential::Person { methods, .. } => methods.first().copied(),
			_ => None,
		}
	}

	/// Forget the session, ending the grant where the vendor can.
	///
	/// # Errors
	/// Errors for a key or a client's own secret, which is its user's to remove.
	pub async fn sign_out(&self) -> Result<VendorSignOut> {
		let Credential::Person { session, .. } = &self.credential else {
			bevybail!(
				"`{}` holds no session: remove {} to end its use here",
				self.name(),
				self.secret.describe()
			);
		};
		match session.sign_out().await? {
			true => VendorSignOut::Revoked,
			false => VendorSignOut::ForgottenOnly {
				page: self.provider.grants_page(),
			},
		}
		.xok()
	}

	/// The account's own tag, `None` where it is another vendor's.
	pub(crate) fn tag<T: 'static + Clone>(&self) -> Option<T> {
		self.tag.downcast_ref::<T>().cloned()
	}

	/// `client`, sent through the account's own transport where it has one.
	pub(crate) fn transported(&self, client: ApiClient) -> ApiClient {
		match &self.transport {
			Some(transport) => client.with_transport(transport.clone()),
			None => client,
		}
	}

	/// Whether it has a transport of its own, see [`VendorTransport`].
	pub(crate) fn is_transported(&self) -> bool { self.transport.is_some() }

	/// Read the tag, and land every product waiting on it.
	fn land<T: Component + Clone + VendorAccountProvider>(
		world: &mut World,
		entity: Entity,
	) -> Result {
		// gone again before this ran
		let Some(tag) = world
			.get_entity(entity)
			.ok()
			.and_then(|entity| entity.get::<T>())
			.cloned()
		else {
			return OK;
		};
		let transport = VendorTransport::nearest(world, entity);
		// a declaration naming it answers first, ie a deploy's
		// `<SecretBlock/>`, its absence here being signed out
		let declared = StoredSecret::nearest(world, entity, tag.secret());
		let secret = StoredSecret::new(
			declared.store().clone(),
			declared.secret().clone(),
		);
		let account = Self::new(
			tag.clone(),
			secret,
			nearest_secrets(world, entity),
			transport,
		)?;
		world.entity_mut(entity).insert(account);
		ProductLanding::land_products(world, entity);
		OK
	}

	fn new<T: Clone + VendorAccountProvider>(
		tag: T,
		secret: StoredSecret,
		secrets: SecretStore,
		transport: Option<ApiTransport>,
	) -> Result<Self> {
		let flow = |client: OAuthClient| {
			let flow = OAuthFlow::new(client);
			match &transport {
				Some(transport) => flow.with_transport(transport.clone()),
				None => flow,
			}
		};
		let credential = match tag.sign_in(&secrets)? {
			VendorSignIn::Key(placement) => Credential::Key(KeyAuth {
				secret: secret.clone(),
				placement,
			}),
			VendorSignIn::Client { client, scopes } => {
				Credential::Client(TradedSession::new(flow(client), scopes))
			}
			VendorSignIn::Person {
				client,
				methods,
				scopes,
			} => {
				let flow = flow(client);
				Credential::Person {
					session: RolledSession::new(flow.clone(), secret.clone()),
					flow,
					methods,
					scopes,
				}
			}
			VendorSignIn::Traded(trade) => {
				let api = tag.api(Arc::new(NoAuth))?;
				let api = match &transport {
					Some(transport) => api.with_transport(transport.clone()),
					None => api,
				};
				Credential::Custom(Arc::new(TradedAuth::new(trade, api)))
			}
			VendorSignIn::Custom(auth) => Credential::Custom(auth),
		};
		let tag = Arc::new(tag);
		Self {
			provider: tag.clone(),
			tag,
			secret,
			credential,
			transport,
		}
		.xok()
	}

	/// The client the vendor's own calls are sent by.
	fn api(&self) -> Result<ApiClient> {
		let client = self.provider.api(self.auth(Audience::Account))?;
		self.transported(client).xok()
	}

	/// The session a person's sign in granted.
	async fn session(&self) -> Result<OAuthSession> {
		let Credential::Person { session, .. } = &self.credential else {
			bevybail!("`{}` signs nobody in", self.name());
		};
		session.session().await?.ok_or_else(|| {
			VendorAccountError::SignedOut {
				account: self.provider.name().clone(),
			}
			.into()
		})
	}

	/// Whether the store keeps two holders from refreshing at once.
	async fn is_lockable(&self) -> Result<bool> {
		self.secret
			.store()
			.lock(self.secret.secret())
			.await?
			.is_held()
			.xok()
	}

	#[cfg(not(target_arch = "wasm32"))]
	async fn sign_in_loopback(
		flow: &OAuthFlow,
		world: &AsyncWorld,
		scopes: &ScopeSet,
	) -> Result<OAuthSession> {
		flow.sign_in_loopback(world, scopes).await
	}

	#[cfg(target_arch = "wasm32")]
	async fn sign_in_loopback(
		_flow: &OAuthFlow,
		_world: &AsyncWorld,
		_scopes: &ScopeSet,
	) -> Result<OAuthSession> {
		bevybail!("a page receives no redirect: sign in natively")
	}
}

impl core::fmt::Debug for VendorAccount {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		f.debug_struct("VendorAccount")
			.field("vendor", &self.vendor())
			.field("name", &self.name())
			.field("secret", &self.secret.describe())
			.finish_non_exhaustive()
	}
}

impl VendorTransport {
	/// The nearest at or above `entity`.
	pub(crate) fn nearest(
		world: &mut World,
		entity: Entity,
	) -> Option<ApiTransport> {
		world.with_state::<AncestorQuery<&Self>, _>(|transports| {
			transports
				.get(entity)
				.ok()
				.map(|transport| transport.0.clone())
		})
	}
}

/// The store nearest `entity`, else the launch's environment, as
/// [`StoredSecret::nearest`] finds it.
pub(crate) fn nearest_secrets(
	world: &mut World,
	entity: Entity,
) -> SecretStore {
	world
		.with_state::<AncestorQuery<&SecretStore>, _>(|stores| {
			stores.get(entity).ok().cloned()
		})
		.unwrap_or_else(|| SecretStore::new(EnvSecretStore))
}

/// An account's credential, saying which account must sign in again.
struct AccountAuth {
	account: SmolStr,
	own: Arc<dyn RequestAuth>,
}

impl AccountAuth {
	fn named(account: &SmolStr, err: BevyError) -> BevyError {
		match OAuthSessionError::is_signed_out(&err) {
			true => VendorAccountError::SignedOut {
				account: account.clone(),
			}
			.into(),
			false => err,
		}
	}
}

impl RequestAuth for AccountAuth {
	fn authorize(&self, request: Request) -> SendBoxedFuture<Result<Request>> {
		let (account, own) = (self.account.clone(), self.own.clone());
		Box::pin(async move {
			own.authorize(request)
				.await
				.map_err(|err| Self::named(&account, err))
		})
	}

	fn recover(&self, failure: &AuthFailure) -> SendBoxedFuture<Result<bool>> {
		let (account, own) = (self.account.clone(), self.own.clone());
		let failure = failure.clone();
		Box::pin(async move {
			own.recover(&failure)
				.await
				.map_err(|err| Self::named(&account, err))
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// An account of either kind, by `client_id`.
	#[derive(Debug, Clone, Component)]
	#[component(on_insert = VendorAccount::on_insert::<BeetmaniaAccount>)]
	struct BeetmaniaAccount {
		name: SmolStr,
		secret: SmolStr,
		client_id: Option<SmolStr>,
	}

	impl BeetmaniaAccount {
		fn key() -> Self {
			Self {
				name: "office".into(),
				secret: "BEETMANIA".into(),
				client_id: None,
			}
		}
		fn person() -> Self {
			Self {
				client_id: Some("client-1".into()),
				..Self::key()
			}
		}
		fn client(client_id: &SmolStr) -> OAuthClient {
			OAuthClient {
				client_id: client_id.clone(),
				client_auth: ClientAuth::Public,
				authorize: Url::parse("https://beet.example/authorize")
					.unwrap()
					.xsome(),
				token: Url::parse("https://beet.example/token").unwrap(),
				revoke: None,
				device: None,
				refresh: RefreshRule::Rolls {
					grace: Duration::ZERO,
				},
				idle: Some(Duration::from_secs(60)),
				pkce: PkceUse::S256,
				redirect: default(),
				authorize_params: default(),
				json_body: false,
				placement: KeyPlacement::Bearer,
				facts: default(),
				dialect: default(),
			}
		}
	}

	impl VendorAccountProvider for BeetmaniaAccount {
		fn vendor(&self) -> &'static str { "beetmania" }
		fn name(&self) -> &SmolStr { &self.name }
		fn secret(&self) -> &SmolStr { &self.secret }
		fn sign_in(&self, _secrets: &SecretStore) -> Result<VendorSignIn> {
			match &self.client_id {
				None => VendorSignIn::Key(KeyPlacement::Bearer),
				Some(client_id) => VendorSignIn::Person {
					client: Self::client(client_id),
					methods: vec![SignInMethod::PastedRedirect],
					scopes: ScopeSet::parse("offline"),
				},
			}
			.xok()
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
		/// Answers the credential it was sent.
		fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
			Box::pin(async move {
				let id = api
					.send("me", Request::get("me"), Resend::Safe)
					.await?
					.json::<SmolStr>()?;
				VendorAccountIdentity {
					id: Some(id),
					name: None,
				}
				.xok()
			})
		}
		fn has_tenants(&self) -> bool { true }
		fn tenants(
			&self,
			_api: ApiClient,
			_facts: BTreeMap<SmolStr, SmolStr>,
		) -> Reply<Vec<Tenant>> {
			Box::pin(async {
				vec![Tenant {
					id: "1".into(),
					name: "Acme".into(),
				}]
				.xok()
			})
		}
	}

	/// `account` landed over `secrets`, a vendor answering what it was sent.
	fn landed(
		account: BeetmaniaAccount,
		secrets: SecretStore,
	) -> VendorAccount {
		let mut world = AsyncPlugin.into_world();
		let transport: ApiTransport = Arc::new(|request| {
			Box::pin(async move {
				let sent = request
					.headers()
					.first_raw("authorization")
					.unwrap_or_default()
					.to_string();
				Response::with_json(&sent)
			})
		});
		let root = world.spawn((secrets, VendorTransport(transport))).id();
		let entity = world.spawn((ChildOf(root), account)).id();
		world.flush();
		world.entity(entity).get::<VendorAccount>().unwrap().clone()
	}

	/// A store holding `value`.
	async fn holding(value: &str) -> SecretStore {
		let store = SecretStore::new(MemorySecretStore::default());
		store
			.overwrite(&SecretRef::new("BEETMANIA"), value, None, None)
			.await
			.unwrap();
		store
	}

	/// A session granted `scopes`.
	async fn signed_in(scopes: Option<&str>) -> SecretStore {
		let session = OAuthSession {
			client_id: "client-1".into(),
			tokens: OAuthTokens::signed_in(
				"access-1",
				None,
				None,
				Timestamp::from_secs(100),
			),
			granted: scopes.map(ScopeSet::parse),
			facts: default(),
		};
		holding(&json_ext::to_string(&session).unwrap()).await
	}

	fn need(scope: &str) -> ScopeNeed {
		ScopeNeed {
			used_by: "mail/list",
			any_of: vec![ScopeSet::parse(scope)],
		}
	}

	#[beet::test]
	async fn signs_with_its_key() {
		let account = landed(BeetmaniaAccount::key(), holding("key-1").await);
		account
			.state()
			.await
			.unwrap()
			.xpect_eq(VendorAccountState::Ready { granted: None });
		account
			.check()
			.await
			.unwrap()
			.id
			.xpect_eq(Some("Bearer key-1".into()));
		// a key's vendor names no scopes, so nothing is known to be missing
		account.require(&need("mail")).await.unwrap();
		account.tenant(None).await.unwrap().name.xpect_eq("Acme");
		account.sign_out().await.is_err().xpect_true();
		account
			.supports(VendorAccountAbility::GrantedScopes)
			.xpect_false();
	}

	/// A key a deploy declares is read where the deploy put it.
	#[beet::test]
	async fn reads_a_declared_key() {
		let mut world = AsyncPlugin.into_world();
		let declared = StoredSecret::new(
			holding("key-1").await,
			SecretRef::new("BEETMANIA"),
		);
		let elsewhere = SecretStore::new(MemorySecretStore::default());
		let stack = world.spawn(elsewhere).id();
		world.spawn((
			ChildOf(stack),
			SecretName(BeetmaniaAccount::key().secret),
			declared,
		));
		let entity =
			world.spawn((ChildOf(stack), BeetmaniaAccount::key())).id();
		world.flush();
		let account =
			world.entity(entity).get::<VendorAccount>().unwrap().clone();
		account
			.state()
			.await
			.unwrap()
			.xpect_eq(VendorAccountState::Ready { granted: None });
	}

	#[beet::test]
	async fn refuses_a_scope_never_granted() {
		let account =
			landed(BeetmaniaAccount::person(), signed_in(Some("mail")).await);
		account.require(&need("mail")).await.unwrap();
		account
			.require(&need("calendar"))
			.await
			.unwrap_err()
			.downcast_ref::<VendorAccountError>()
			.unwrap()
			.clone()
			.xpect_eq(VendorAccountError::ScopeMissing {
				account: "office".into(),
				missing: ScopeSet::parse("calendar"),
			});
		// a vendor that does not say is asked
		landed(BeetmaniaAccount::person(), signed_in(None).await)
			.require(&need("calendar"))
			.await
			.unwrap();
		// unused since the sign in, it ends a minute later
		let VendorAccountState::SignedIn { idle_until, .. } =
			account.state().await.unwrap()
		else {
			panic!("the account is signed in");
		};
		idle_until.xpect_eq(Some(Timestamp::from_secs(160)));
	}

	#[beet::test]
	async fn signed_out_names_the_command() {
		let account = landed(
			BeetmaniaAccount::person(),
			SecretStore::new(MemorySecretStore::default()),
		);
		account
			.state()
			.await
			.unwrap()
			.xpect_eq(VendorAccountState::SignedOut);
		for err in [
			account.require(&need("mail")).await.unwrap_err(),
			account.check().await.unwrap_err(),
		] {
			err.to_string().xpect_contains("accounts/login office");
		}
	}

	/// Forgetting a session the vendor cannot end says so.
	#[beet::test]
	async fn signs_out() {
		let account = landed(BeetmaniaAccount::person(), signed_in(None).await);
		account
			.sign_out()
			.await
			.unwrap()
			.xpect_eq(VendorSignOut::ForgottenOnly { page: None });
		account
			.state()
			.await
			.unwrap()
			.xpect_eq(VendorAccountState::SignedOut);
	}

	/// Nobody is asked where what they grant would be lost.
	#[beet::test]
	async fn asks_nobody_in_vain() {
		let world = AsyncPlugin.into_world();
		let world = world.resource::<AsyncWorld>().clone();
		let sign_in = async |account: &VendorAccount, method| {
			account
				.sign_in(&world, default(), method)
				.await
				.unwrap_err()
				.to_string()
		};
		let unlocked = landed(
			BeetmaniaAccount::person(),
			SecretStore::new(EnvSecretStore),
		);
		sign_in(&unlocked, SignInMethod::PastedRedirect)
			.await
			.xpect_contains("cannot hold a session that rolls");
		sign_in(&unlocked, SignInMethod::Loopback)
			.await
			.xpect_contains("`pasted-redirect`");
		let key = landed(BeetmaniaAccount::key(), holding("key-1").await);
		sign_in(&key, SignInMethod::PastedRedirect)
			.await
			.xpect_contains("secrets/set");
	}
}
