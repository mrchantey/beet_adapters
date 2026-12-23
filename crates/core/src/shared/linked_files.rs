//! [`LinkedFiles`], what a vendor keeps at an address it names.
use crate::prelude::*;
use beet::prelude::*;
use std::sync::Arc;

/// Reads the files a vendor's own answers name by a whole address, on whichever
/// host keeps each.
#[derive(Clone)]
pub struct LinkedFiles {
	api: ApiClient,
	/// The one domain asked, `None` for any, which no credential goes to.
	domain: Option<SmolStr>,
}

impl LinkedFiles {
	/// Takes the place of each file's own host.
	const BASE: &'static str = "https://files.invalid";

	/// Reads what the vendor signed for a while, with no credential.
	pub fn signed(mount: &ProductMount) -> Result<Self> {
		Self {
			api: mount.open_api(Url::parse(Self::BASE)?, StatusReader)?,
			domain: None,
		}
		.xok()
	}

	/// Reads what is asked for with the secret of this name, which goes to
	/// `domain` and the hosts beneath it alone.
	pub fn keyed(
		mount: &ProductMount,
		domain: impl Into<SmolStr>,
		secret: &str,
		placement: KeyPlacement,
	) -> Result<Self> {
		let base = Url::parse(Self::BASE)?;
		Self {
			api: mount.keyed_api(base, secret, placement, StatusReader)?,
			domain: Some(domain.into()),
		}
		.xok()
	}

	fn is_known(&self, host: &str) -> bool {
		self.domain.as_ref().is_none_or(|domain| {
			host.strip_suffix(domain.as_str())
				.is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
		})
	}

	/// The file at `url`, of the type its host says it is.
	///
	/// # Errors
	/// Errors for an address without TLS, and for one of another domain than the
	/// credential is for.
	pub async fn read(&self, url: &Url) -> Result<MediaBytes> {
		let host = url
			.authority()
			.filter(|_| url.scheme().is_secure())
			.ok_or_else(|| bevyhow!("the file is at no secure address"))?;
		if !self.is_known(host) {
			bevybail!("the file is at `{host}`, which is sent no credential");
		}
		let base = Url::parse(format!("https://{host}"))?;
		let response = self
			.api
			.clone()
			.with_shaper(Arc::new(move |mut shaped: ApiRequest| {
				shaped.base = base.clone();
				Box::pin(async move { shaped.xok() })
			}))
			.send("read file", Request::get(url.clone()), Resend::Safe)
			.await?;
		let media_type = response
			.parts
			.headers
			.first_raw("content-type")
			.map(MediaType::from_content_type)
			.unwrap_or(MediaType::Bytes);
		MediaBytes::new(media_type, response.body).xok()
	}
}
