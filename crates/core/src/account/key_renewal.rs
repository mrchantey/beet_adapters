//! [`KeyRenewal`], a key its vendor renews before it lapses.
use crate::prelude::*;
use beet::prelude::*;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

/// How a vendor gives a new key for one that is still good, ie a token lasting
/// 60 days. See [`SignIn::Renewed`].
pub trait KeyRenewal: 'static + Send + Sync {
	/// How long a key is used before it is renewed, well within how long it
	/// lasts.
	fn every(&self) -> Duration;
	/// The key to use in place of `key`, asked for through `transport` where
	/// there is one and of the vendor itself where there is none.
	fn renew(
		&self,
		key: SecretValue,
		transport: Option<ApiTransport>,
	) -> Reply<SecretValue>;
}

/// The [`RequestAuth`] over a key that is renewed.
///
/// - **Pasted as it is.** A key alone is of an unknown age, so it is renewed as
///   it is first used, and is then kept in the same secret with when that was.
/// - **Used while it is good.** A renewal refused, or never answered, leaves
///   the key as it is and is tried again a day later.
/// - **Renewed by one at a time**, under the store's
///   [`lock`](SecretStore::lock).
#[derive(Clone)]
pub(crate) struct RenewedKey {
	secret: StoredSecret,
	placement: KeyPlacement,
	renewal: Arc<dyn KeyRenewal>,
	transport: Option<ApiTransport>,
	state: Arc<Mutex<RenewalState>>,
}

#[derive(Default)]
struct RenewalState {
	is_renewing: bool,
	/// No renewal is tried until then, one having failed.
	resting_until: Option<Timestamp>,
	/// A key no store would keep, beside the one it was given for.
	unkept: Option<(HeldKey, HeldKey)>,
}

/// What the secret holds, a key alone until it is first renewed.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct HeldKey {
	key: SmolStr,
	#[serde(default)]
	renewed: Option<Timestamp>,
}

impl HeldKey {
	fn read(value: &SecretValue) -> Self {
		// whatever is not one of these is a key as it was pasted
		serde_json::from_str(value.expose()).unwrap_or_else(|_| Self {
			key: value.expose().trim().into(),
			renewed: None,
		})
	}

	fn is_due(&self, now: Timestamp, every: Duration) -> bool {
		self.renewed.is_none_or(|renewed| now >= renewed + every)
	}
}

impl RenewedKey {
	/// How long a renewal that failed is left alone.
	const REST: Duration = Duration::from_secs(24 * 60 * 60);

	pub fn new(
		secret: StoredSecret,
		placement: KeyPlacement,
		renewal: Arc<dyn KeyRenewal>,
		transport: Option<ApiTransport>,
	) -> Self {
		Self {
			secret,
			placement,
			renewal,
			transport,
			state: default(),
		}
	}

