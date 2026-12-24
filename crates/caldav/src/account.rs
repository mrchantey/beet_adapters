//! [`CalDavAccount`], a person's calendars by their name and password.
use crate::api::*;
use crate::prelude::*;
use crate::reader::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// Calendars at any server that speaks CalDAV, signed in to with a password, or
/// with an app password where its host gives those.
///
/// ```bsx
/// <CalDavAccount bx:ref="home" name="home" secret="HOME_CALENDAR"
/// 	user="ann@example.com" server="https://caldav.example.com"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<CalDavAccount>)]
pub struct CalDavAccount {
	/// What a command calls it, ie `home`.
	pub name: SmolStr,
	/// The name of the secret holding the password.
	pub secret: SmolStr,
	/// Who signs in, most often the whole address.
	pub user: SmolStr,
	/// The server, ie `https://caldav.example.com`, whose calendars are then
	/// looked for, or an address its host's help pages give, ie
	/// `https://example.com/remote.php/dav`.
	pub server: SmolStr,
	/// The server sends the invitations of an event itself. An event with guests
	/// is refused where this is wrong, so nobody is told by surprise.
	#[reflect(default)]
	pub schedules: bool,
}

impl CalDavAccount {
	/// # Errors
	/// Errors for one without TLS, but on this same machine.
	pub(crate) fn server(&self) -> Result<Url> {
		let server = Url::parse(self.server.as_str())?;
		let host = server.host().unwrap_or_default();
		let is_here = ["localhost", "127.0.0.1", "[::1]"].contains(&host);
		let is_safe = match server.scheme() {
			Scheme::Https => !host.is_empty(),
			Scheme::Http => is_here,
			_ => false,
		};
		if !is_safe
			|| !server.params().is_empty()
			|| server.fragment().is_some()
		{
			bevybail!(
				"`{}` is no calendar server's address, ie \
				 `https://caldav.example.com`: a password is sent over https \
				 alone",
				self.server
			);
		}
		server.xok()
	}

	/// Whose calendars they are, ie `ann@example.com at caldav.example.com`.
	pub(crate) fn owner(&self) -> Result<SmolStr> {
		let server = self.server()?;
		let host = server.authority().unwrap_or_default();
		SmolStr::new(format!("{} at {host}", self.user)).xok()
	}
}

impl VendorAccountProvider for CalDavAccount {
	fn vendor(&self) -> &'static str { CalDav::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		if self.user.is_empty()
			|| self
				.user
				.contains(|char: char| char == ':' || char.is_control())
		{
			bevybail!("`{}` is no name to sign in by", self.user);
		}
		self.server()?;
		VendorSignIn::Key(KeyPlacement::BasicPassword {
			username: self.user.clone(),
		})
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		let origin = CalDavApi::origin(&self.server()?);
		ApiClient::new(CalDav::ID, origin, auth, CalDavReader).xok()
	}

	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		let (owner, api) = (self.owner(), self.client(api));
		Box::pin(async move {
			let home = api?.home().await?;
			VendorAccountIdentity {
				id: Some(owner?),
				name: home.name,
			}
			.xok()
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn account(server: &str) -> CalDavAccount {
		CalDavAccount {
			name: "home".into(),
			secret: "HOME_CALENDAR".into(),
			user: "ann@example.com".into(),
			server: server.into(),
			schedules: false,
		}
	}

	#[beet::test]
	fn sends_no_password_in_the_clear() {
		for server in [
			"https://caldav.example.com",
			"https://example.com:8443/remote.php/dav/",
			"http://localhost:5232",
		] {
			account(server).server().unwrap();
		}
		for server in [
			"http://caldav.example.com",
			"caldav.example.com",
			"https://",
			"https://example.com/dav?user=ann",
		] {
			account(server).server().unwrap_err();
		}
		account("https://caldav.example.com/dav")
			.owner()
			.unwrap()
			.as_str()
			.xpect_eq("ann@example.com at caldav.example.com");
	}
}
