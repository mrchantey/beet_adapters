//! [`FileArgument`]: a file as a verb's JSON body names it.
use beet::prelude::*;

/// A file given to a verb, its body being JSON, which holds no bytes of its
/// own. Read before the contract's handle is called, so a permission shows the
/// name and a receipt digests what was in it.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct FileArgument {
	/// What it is called where it goes, the last segment of its path by default.
	#[serde(default)]
	pub name: Option<SmolStr>,
	/// What it is, by its name's extension by default.
	#[serde(default)]
	pub media_type: Option<MediaType>,
	pub source: FileArgumentSource,
}

/// Where a [`FileArgument`]'s bytes are.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileArgumentSource {
	/// A file of the package running, never one outside it.
	Path(FwdPath),
	/// The bytes themselves, as standard base64.
	Base64(String),
}

impl FileArgument {
	/// The name it goes by, `None` for bytes given with none.
	pub fn name(&self) -> Option<SmolStr> {
		self.name.clone().or_else(|| match &self.source {
			FileArgumentSource::Path(path) => {
				path.to_string().rsplit('/').next().map(SmolStr::new)
			}
			FileArgumentSource::Base64(_) => None,
		})
	}

	/// Its bytes, a path read from the runtime's package store.
	///
	/// # Errors
	/// Errors where the package holds no such file, or the text is no base64.
	pub async fn read(&self, caller: &AsyncEntity) -> Result<MediaBytes> {
		use base64::Engine;
		use base64::prelude::BASE64_STANDARD;
		let bytes: Vec<u8> = match &self.source {
			FileArgumentSource::Path(path) => caller
				.world()
				.with(PackageStore::get)
				.await?
				.get(path)
				.await?
				.to_vec(),
			FileArgumentSource::Base64(text) => BASE64_STANDARD.decode(text)?,
		};
		MediaBytes::new(self.media_type(), bytes).xok()
	}

	fn media_type(&self) -> MediaType {
		self.media_type.clone().unwrap_or_else(|| {
			self.name()
				.map(|name| MediaType::from_path(name.as_str()))
				.unwrap_or(MediaType::Bytes)
		})
	}
}