	fn state(&self) -> MutexGuard<'_, RenewalState> {
		self.state.lock().unwrap_or_else(PoisonError::into_inner)
	}

	/// The key to use now, renewed first where it is time.
	async fn key(&self, now: Timestamp) -> Result<HeldKey> {
		let held = self.held().await?;
		if !held.is_due(now, self.renewal.every()) {
			return held.xok();
		}
		// whoever finds another at it uses the key there is
		{
			let mut state = self.state();
			if state.is_renewing
				|| state.resting_until.is_some_and(|until| now < until)
			{
				return held.xok();
			}
			state.is_renewing = true;
		}
		let turn = RenewalTurn(self.state.clone());
		let renewed = self.renew(now).await;
		drop(turn);
		match renewed {
			Ok(renewed) => renewed.xok(),
			Err(err) => {
				warn!(
					"the key in {} was not renewed, and is used as it is: {err}",
					self.secret.describe()
				);
				self.state().resting_until = Some(now + Self::REST);
				held.xok()
			}
		}
	}

	/// What the store holds, or this process alone.
	async fn held(&self) -> Result<HeldKey> {
		let Some(value) = self.secret.get().await? else {
			bevybail!("{} holds no key", self.secret.describe());
		};
		let stored = HeldKey::read(&value);
		match &self.state().unkept {
			Some((replaced, renewed)) if replaced == &stored => renewed.clone(),
			_ => stored,
		}
		.xok()
	}

	async fn renew(&self, now: Timestamp) -> Result<HeldKey> {
		let store = self.secret.store();
		let _lock = store.lock(self.secret.secret()).await?;
		// another process may have been first
		let held = self.held().await?;
		if !held.is_due(now, self.renewal.every()) {
			return held.xok();
		}
		let key = self
			.renewal
			.renew(held.key.as_str().into(), self.transport.clone())
			.await?;
		let renewed = HeldKey {
			key: key.expose().trim().into(),
			renewed: Some(now),
		};
		if let Err(err) = self.keep(&renewed).await {
			warn!(
				"the renewed key lives in this process alone, since {} would \
				 not keep it ({err}): paste a new one before the old one \
				 lapses",
				self.secret.describe()
			);
			let stored = match self.secret.get().await? {
				Some(value) => HeldKey::read(&value),
				None => held,
			};
			self.state().unkept = Some((stored, renewed.clone()));
		}
		renewed.xok()
	}

	async fn keep(&self, renewed: &HeldKey) -> Result {
		let (store, secret) = (self.secret.store(), self.secret.secret());
		// what is said of the secret stays as it was
		let meta = store.meta(secret).await.ok().flatten().unwrap_or_default();
		store
			.overwrite(
				secret,
				&serde_json::to_string(renewed)?,
				meta.note.as_deref(),
				meta.roll,
			)
			.await
	}
}

/// Ended however a renewal ends, one dropped midway among them.
struct RenewalTurn(Arc<Mutex<RenewalState>>);

impl Drop for RenewalTurn {
	fn drop(&mut self) {
		self.0
			.lock()
			.unwrap_or_else(PoisonError::into_inner)
			.is_renewing = false;
	}
}

