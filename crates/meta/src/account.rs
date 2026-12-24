//! [`MetaAccount`], the sign in every Meta product shares.
#[cfg(feature = "instagram")]
use crate::graph::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// An access token of the Graph API, from an app its user made: a Page's own
/// token, or a system user's for Instagram and WhatsApp. A Page each has an
/// account each.
///
/// ```bsx
/// <MetaAccount bx:ref="garden" name="garden" secret="GARDEN_PAGE"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<MetaAccount>)]
pub struct MetaAccount {
	pub name: SmolStr,
	/// The name of the secret holding the access token.
	pub secret: SmolStr,
	/// The name of the secret holding the app's own secret. Meta signs its
	/// webhooks with it, and an app set to `Require App Secret` refuses a
	/// request not proven with it, so each is where it is given.
	#[reflect(default)]
	pub app_secret: Option<SmolStr>,
	/// The app's id, beside its secret in the dashboard. With both a product
	/// may have Meta post to it, by `changes/register`.
	#[reflect(default)]
	pub app_id: Option<SmolStr>,
}

impl MetaAccount {
	/// The Graph API, by the version every product here is written to.
	pub(crate) const BASE: &'static str = "https://graph.facebook.com/v27.0";
}

impl VendorAccountProvider for MetaAccount {
	fn vendor(&self) -> &'static str { "meta" }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }
	fn hook_secret(&self) -> Option<&SmolStr> { self.app_secret.as_ref() }

	fn sign_in(&self, secrets: &SecretStore) -> Result<VendorSignIn> {
		let Some(app_secret) = &self.app_secret else {
			return VendorSignIn::Key(KeyPlacement::Bearer).xok();
		};
		let stored = |name: &SmolStr| {
			StoredSecret::new(secrets.clone(), SecretRef::new(name.clone()))
		};
		VendorSignIn::Custom(Arc::new(ProvenKey {
			key: KeyAuth {
				secret: stored(&self.secret),
				placement: KeyPlacement::Bearer,
			},
			app_secret: stored(app_secret),
		}))
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new("meta", Url::parse(Self::BASE)?, auth, MetaReader).xok()
	}

	/// `/me` is whatever the token is of, a Page or a system user
	/// ([Overview](https://developers.facebook.com/docs/graph-api/overview#me)).
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		#[derive(Deserialize)]
		struct Me {
			id: SmolStr,
			name: Option<SmolStr>,
		}
		Box::pin(async move {
			let request = Request::get("me").with_param("fields", "id,name");
			let me = api
				.send("get me", request, Resend::Safe)
				.await?
				.json::<Me>()?;
			VendorAccountIdentity {
				id: Some(me.id),
				name: me.name,
			}
			.xok()
		})
	}

	/// The Instagram accounts shared with a system user, which an
	/// [`Instagram`] chooses among
	/// ([Assigned Instagram accounts](https://developers.facebook.com/docs/graph-api/reference/user/assigned_instagram_accounts)).
	#[cfg(feature = "instagram")]
	fn has_tenants(&self) -> bool { true }
	#[cfg(feature = "instagram")]
	fn tenants(
		&self,
		api: ApiClient,
		_: BTreeMap<SmolStr, SmolStr>,
	) -> Reply<Vec<Tenant>> {
		#[derive(Deserialize)]
		struct Assigned {
			id: SmolStr,
			username: Option<SmolStr>,
		}
		Box::pin(async move {
			let mut tenants = Vec::new();
			let mut cursor = None::<PageCursor>;
			loop {
				let mut request =
					Request::get("me/assigned_instagram_accounts")
						.with_param("fields", "id,username");
				if let Some(cursor) = &cursor {
					request = request.with_param("after", cursor.as_str());
				}
				let page = api
					.send("list instagram accounts", request, Resend::Safe)
					.await?
					.json::<GraphPage<Assigned>>()?
					.paged(Ok)?;
				tenants.extend(page.items.into_iter().map(|held| Tenant {
					name: held.username.unwrap_or_else(|| held.id.clone()),
					id: held.id,
				}));
				cursor = page.next;
				if cursor.is_none() {
					return tenants.xok();
				}
			}
		})
	}
}

