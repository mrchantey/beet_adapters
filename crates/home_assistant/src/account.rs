//! [`HomeAssistantAccount`], one user of one home by a token they made.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::net::IpAddr;
use std::net::Ipv4Addr;
use std::sync::Arc;

/// A user of a Home Assistant, signed in with a
/// [long-lived access token](https://www.home-assistant.io/docs/authentication/)
/// they made in their profile, which does whatever they may.
///
/// ```bsx
/// <HomeAssistantAccount bx:ref="home" name="home" secret="HOME_ASSISTANT" address="http://homeassistant.local:8123"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<HomeAssistantAccount>)]
pub struct HomeAssistantAccount {
	/// What a command calls it, ie `home`.
	pub name: SmolStr,
	/// The name of the secret holding the token.
	pub secret: SmolStr,
	/// Where a browser opens it, ie `http://homeassistant.local:8123`.
	pub address: SmolStr,
}

impl HomeAssistantAccount {
	/// The names a network gives its own, beside those with no dot at all.
	const HOME_NAMES: [&'static str; 4] =
		[".local", ".lan", ".internal", ".home.arpa"];

	/// Where it is, with nothing after the port.
	///
	/// # Errors
	/// Errors for one the token would cross the internet to in the clear.
	pub(crate) fn address(&self) -> Result<Url> {
		let address = Url::parse(self.address.trim_end_matches('/'))?;
		let is_private = match address.scheme() {
			Scheme::Https => true,
			// what it speaks until it is given a certificate
			Scheme::Http => address.host().is_some_and(Self::is_at_home),
			_ => false,
		};
		if address.host().is_none_or(str::is_empty)
			|| address.authority().is_some_and(|name| name.contains('@'))
			|| !address.path().is_empty()
			|| !address.params().is_empty()
			|| address.fragment().is_some()
		{
			bevybail!(
				"`{}` is no address of a Home Assistant, ie \
				 `http://homeassistant.local:8123`",
				self.address
			);
		}
		if !is_private {
			bevybail!(
				"`{}` would take the token across the internet in the clear: \
				 use `https`, or the address it has at home",
				self.address
			);
		}
		address.xok()
	}

	/// Whether `host` is one only its own network can mean.
	///
	/// A name is taken only as written plainly, since a resolver or a browser
	/// reads `3405803783`, `0xCB007107` or `203%2E0%2E113%2E7` as an address
	/// anywhere.
	fn is_at_home(host: &str) -> bool {
		let host = host
			.strip_prefix('[')
			.and_then(|host| host.strip_suffix(']'))
			.unwrap_or(host)
			.to_ascii_lowercase();
		if Url::is_loopback_host(&host) {
			return true;
		}
		match host.parse::<IpAddr>() {
			Ok(IpAddr::V4(host)) => {
				Ipv4Addr::is_private(&host) || host.is_link_local()
			}
			Ok(IpAddr::V6(host)) => {
				host.is_unique_local() || host.is_unicast_link_local()
			}
			Err(_) => {
				let is_plain = host.chars().all(|char| {
					char.is_ascii_alphanumeric() || ".-_".contains(char)
				});
				let is_number = host.starts_with("0x")
					|| host.chars().all(|char| char.is_ascii_digit());
				is_plain
					&& ((!host.contains('.') && !is_number)
						|| Self::HOME_NAMES
							.iter()
							.any(|name| host.ends_with(name)))
			}
		}
	}

	/// What every address of the API is under.
	pub(crate) fn base(&self) -> Result<Url> {
		self.address()?.push("api").xok()
	}

	/// Where its [socket](crate::socket::HomeAssistantSocket) is.
	pub(crate) fn socket(&self) -> Result<Url> {
		let address = self.address()?;
		let scheme = match address.scheme().is_secure() {
			true => Scheme::Wss,
			false => Scheme::Ws,
		};
		address
			.with_scheme(scheme)
			.push("api")
			.push("websocket")
			.xok()
	}
}

/// By `Config.as_dict` of `homeassistant/core_config.py`, which holds where the
/// home is too, and is told to nobody.
#[derive(Deserialize)]
struct WireConfig {
	location_name: SmolStr,
}

impl VendorAccountProvider for HomeAssistantAccount {
	fn vendor(&self) -> &'static str { HomeAssistant::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	/// By `homeassistant/components/http/auth.py`.
	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Key(KeyPlacement::Bearer).xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(
			HomeAssistant::ID,
			self.base()?,
			auth,
			HomeAssistantReader,
		)
		.xok()
	}

	/// The home, by where it is and what its owner calls it: no request says
	/// whose token it was sent.
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		let address = self.address();
		Box::pin(async move {
			let home = api
				.send("read home", Request::get("config"), Resend::Safe)
				.await?
				.json::<WireConfig>()?;
			VendorAccountIdentity {
				id: address?.authority().map(SmolStr::new),
				name: Some(home.location_name),
			}
			.xok()
		})
	}

	/// Their own profile, where each token is removed.
	fn grants_page(&self) -> Option<Url> {
		self.address().ok().map(|address| address.push("profile"))
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn account(address: &str) -> HomeAssistantAccount {
		HomeAssistantAccount {
			name: "home".into(),
			secret: "KEY".into(),
			address: address.into(),
		}
	}

	#[beet::test]
	fn addresses_a_home() {
		let home = account("http://homeassistant.local:8123/");
		home.base()
			.unwrap()
			.to_string()
			.xpect_eq("http://homeassistant.local:8123/api");
		home.socket()
			.unwrap()
			.to_string()
			.xpect_eq("ws://homeassistant.local:8123/api/websocket");
		account("https://home.example.com")
			.socket()
			.unwrap()
			.to_string()
			.xpect_eq("wss://home.example.com/api/websocket");
		home.grants_page()
			.unwrap()
			.to_string()
			.xpect_eq("http://homeassistant.local:8123/profile");
	}

	/// The token crosses no network but the home's own without TLS.
	#[beet::test]
	fn keeps_its_token_private() {
		for address in [
			"http://localhost:8123",
			"http://homeassistant:8123",
			"http://192.168.1.50:8123",
			"http://10.0.0.2",
			"http://172.16.4.1:8123",
			"http://[fd00::5]:8123",
			"http://casa.lan",
			"https://203.0.113.7:8123",
		] {
			account(address).address().xpect_ok();
		}
		for address in [
			"http://home.example.com:8123",
			// `203.0.113.7` written so a resolver still reads it
			"http://3405803783:8123",
			"http://0xCB007107",
			"http://203%2E0%2E113%2E7",
			"http://203。0。113。7",
			"http://example.com\\a.local",
			"http://203.0.113.7:8123",
			"http://172.32.0.1",
			"http://[2001:db8::5]:8123",
			"http://homeassistant.local.example.com",
			"ws://homeassistant.local",
			"homeassistant.local:8123",
			"",
			"https://home.example.com/lovelace",
			"https://home.example.com?a=b",
			"https://ann@home.example.com",
		] {
			account(address).address().xpect_err();
		}
	}
}
