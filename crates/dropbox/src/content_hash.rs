//! [`ContentHash`], how Dropbox tells one file's bytes from another's.
use beet::prelude::*;

/// Dropbox's own [digest](https://docs.dropboxapi.com/dropbox-api/docs/technical-reference/content-hash)
/// of a file, which a write is checked by without reading the file back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ContentHash(SmolStr);

impl ContentHash {
	const BLOCK: usize = 4 * 1024 * 1024;
	const SHA_256: usize = 32;

	pub fn new(bytes: &[u8]) -> Result<Self> {
		let mut blocks = Vec::new();
		for block in bytes.chunks(Self::BLOCK) {
			blocks.extend(Self::sha_256(block)?);
		}
		Self::sha_256(&blocks)?
			.xmap(|digest| Self(digest_ext::to_hex(&digest).into()))
			.xok()
	}

	pub fn as_str(&self) -> &str { &self.0 }

	/// The digest a content id of raw bytes ends with.
	fn sha_256(bytes: &[u8]) -> Result<Vec<u8>> {
		let mut binary = Cid::raw(bytes).to_binary()?;
		binary.split_off(binary.len() - Self::SHA_256).xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// By the page's example, whose blocks are given as their digests, and of
	/// no bytes at all, which are no block.
	#[beet::test]
	fn digests_in_blocks() {
		let blocks = [
			"2a846fa617c3361fc117e1c5c1e1838c336b6a5cef982c1a2d9bdf68f2f1992a",
			"c68469027410ea393eba6551b9fa1e26db775f00eae70a0c3c129a0011a39cf9",
			"7376192de020925ce6c5ef5a8a0405e931b0a9a8c75517aacd9ca24a8a56818b",
		]
		.map(|block| digest_ext::from_hex(block).unwrap())
		.concat();
		digest_ext::to_hex(&ContentHash::sha_256(&blocks).unwrap())
			.as_str()
			.xpect_eq(
				"485291fa0ee50c016982abbfa943957bcd231aae0492ccbaa22c58e3997b35e0",
			);
		let hash = |bytes: &[u8]| ContentHash::new(bytes).unwrap();
		hash(b"").as_str().xpect_eq(
			"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
		);
		// two blocks, each digested before both are
		let mut bytes = vec![0; ContentHash::BLOCK];
		let first = ContentHash::sha_256(&bytes).unwrap();
		bytes.push(1);
		let both = [first, ContentHash::sha_256(&[1]).unwrap()].concat();
		let both = ContentHash::sha_256(&both).unwrap();
		hash(&bytes).as_str().xpect_eq(digest_ext::to_hex(&both));
	}
}
