//! [`MockFiles`], files at a public url that is never asked.
use beet::exports::bytes::Bytes;
use beet::prelude::*;

/// Files in memory, each said to be served at `https://files.example.com`, for
/// a vendor that is given a url and no bytes.
pub struct MockFiles(Box<dyn BlobProvider>);

impl MockFiles {
	/// A file named `name`, ie `photo.jpg`, its name saying its type.
	pub async fn file(name: &str, bytes: impl Into<Bytes>) -> Result<Blob> {
		let files = Self(Box::new(InMemoryBlobStore::new()));
		let blob = BlobStore::new(files).blob(FwdPath::new(name)?);
		blob.insert(bytes).await?;
		blob.xok()
	}
}

impl Clone for MockFiles {
	fn clone(&self) -> Self { Self(self.0.box_clone()) }
}

impl StoreBackend for MockFiles {
	fn id(&self) -> &'static str { "mock-files" }
	fn describe(&self) -> String { "mock files".into() }
	fn region(&self) -> Option<String> { None }
	fn store_exists(&self) -> SendBoxedFuture<Result<bool>> {
		self.0.store_exists()
	}
	fn store_create(&self) -> SendBoxedFuture<Result> { self.0.store_create() }
	fn store_remove(&self) -> SendBoxedFuture<Result> { self.0.store_remove() }
}

impl BlobProvider for MockFiles {
	fn box_clone(&self) -> Box<dyn BlobProvider> { Box::new(self.clone()) }
	fn with_subfolder(&self, path: FwdPath) -> Box<dyn BlobProvider> {
		Box::new(Self(self.0.with_subfolder(path)))
	}
	fn base(&self) -> Box<dyn BlobProvider> { Box::new(Self(self.0.base())) }
	fn root_key(&self) -> SmolStr { self.0.root_key() }
	fn insert(&self, path: &FwdPath, body: Bytes) -> SendBoxedFuture<Result> {
		self.0.insert(path, body)
	}
	fn list(&self) -> SendBoxedFuture<Result<Vec<FwdPath>>> { self.0.list() }
	fn get(&self, path: &FwdPath) -> SendBoxedFuture<Result<Bytes>> {
		self.0.get(path)
	}
	fn insert_from(
		&self,
		path: &FwdPath,
		source: BlobSource,
	) -> SendBoxedFuture<Result> {
		self.0.insert_from(path, source)
	}
	fn get_range(
		&self,
		path: &FwdPath,
		range: core::ops::Range<u64>,
	) -> SendBoxedFuture<Result<Bytes>> {
		self.0.get_range(path, range)
	}
	fn exists(&self, path: &FwdPath) -> SendBoxedFuture<Result<bool>> {
		self.0.exists(path)
	}
	fn remove(&self, path: &FwdPath) -> SendBoxedFuture<Result> {
		self.0.remove(path)
	}
	fn public_url(
		&self,
		path: &FwdPath,
	) -> SendBoxedFuture<Result<Option<String>>> {
		let url = format!("https://files.example.com/{path}");
		Box::pin(async move { Some(url).xok() })
	}
}
