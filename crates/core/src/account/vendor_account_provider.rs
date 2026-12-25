//! [`VendorAccountProvider`], what a vendor writes for its account tag, and
//! how it says a person or a client signs in.
use crate::prelude::*;
use beet::prelude::*;
use std::collections::BTreeMap;
use std::sync::Arc;

/// All a vendor writes for its account tag.
pub trait VendorAccountProvider: 'static + Send + Sync {
	/// The vendor, ie `google`.
	fn vendor(&self) -> &'static str;
	/// The account's name in a command, ie `office`.
	fn name(&self) -> &SmolStr;
	/// The name of the secret holding the key, the pair or the session.
	fn secret(&self) -> &SmolStr;
	/// The name of the secret webhooks are signed with, where the vendor issues
	/// one.
	fn hook_secret(&self) -> Option<&SmolStr> { None }
	/// How this account signs in, `secrets` being the store nearest its tag, ie
	/// for the client's own secret.
	fn sign_in(&self, secrets: &SecretStore) -> Result<VendorSignIn>;
	/// The client `identity` and `tenants` are handed: the vendor's own base for
	/// them, and its reader.
	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient>;
	/// The cheapest call that says who this is, else the cheapest read there
	/// is, proving the credential and naming nobody.
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity>;
	/// Whether a grant may reach several things a product must choose among, for
	/// a vendor writing [`tenants`](Self::tenants).
	fn has_tenants(&self) -> bool { false }
	/// Everything this grant reaches that a product must choose among, from a
	/// call or from the session's `facts`. Asked only where
	/// [`has_tenants`](Self::has_tenants).
	fn tenants(
		&self,
		_api: ApiClient,
		_facts: BTreeMap<SmolStr, SmolStr>,
	) -> Reply<Vec<Tenant>> {
		Box::pin(async { Vec::new().xok() })
	}
	/// How long a session lasts from its sign in however much it is used, where
	/// the vendor ends it then. One that ends for want of use alone says so by
	/// its [`OAuthClient::idle`].
	fn session_lasts(&self) -> Option<Duration> { None }
	/// The page where a person ends the grant themselves, told to one signing
	/// out where the vendor cannot be asked to.
	fn grants_page(&self) -> Option<Url> { None }
	/// The credential for one audience. The account's own by default.
	fn audience(
		&self,
		own: Arc<dyn RequestAuth>,
		_audience: Audience,
	) -> Arc<dyn RequestAuth> {
		own
	}
}

/// How an account proves itself.
pub enum VendorSignIn {
	/// A pasted key or bot token. A pair is one secret where both halves are
	/// secret, and a field of the tag beside the secret where one is not.
	Key(KeyPlacement),
	/// A client trading its own id and secret for tokens, no person asked.
	Client {
		client: OAuthClient,
		scopes: ScopeSet,
	},
	/// A person's consent, the secret holding their [`OAuthSession`].
	Person {
		client: OAuthClient,
		methods: Vec<SignInMethod>,
		/// Asked for whatever is mounted and never checked by
		/// [`VendorAccount::require`], ie `offline_access`.
		scopes: ScopeSet,
	},
	/// A key or a login traded for a token by a call of the vendor's own.
	Traded(Arc<dyn TokenTrade>),
	/// Any other, ie a signed assertion, or two credentials on one request.
	Custom(Arc<dyn RequestAuth>),
}

/// How a person's consent comes back.
#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Reflect,
)]
pub enum SignInMethod {
	/// The browser returns to this machine.
	Loopback,
	/// A code typed at the vendor's page on any device.
	DeviceGrant,
	/// The address the browser lands on, pasted back.
	PastedRedirect,
}

/// What an account can do, for a command or a page offering only that.
#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Reflect,
)]
pub enum VendorAccountAbility {
	Loopback,
	DeviceGrant,
	PastedRedirect,
	/// Signs in for scopes, so [`VendorAccount::require`] has something to
	/// check, wherever the vendor says what it granted.
	GrantedScopes,
	Tenants,
	/// Signing out ends the grant at the vendor.
	Revoke,
}

/// Whose access token a request needs.
#[derive(
	Debug, Default, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Reflect,
)]
pub enum Audience {
	#[default]
	Account,
	/// Another resource of the same grant, ie one Facebook Page's own token.
	Named(SmolStr),
}

/// Whose credential it is. Both `None` where the credential works and the
/// vendor does not say. A grant that names no person is its first tenant's.
#[derive(
	Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect,
)]
pub struct VendorAccountIdentity {
	pub id: Option<SmolStr>,
	pub name: Option<SmolStr>,
}

/// The scopes of one use: any one set suffices, narrowest first.
#[derive(Debug, Clone, PartialEq)]
pub struct ScopeNeed {
	/// A verb's path without its captures, ie `accounting/invoices`, or a
	/// watched resource, ie `watch/invoices`.
	pub used_by: &'static str,
	pub any_of: Vec<ScopeSet>,
}

impl SignInMethod {
	/// As `accounts/login --method` takes it.
	pub fn as_str(&self) -> &'static str {
		match self {
			Self::Loopback => "loopback",
			Self::DeviceGrant => "device-grant",
			Self::PastedRedirect => "pasted-redirect",
		}
	}

	/// # Errors
	/// Errors where `method` is none, listing those there are.
	pub fn parse(method: &str) -> Result<Self> {
		[Self::Loopback, Self::DeviceGrant, Self::PastedRedirect]
			.into_iter()
			.find(|known| known.as_str() == method)
			.ok_or_else(|| {
				bevyhow!(
					"`{method}` is no way to sign in, which are `loopback`, \
					 `device-grant` and `pasted-redirect`"
				)
			})
	}

	/// The ability an account has where it offers this.
	pub fn ability(&self) -> VendorAccountAbility {
		match self {
			Self::Loopback => VendorAccountAbility::Loopback,
			Self::DeviceGrant => VendorAccountAbility::DeviceGrant,
			Self::PastedRedirect => VendorAccountAbility::PastedRedirect,
		}
	}
}
