//! [`WooCommerceAccount`], one shop by a key pair.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A WooCommerce shop, signed in with a
/// [key pair](https://developer.woocommerce.com/docs/apis/rest-api/authentication)
/// made in its settings, which reaches whatever the user it was made for may.
///
/// ```bsx
/// <WooCommerceAccount bx:ref="shop" name="shop" secret="SHOP_WOOCOMMERCE" site="https://shop.example.com" key="ck_your_consumer_key"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<WooCommerceAccount>)]
pub struct WooCommerceAccount {
	/// What a command calls it, ie `shop`.
	pub name: SmolStr,
	/// The name of the secret holding the consumer secret, ie `cs_..`.
	pub secret: SmolStr,
	/// The site's address, ie `https://example.com` or
	/// `https://example.com/shop`.
	pub site: SmolStr,
	/// The consumer key the secret is of, ie `ck_..`, which names it and opens
	/// nothing alone.
	pub key: SmolStr,
}

impl WooCommerceAccount {
	/// The site's address, without a slash after it.
	///
	/// # Errors
	/// Errors for one without TLS, over which a shop takes no key pair.
	pub(crate) fn site(&self) -> Result<Url> {
		let site = Url::parse(self.site.trim_end_matches('/'))?;
		if site.host().is_none()
			|| !site.scheme().is_secure()
			|| !site.params().is_empty()
			|| site.fragment().is_some()
		{
			bevybail!(
				"`{}` is no shop's address, ie `https://example.com`: a key \
				 pair is taken over https alone",
				self.site
			);
		}
		site.xok()
	}

	/// What every address of the API is under.
	pub(crate) fn base(&self) -> Result<Url> {
		["wp-json", "wc", "v3"]
			.into_iter()
			.fold(self.site()?, |url, segment| url.push(segment))
			.xok()
	}

	/// The shop as a feed and a check name it, ie `example.com/shop`.
	pub(crate) fn site_name(&self) -> Result<SmolStr> {
		let site = self.site()?.to_string();
		site.split_once("://")
			.map(|(_, name)| name)
			.unwrap_or(&site)
			.trim_end_matches('/')
			.xmap(SmolStr::new)
			.xok()
	}
}

impl VendorAccountProvider for WooCommerceAccount {
	fn vendor(&self) -> &'static str { WooCommerce::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		let is_key = self.key.starts_with("ck_")
			&& self
				.key
				.chars()
				.all(|char| char.is_ascii_alphanumeric() || char == '_');
		if !is_key {
			bevybail!(
				"`key` is no consumer key, which begins `ck_`: the consumer \
				 secret, which begins `cs_`, is kept as a secret"
			);
		}
		VendorSignIn::Key(KeyPlacement::BasicPassword {
			username: self.key.clone(),
		})
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(WooCommerce::ID, self.base()?, auth, WooCommerceReader)
			.xok()
	}

	/// No call says whose a key is, so the shop is named once the key has read
	/// its
	/// [currency](https://developer.woocommerce.com/docs/apis/rest-api/v3/data#retrieve-current-currency).
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		let site = self.site_name();
		Box::pin(async move {
			let site = site?;
			WooCommerceShop {
				site: site.clone(),
				api,
			}
			.currency()
			.await?;
			VendorAccountIdentity {
				id: Some(site),
				name: None,
			}
			.xok()
		})
	}

	/// The shop's list of its keys, where each is revoked.
	fn grants_page(&self) -> Option<Url> {
		self.site().ok().map(|site| {
			site.push("wp-admin")
				.push("admin.php")
				.with_param("page", "wc-settings")
				.with_param("tab", "advanced")
				.with_param("section", "keys")
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn account(site: &str, key: &str) -> WooCommerceAccount {
		WooCommerceAccount {
			name: "shop".into(),
			secret: "KEY".into(),
			site: site.into(),
			key: key.into(),
		}
	}

	#[beet::test]
	fn addresses_a_shop() {
		let shop = account("https://example.com/shop/", "ck_1");
		shop.base()
			.unwrap()
			.to_string()
			.xpect_eq("https://example.com/shop/wp-json/wc/v3");
		shop.site_name().unwrap().xpect_eq("example.com/shop");
		shop.grants_page().unwrap().to_string().xpect_eq(
			"https://example.com/shop/wp-admin/admin.php\
			 ?page=wc-settings&tab=advanced&section=keys",
		);
	}

	/// Without TLS a shop asks for another way to sign in, and a secret pasted
	/// where the key goes would be written in the entry.
	#[beet::test]
	fn keeps_its_secret() {
		for site in [
			"http://example.com",
			"http://localhost:8080",
			"example.com",
			"",
			"https://example.com?a=b",
		] {
			account(site, "ck_1").base().xpect_err();
		}
		let sign_in = |key: &str| {
			account("https://example.com", key)
				.sign_in(&SecretStore::new(MemorySecretStore::default()))
				.map(|_| ())
		};
		sign_in("ck_1a").xpect_ok();
		for key in ["cs_1a", "", "ck_1:2"] {
			sign_in(key)
				.unwrap_err()
				.to_string()
				.xpect_contains("consumer key");
		}
	}
}
