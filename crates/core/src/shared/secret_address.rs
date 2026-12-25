//! [`SecretAddress`], an address that is itself the credential.
use beet::prelude::*;

/// The address held by a secret, which whoever has it may read, ie a calendar's
/// `.ics` or a feed for members.
///
/// It authorizes a request by sending it there, so that nothing but the request
/// ever holds the address and what fails is cleared of it.
#[derive(Clone)]
pub struct SecretAddress(StoredSecret);

impl SecretAddress {
	/// The address `secret` holds, `supplied_by` naming where a user finds it.
	pub fn new(secret: StoredSecret, supplied_by: impl Into<String>) -> Self {
		Self(secret.required(supplied_by))
	}

	/// The address, one written `webcal://` being asked for by https.
	///
	/// # Errors
	/// Errors where the secret is missing, or holds no `https://` url, quoting
	/// nothing of what it holds.
	pub async fn url(&self) -> Result<Url> {
		let secret = &self.0;
		let address = secret
			.get()
			.await?
			.ok_or_else(|| bevyhow!("{} is empty", secret.describe()))?;
		let address = address.expose().trim();
		let address = match address.split_once("://") {
			Some((scheme, rest)) if scheme.eq_ignore_ascii_case("webcal") => {
				format!("https://{rest}")
			}
			_ => address.to_string(),
		};
		Url::parse(&address)
			.ok()
			.filter(|url| url.scheme().is_secure() || url.is_loopback())
			.ok_or_else(|| {
				bevyhow!("{} holds no `https://` url", secret.describe())
			})
	}
}

impl RequestAuth for SecretAddress {
	fn authorize(
		&self,
		mut request: Request,
	) -> SendBoxedFuture<Result<Request>> {
		let this = self.clone();
		Box::pin(async move {
			*request.url_mut() = this.url().await?;
			request.xok()
		})
	}
}
