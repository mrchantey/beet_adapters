//! [`MetaFiles`], what Meta keeps at an address it signed.
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// Reads the files the Graph API names by an address: one of whichever of
/// Meta's hosts keeps it, signed for a while, and asked for with no token.
#[derive(Clone)]
pub(crate) struct MetaFiles(ApiClient);

impl MetaFiles {
	pub fn new(mount: &ProductMount) -> Result<Self> {
		// each file's own host takes its place
		let base = Url::parse("https://www.facebook.com")?;
		Self(mount.open_api(base, StatusReader)?).xok()
	}

	/// The file at `url`, which the Graph API answered, of the type its host
	/// says it is.
	pub async fn read(&self, url: &Url) -> Result<MediaBytes> {
		let host = url
			.authority()
			.filter(|_| url.scheme().is_secure())
			.ok_or_else(|| bevyhow!("the file is at no secure address"))?;
		let base = Url::parse(format!("https://{host}"))?;
		let response = self
			.0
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