/// An access token, and the proof that whoever sends it holds the app's secret
/// too ([Secure requests](https://developers.facebook.com/docs/graph-api/guides/secure-requests)).
#[derive(Clone)]
struct ProvenKey {
	key: KeyAuth,
	app_secret: StoredSecret,
}

impl ProvenKey {
	/// The hex HMAC-SHA256 of the token, keyed with the app's secret.
	fn proof(token: &SecretValue, app_secret: &SecretValue) -> String {
		digest_ext::to_hex(&HmacSha256::sign(
			app_secret.expose().trim().as_bytes(),
			token.expose().trim().as_bytes(),
		))
	}
}

impl RequestAuth for ProvenKey {
	fn authorize(&self, request: Request) -> SendBoxedFuture<Result<Request>> {
		let this = self.clone();
		Box::pin(async move {
			let held = async |secret: &StoredSecret| {
				secret.get().await?.ok_or_else(|| {
					bevyhow!("{} holds no secret", secret.describe())
				})
			};
			let proof = Self::proof(
				&held(&this.key.secret).await?,
				&held(&this.app_secret).await?,
			);
			this.key
				.authorize(request.with_param("appsecret_proof", &proof))
				.await
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn store() -> SecretStore {
		SecretStore::new(
			MemorySecretStore::default()
				.with_value(&SecretRef::new("PAGE"), &"what do ya want".into())
				.with_value(&SecretRef::new("APP"), &"Jefe\n".into()),
		)
	}

	fn account(app_secret: Option<&str>) -> MetaAccount {
		MetaAccount {
			name: "garden".into(),
			secret: "PAGE".into(),
			app_secret: app_secret.map(SmolStr::new),
			app_id: None,
		}
	}

	/// A token alone is a pasted key, and one with its app's secret is proven
	/// by the MAC of the token, not of the request.
	#[beet::test]
	async fn proves_a_token() {
		matches!(
			account(None).sign_in(&store()).unwrap(),
			VendorSignIn::Key(KeyPlacement::Bearer)
		)
		.xpect_true();
		let VendorSignIn::Custom(auth) =
			account(Some("APP")).sign_in(&store()).unwrap()
		else {
			panic!("a token is proven with its app's secret");
		};
		let request = auth
			.authorize(Request::get("https://graph.facebook.com/v27.0/me"))
			.await
			.unwrap();
		request
			.headers()
			.first_raw("authorization")
			.unwrap()
			.xpect_eq("Bearer what do ya want");
		let proof = request.get_param("appsecret_proof").unwrap();
		HmacSha256::verify(
			b"Jefe",
			b"what do ya want",
			&digest_ext::from_hex(proof).unwrap(),
		)
		.xpect_true();
	}

	#[beet::test]
	async fn says_which_secret_is_missing() {
		let VendorSignIn::Custom(auth) =
			account(Some("ABSENT")).sign_in(&store()).unwrap()
		else {
			panic!("a token is proven with its app's secret");
		};
		auth.authorize(Request::get("https://graph.facebook.com/v27.0/me"))
			.await
			.map(drop)
			.unwrap_err()
			.to_string()
			.xpect_contains("ABSENT");
	}

	#[beet::test]
	async fn is_named_by_its_page() {
		let account = account(None);
		let api =
			account
				.api(Arc::new(NoAuth))
				.unwrap()
				.with_transport(Arc::new(|request| {
					Box::pin(async move {
						request.url().to_string().xpect_eq(
							"https://graph.facebook.com/v27.0/me?fields=id,name",
						);
						Response::with_json(&serde_json::json!({
							"id": "1755847768034402", "name": "Community Garden",
						}))
					})
				}));
		account
			.identity(api)
			.await
			.unwrap()
			.name
			.unwrap()
			.xpect_eq("Community Garden");
	}
}
