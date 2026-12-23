//! [`MockSecrets`], a store where every secret is set.
use super::MockTransport;
use beet::prelude::*;

/// Answers an invented value for any secret nobody has set, so a scene needs
/// none written out.
#[derive(Clone, Default)]
pub(super) struct MockSecrets {
	held: MemorySecretStore,
}

impl MockSecrets {
	pub fn with_value(self, label: &str, value: &str) -> Self {
		Self {
			held: self.held.with_value(&SecretRef::new(label), &value.into()),
		}
	}
}

impl SecretStoreProvider for MockSecrets {
	fn box_clone(&self) -> Box<dyn SecretStoreProvider> {
		Box::new(self.clone())
	}
	fn id(&self) -> &'static str { "mock" }
	fn scope(&self) -> &SecretScope { self.held.scope() }
	fn for_scope(
		&self,
		_scope: &SecretScope,
	) -> Result<Box<dyn SecretStoreProvider>> {
		self.box_clone().xok()
	}
	fn address(&self, secret: &SecretRef) -> SmolStr {
		format!("mock#{}", secret.label()).into()
	}
	fn get(
		&self,
		secret: SecretRef,
	) -> SendBoxedFuture<Result<Option<String>>> {
		let invented =
			format!("{}{}", MockTransport::CREDENTIAL, secret.label());
		let held = self.held.get(secret);
		Box::pin(async move { held.await?.unwrap_or(invented).xsome().xok() })
	}
	fn create(
		&self,
		secret: SecretRef,
		value: SmolStr,
		meta: SecretMeta,
	) -> SendBoxedFuture<Result> {
		self.held.create(secret, value, meta)
	}
	fn overwrite(
		&self,
		secret: SecretRef,
		value: SmolStr,
		meta: SecretMeta,
	) -> SendBoxedFuture<Result> {
		self.held.overwrite(secret, value, meta)
	}
	fn list(&self) -> SendBoxedFuture<Result<Vec<SecretEntry>>> {
		self.held.list()
	}
	fn delete(
		&self,
		secrets: Vec<SecretRef>,
	) -> SendBoxedFuture<Result<Vec<SecretRef>>> {
		self.held.delete(secrets)
	}
	/// Held for real, so a session that rolls may be kept here.
	fn lock(&self, secret: SecretRef) -> SendBoxedFuture<Result<SecretLock>> {
		self.held.lock(secret)
	}
}
