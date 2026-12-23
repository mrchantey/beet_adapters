//! [`MetaFiles`], what Meta keeps at an address it names.
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// Reads the files the Graph API names by an address, one of whichever of
/// Meta's hosts keeps it.
#[derive(Clone)]
pub(crate) struct MetaFiles {
	api: ApiClient,
	/// The one domain asked, `None` for any, which a token never goes to.
	domain: Option<&'static str>,
}

impl MetaFiles {
	/// Takes the place of each file's own host.
	const BASE: &'static str = "https://www.facebook.com";

	/// Reads what is signed for a while, and asked for with no token.
	#[cfg(any(feature = "instagram", feature = "messenger"))]
	pub fn signed(mount: &ProductMount) -> Result<Self> {
		Self {
			api: mount.open_api(Url::parse(Self::BASE)?, StatusReader)?,
			domain: None,
		}
		.xok()
	}

	/// Reads what is asked for with the account's token, which goes to
	/// `domain` alone.
	#[cfg(feature = "whatsapp")]
	pub fn with_token(
		mount: &ProductMount,
		domain: &'static str,
	) -> Result<Self> {
		// no more than the token, an address holding its own parameters
		let api = mount.keyed_api(
			Url::parse(Self::BASE)?,
			&mount.vendor::<crate::prelude::MetaAccount>()?.secret,
			KeyPlacement::Bearer,
			StatusReader,
		)?;
		Self {
			api,
			domain: Some(domain),
		}
		.xok()
	}

	/// The name to send a file under, whatever would end it early in a form
	/// left out.
	pub fn name(media_type: &MediaType, stem: Option<&str>) -> String {
		let stem = stem
			.unwrap_or("file")
			.replace(|char: char| char.is_control() || char == '"', "_");
		match media_type.extension() {
			Some(extension) => format!("{stem}.{extension}"),
			None => stem,
		}
	}

	fn is_known(&self, host: &str) -> bool {
		self.domain.is_none_or(|domain| {
			host.strip_suffix(domain)
				.is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
		})
	}

	/// The file at `url`, which the Graph API answered, of the type its host
	/// says it is.
	pub async fn read(&self, url: &Url) -> Result<MediaBytes> {
		let host = url
			.authority()
			.filter(|_| url.scheme().is_secure())
			.ok_or_else(|| bevyhow!("the file is at no secure address"))?;
		if !self.is_known(host) {
			bevybail!("the file is at `{host}`, which is sent no token");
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
