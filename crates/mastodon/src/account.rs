//! [`MastodonAccount`], a person's sign-in to one server.
use crate::api::*;
use crate::prelude::*;
use crate::reader::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// An account of a Mastodon server, signed in through an app registered at
/// that server.
///
/// ```bsx
/// <MastodonAccount bx:ref="garden" name="garden" server="https://social.example.org"
/// 	client_id="YOUR_CLIENT_ID" client_secret="MASTODON_CLIENT" secret="GARDEN_MASTODON"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<MastodonAccount>)]
pub struct MastodonAccount {
	/// What a command calls it, ie `garden`.
	pub name: SmolStr,
	/// The server's address, ie `https://social.example.org`, which may differ
	/// from what its accounts end in.
	pub server: SmolStr,
	/// The app's id at that server, no secret.
	pub client_id: SmolStr,
	/// The name of the secret holding the app's own.
	pub client_secret: SmolStr,
	/// The name of the secret holding the session.
	pub secret: SmolStr,
	/// The port of the redirect address registered,
	/// [`REDIRECT_PORT`](Self::REDIRECT_PORT) by default.
	#[reflect(default)]
	pub redirect_port: Option<u16>,
}

impl MastodonAccount {
	/// The port of `http://localhost:8742/callback`, the redirect address to
	/// register.
	pub const REDIRECT_PORT: u16 = RedirectShape::PASTED_PORT;

	/// The server's address, which every other is under.
	///
	/// # Errors
	/// Errors for a server a token would cross a network to in the clear.
	pub(crate) fn base(&self) -> Result<Url> {
		let server = Url::parse(self.server.trim_end_matches('/'))?;
		let is_here = matches!(
			server.host(),
			Some("localhost" | "127.0.0.1" | "::1" | "[::1]")
		);
		let is_private = server.scheme().is_secure()
			|| (is_here && *server.scheme() == Scheme::Http);
		let has_user =
			server.authority().is_some_and(|text| text.contains('@'));
		if server.host().is_none()
			|| has_user
			|| !is_private
			|| !server.path().is_empty()
			|| !server.params().is_empty()
			|| server.fragment().is_some()
		{
			bevybail!(
				"`{}` is no server's address, ie `https://social.example.org`, \
				 which a token is sent to over https alone",
				self.server
			);
		}
		server.xok()
	}
}

impl VendorAccountProvider for MastodonAccount {
	fn vendor(&self) -> &'static str { Mastodon::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	/// By its [OAuth](https://docs.joinmastodon.org/methods/oauth/). A token
	/// has no end and nothing renews it.
	fn sign_in(&self, secrets: &SecretStore) -> Result<VendorSignIn> {
		let oauth = self.base()?.push("oauth");
		VendorSignIn::Person {
			client: OAuthClient {
				client_id: self.client_id.clone(),
				client_auth: ClientAuth::Body(StoredSecret::new(
					secrets.clone(),
					SecretRef::new(self.client_secret.clone()),
				)),
				authorize: Some(oauth.clone().push("authorize")),
				token: oauth.clone().push("token"),
				revoke: Some(oauth.push("revoke")),
				device: None,
				refresh: RefreshRule::Absent,
				idle: None,
				pkce: PkceUse::S256,
				redirect: RedirectShape {
					host: LoopbackHost::Localhost,
					port: Some(
						self.redirect_port.unwrap_or(Self::REDIRECT_PORT),
					),
					path: "/callback".into(),
				},
				authorize_params: default(),
				json_body: false,
				placement: KeyPlacement::Bearer,
				facts: default(),
				dialect: default(),
			},
			methods: vec![SignInMethod::Loopback, SignInMethod::PastedRedirect],
			// whose account it is
			scopes: ScopeSet::parse("profile"),
		}
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(Mastodon::ID, self.base()?, auth, MastodonReader).xok()
	}

	/// By the address of its profile, an id and a username being somebody
	/// else's on another server.
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let user = MastodonApi { api }.user().await?;
			VendorAccountIdentity {
				id: Some(user.url),
				name: Some(user.username),
			}
			.xok()
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// A token crosses a network only under TLS, to the server's own root.
	#[beet::test]
	fn takes_a_secure_address() {
		let base = |server: &str| {
			MastodonAccount {
				name: "garden".into(),
				server: server.into(),
				client_id: "id".into(),
				client_secret: "MASTODON_CLIENT".into(),
				secret: "GARDEN_MASTODON".into(),
				redirect_port: None,
			}
			.base()
		};
		for (server, expected) in [
			("https://social.example.org/", "https://social.example.org/"),
			("http://localhost:3000", "http://localhost:3000/"),
		] {
			base(server).unwrap().to_string().xpect_eq(expected);
		}
		for refused in [
			"http://social.example.org",
			"social.example.org",
			"",
			"https://social.example.org/@garden",
			"https://social.example.org?a=b",
			"https://ann:word@social.example.org",
		] {
			base(refused).xpect_err();
		}
	}
}
