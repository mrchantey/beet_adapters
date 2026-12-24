//! [`ShopifyAccount`], an app of one's own installed at one shop.
use crate::documents;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// One Shopify shop, reached as an app made for it, by the
/// [client credentials grant](https://shopify.dev/docs/apps/build/authentication-authorization/access-tokens/client-credentials-grant).
/// The app and the shop are of one organization.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<ShopifyAccount>)]
pub struct ShopifyAccount {
	/// What a command calls it, ie `shop`.
	pub name: SmolStr,
	/// The shop's own name at Shopify, the `wren-hill` of
	/// `wren-hill.myshopify.com`.
	pub shop: SmolStr,
	/// The app's client id, no secret.
	pub client_id: SmolStr,
	/// The name of the secret holding the app's client secret, which signs its
	/// webhooks too.
	pub secret: SmolStr,
}

impl ShopifyAccount {
	/// The [version](https://shopify.dev/docs/api/usage/versioning) every
	/// request names.
	pub(crate) const VERSION: &'static str = "2026-10";
	/// Where every document is posted, under [`base`](Self::base).
	pub(crate) const GRAPH: &'static str = "graphql.json";

	/// The shop's host, ie `wren-hill.myshopify.com`.
	///
	/// # Errors
	/// Errors where `shop` is no name of a shop, before the client's secret is
	/// sent to whatever host it would make.
	pub(crate) fn host(&self) -> Result<String> {
		let is_name = !self.shop.is_empty()
			&& !self.shop.starts_with('-')
			&& self
				.shop
				.chars()
				.all(|char| char.is_ascii_alphanumeric() || char == '-');
		match is_name {
			true => format!("{}.myshopify.com", self.shop).xok(),
			false => bevybail!(
				"`{}` is no shop's name: give the `wren-hill` of \
				 `wren-hill.myshopify.com`",
				self.shop
			),
		}
	}

	/// What the Admin API is under.
	pub(crate) fn base(&self) -> Result<Url> {
		Url::parse(format!(
			"https://{}/admin/api/{}",
			self.host()?,
			Self::VERSION
		))
	}
}

impl VendorAccountProvider for ShopifyAccount {
	fn vendor(&self) -> &'static str { "shopify" }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	/// The app trades its own secret for a token of a day, granted every scope
	/// its released version asks for.
	fn sign_in(&self, secrets: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Client {
			client: OAuthClient {
				client_id: self.client_id.clone(),
				client_auth: ClientAuth::Body(StoredSecret::new(
					secrets.clone(),
					SecretRef::new(self.secret.clone()),
				)),
				authorize: None,
				token: Url::parse(format!(
					"https://{}/admin/oauth/access_token",
					self.host()?
				))?,
				revoke: None,
				device: None,
				refresh: RefreshRule::Absent,
				idle: None,
				pkce: PkceUse::Unused,
				redirect: default(),
				authorize_params: default(),
				json_body: false,
				placement: KeyPlacement::Header {
					name: "x-shopify-access-token".into(),
					before: default(),
					after: default(),
				},
				facts: default(),
				dialect: default(),
			},
			scopes: default(),
		}
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new("shopify", self.base()?, auth, ShopifyReader).xok()
	}

	/// The shop itself, which any token may ask for.
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let shop = ShopifyGraph::new(api)
				.read::<WireShop>(documents::READ_SHOP, value!({}))
				.await?
				.shop;
			VendorAccountIdentity {
				id: Some(Gid::read(&shop.id)?),
				name: Some(shop.name),
			}
			.xok()
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// A name that is a host of its own would be sent the secret.
	#[beet::test]
	fn names_no_host_but_a_shops() {
		let host = |shop: &str| {
			ShopifyAccount {
				name: "shop".into(),
				shop: shop.into(),
				client_id: "beetmania".into(),
				secret: "shopify".into(),
			}
			.host()
		};
		host("wren-hill")
			.unwrap()
			.xpect_eq("wren-hill.myshopify.com");
		for shop in [
			"",
			"wren-hill.myshopify.com",
			"evil.example/",
			"evil.example?",
			"a@evil",
			"-wren",
		] {
			host(shop).xpect_err();
		}
	}
}
