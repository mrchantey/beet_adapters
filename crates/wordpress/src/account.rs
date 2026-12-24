//! [`WordPressAccount`], one user of one site by an application password.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A user of a WordPress site, signed in with an
/// [application password](https://developer.wordpress.org/advanced-administration/wordpress/application-passwords/)
/// they made in their profile, which reaches whatever they do.
///
/// ```bsx
/// <WordPressAccount bx:ref="blog" name="blog" secret="BLOG_WORDPRESS" site="https://blog.example.com" user="editor"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<WordPressAccount>)]
pub struct WordPressAccount {
	/// What a command calls it, ie `blog`.
	pub name: SmolStr,
	/// The name of the secret holding the application password, its spaces
	/// kept or not.
	pub secret: SmolStr,
	/// The site's address, ie `https://example.com` or
	/// `https://example.com/blog`.
	pub site: SmolStr,
	/// The username it was made by, or their email address.
	pub user: SmolStr,
}

impl WordPressAccount {
	/// The site's address, without a slash after it.
	///
	/// # Errors
	/// Errors for one the password would cross a network to in the clear.
	pub(crate) fn site(&self) -> Result<Url> {
		let site = Url::parse(self.site.trim_end_matches('/'))?;
		let is_here = matches!(
			site.host(),
			Some("localhost" | "127.0.0.1" | "::1" | "[::1]")
		);
		let is_private = site.scheme().is_secure()
			|| (is_here && *site.scheme() == Scheme::Http);
		if site.host().is_none()
			|| !is_private
			|| !site.params().is_empty()
			|| site.fragment().is_some()
		{
			bevybail!(
				"`{}` is no site's address, ie `https://example.com`",
				self.site
			);
		}
		site.xok()
	}

	/// What every address of the API is under, by
	/// [its routes](https://developer.wordpress.org/rest-api/extending-the-rest-api/routes-and-endpoints/).
	pub(crate) fn base(&self) -> Result<Url> {
		["wp-json", "wp", "v2"]
			.into_iter()
			.fold(self.site()?, |url, segment| url.push(segment))
			.xok()
	}

	/// The site as something that is of it names it, ie `example.com/blog`.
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

/// The user, by
/// [`GET /users/me`](https://developer.wordpress.org/rest-api/reference/users/).
#[derive(Deserialize)]
struct WireUser {
	id: u64,
	name: SmolStr,
}

impl VendorAccountProvider for WordPressAccount {
	fn vendor(&self) -> &'static str { WordPress::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	/// By
	/// [its authentication](https://developer.wordpress.org/rest-api/using-the-rest-api/authentication/).
	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		if self.user.is_empty()
			|| self
				.user
				.contains(|char: char| char == ':' || char.is_control())
		{
			bevybail!("`{}` is no username of WordPress's", self.user);
		}
		VendorSignIn::Key(KeyPlacement::BasicPassword {
			username: self.user.clone(),
		})
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(WordPress::ID, self.base()?, auth, WordPressReader).xok()
	}

	/// Ids are given by each site from one, so the site's name is before it.
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		let site = self.site_name();
		Box::pin(async move {
			let request =
				Request::get("users/me").with_param("_fields", "id,name");
			let user = api
				.send("read user", request, Resend::Safe)
				.await?
				.json::<WireUser>()?;
			VendorAccountIdentity {
				id: Some(format!("{}/{}", site?, user.id).into()),
				name: Some(user.name),
			}
			.xok()
		})
	}

	/// Their own profile, where each application password is revoked. The
	/// admin pages are not under an `/index.php` the site's address carries.
	fn grants_page(&self) -> Option<Url> {
		let site = self.site().ok()?.to_string();
		Url::parse(site.trim_end_matches("/index.php"))
			.ok()
			.map(|site| site.push("wp-admin").push("profile.php"))
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn account(site: &str, user: &str) -> WordPressAccount {
		WordPressAccount {
			name: "blog".into(),
			secret: "KEY".into(),
			site: site.into(),
			user: user.into(),
		}
	}

	#[beet::test]
	fn addresses_a_site() {
		let base = |site: &str| {
			account(site, "editor").base().map(|url| url.to_string())
		};
		base("https://example.com")
			.unwrap()
			.xpect_eq("https://example.com/wp-json/wp/v2");
		let blog = account("https://example.com/blog/", "editor");
		blog.base()
			.unwrap()
			.to_string()
			.xpect_eq("https://example.com/blog/wp-json/wp/v2");
		blog.site_name().unwrap().xpect_eq("example.com/blog");
		blog.grants_page()
			.unwrap()
			.to_string()
			.xpect_eq("https://example.com/blog/wp-admin/profile.php");
		// permalinks through `index.php`
		let indexed = account("https://example.com/index.php", "editor");
		indexed
			.base()
			.unwrap()
			.to_string()
			.xpect_eq("https://example.com/index.php/wp-json/wp/v2");
		indexed
			.grants_page()
			.unwrap()
			.to_string()
			.xpect_eq("https://example.com/wp-admin/profile.php");
	}

	/// A password crosses a network only under TLS.
	#[beet::test]
	fn keeps_its_password_private() {
		for site in ["http://localhost:8080", "http://127.0.0.1"] {
			account(site, "editor").base().xpect_ok();
		}
		for site in [
			"http://example.com",
			"example.com",
			"",
			"https://example.com?a=b",
		] {
			account(site, "editor").base().xpect_err();
		}
	}
}