impl RequestAuth for RenewedKey {
	fn authorize(&self, request: Request) -> SendBoxedFuture<Result<Request>> {
		let this = self.clone();
		Box::pin(async move {
			let held = this.key(Timestamp::now()).await?;
			this.placement.place(request, &held.key)
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use std::sync::atomic::AtomicUsize;
	use std::sync::atomic::Ordering;

	/// Gives `key-2` for `key-1`, until it `refuses`.
	#[derive(Default)]
	struct Counting {
		asked: AtomicUsize,
		refuses: bool,
	}

	impl KeyRenewal for Arc<Counting> {
		fn every(&self) -> Duration { Duration::from_secs(100) }
		fn renew(
			&self,
			key: SecretValue,
			_: Option<ApiTransport>,
		) -> Reply<SecretValue> {
			let this = self.clone();
			Box::pin(async move {
				this.asked.fetch_add(1, Ordering::Relaxed);
				if this.refuses {
					bevybail!("not yet");
				}
				let number = key
					.expose()
					.strip_prefix("key-")
					.and_then(|number| number.parse::<u32>().ok())
					.ok_or_else(|| bevyhow!("that is no key"))?;
				SecretValue::from(format!("key-{}", number + 1)).xok()
			})
		}
	}

	fn store() -> SecretStore {
		SecretStore::new(
			MemorySecretStore::default()
				.with_value(&SecretRef::new("KEY"), &"key-1\n".into()),
		)
	}

	fn renewed(store: SecretStore, renewal: &Arc<Counting>) -> RenewedKey {
		RenewedKey::new(
			StoredSecret::new(store, SecretRef::new("KEY")),
			KeyPlacement::Bearer,
			Arc::new(renewal.clone()),
			None,
		)
	}

	async fn key(auth: &RenewedKey, at: i64) -> SmolStr {
		auth.key(Timestamp::from_secs(at)).await.unwrap().key
	}

	/// A pasted key is renewed as it is first used, then only once it is due,
	/// by this process or the next.
	#[beet::test]
	async fn renews_a_key_in_its_place() {
		let (store, renewal) = (store(), Arc::<Counting>::default());
		let auth = renewed(store.clone(), &renewal);
		key(&auth, 1_000).await.xpect_eq("key-2");
		key(&auth, 1_099).await.xpect_eq("key-2");
		let next = renewed(store, &renewal);
		key(&next, 1_099).await.xpect_eq("key-2");
		renewal.asked.load(Ordering::Relaxed).xpect_eq(1);
		key(&next, 1_100).await.xpect_eq("key-3");
		key(&auth, 1_101).await.xpect_eq("key-3");
		renewal.asked.load(Ordering::Relaxed).xpect_eq(2);
	}

	/// A key too new to be renewed, ie, is as good as it was.
	#[beet::test]
	async fn a_refusal_leaves_the_key() {
		let renewal = Arc::new(Counting {
			refuses: true,
			..default()
		});
		let auth = renewed(store(), &renewal);
		key(&auth, 1_000).await.xpect_eq("key-1");
		key(&auth, 1_001).await.xpect_eq("key-1");
		renewal.asked.load(Ordering::Relaxed).xpect_eq(1);
		key(&auth, 1_000 + 24 * 60 * 60).await.xpect_eq("key-1");
		renewal.asked.load(Ordering::Relaxed).xpect_eq(2);
	}

	/// The process keeps what its store will not, until another key is pasted.
	#[beet::test]
	async fn holds_what_no_store_keeps() {
		let renewal = Arc::<Counting>::default();
		let auth = renewed(SecretStore::new(ReadOnly(store())), &renewal);
		key(&auth, 1_000).await.xpect_eq("key-2");
		key(&auth, 1_001).await.xpect_eq("key-2");
		renewal.asked.load(Ordering::Relaxed).xpect_eq(1);
		key(&auth, 1_100).await.xpect_eq("key-3");
		key(&auth, 1_101).await.xpect_eq("key-3");
		renewal.asked.load(Ordering::Relaxed).xpect_eq(2);
	}

	/// A store that reads alone.
	struct ReadOnly(SecretStore);

	impl SecretStoreProvider for ReadOnly {
		fn box_clone(&self) -> Box<dyn SecretStoreProvider> {
			Box::new(Self(self.0.clone()))
		}
		fn id(&self) -> &'static str { "read-only" }
		fn scope(&self) -> &SecretScope { self.0.scope() }
		fn for_scope(
			&self,
			_: &SecretScope,
		) -> Result<Box<dyn SecretStoreProvider>> {
			self.box_clone().xok()
		}
		fn address(&self, secret: &SecretRef) -> SmolStr {
			self.0.address(secret)
		}
		fn get(
			&self,
			secret: SecretRef,
		) -> SendBoxedFuture<Result<Option<String>>> {
			let store = self.0.clone();
			Box::pin(async move {
				store
					.get(&secret)
					.await?
					.map(|value| value.expose().to_string())
					.xok()
			})
		}
		fn create(
			&self,
			secret: SecretRef,
			value: SmolStr,
			meta: SecretMeta,
		) -> SendBoxedFuture<Result> {
			self.overwrite(secret, value, meta)
		}
		fn overwrite(
			&self,
			_: SecretRef,
			_: SmolStr,
			_: SecretMeta,
		) -> SendBoxedFuture<Result> {
			Box::pin(async { bevybail!("this store reads alone") })
		}
		fn list(&self) -> SendBoxedFuture<Result<Vec<SecretEntry>>> {
			Box::pin(async { Vec::new().xok() })
		}
		fn delete(
			&self,
			_: Vec<SecretRef>,
		) -> SendBoxedFuture<Result<Vec<SecretRef>>> {
			Box::pin(async { Vec::new().xok() })
		}
	}
}
