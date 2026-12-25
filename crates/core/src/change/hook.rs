//! [`ChangeHook`], what a vendor posts to a public address.
use crate::prelude::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use std::sync::Arc;

/// What a vendor posts to a public address, `changes/hook/<product>`.
///
/// It lands a change only under the id its feed gives it, and else answers
/// [`HookDelivery::Wake`], since a change told under two ids would be handled
/// twice.
pub trait ChangeHook: ProductProvider {
	/// Every resource one delivery may speak of.
	fn resources(&self) -> Vec<SmolStr>;
	/// How a delivery is proven, checked by the core before
	/// [`read`](Self::read). `minted` is a secret the core made and keeps for
	/// this hook, for a vendor that lets us choose it.
	fn proof(&self, minted: StoredSecret) -> HookProof;
	/// Read a delivery whose proof held.
	fn read(&self, parts: RequestParts, body: Bytes) -> Reply<HookDelivery>;
	/// Subscribe `url`, or renew it, answering when that lapses. A vendor with
	/// no such call errors with the page to paste it into.
	fn register(
		&self,
		url: Url,
		minted: StoredSecret,
	) -> Reply<Option<Timestamp>>;
	/// End the subscription of `url` and no other, another machine's being its
	/// own.
	fn unregister(&self, url: Url) -> Reply;
}

/// What a delivery says.
#[derive(Debug)]
pub enum HookDelivery {
	/// A handshake: answer this and nothing more.
	Answer(Response),
	/// Without detail: poll each of its resources that is watched, now.
	Wake,
	/// None at all for a delivery that is not this tag's, ie another tenant's.
	Changes(Vec<Change>),
	/// Changes of one thing, ie a board, landed in the feed of that alone where
	/// a resource has a feed for each of several.
	Within {
		/// As [`ChangeFeedProvider::scope`] says it.
		scope: SmolStr,
		changes: Vec<Change>,
	},
}

/// How a delivery proves the vendor sent it, checked over the raw bytes.
#[derive(Clone)]
pub enum HookProof {
	Signed(HookSignature),
	/// The published Standard Webhooks scheme, ie Humanitix's: a `whsec_` key
	/// in base64, `id.timestamp.body` signed, several signatures in one header.
	StandardWebhooks(StoredSecret),
	/// A shared secret the vendor sends back whole, compared in constant time.
	Token {
		field: HookField,
		secret: StoredSecret,
	},
	/// Any other, ie Twilio's sorted parameters, PayPal's certificate or a JWT.
	Checked(Arc<dyn HookVerifier>),
	/// The vendor proves nothing, so a delivery may only wake the feed,
	/// whatever `read` answers.
	Unproven,
}

pub trait HookVerifier: 'static + Send + Sync {
	fn verify(
		&self,
		parts: RequestParts,
		body: Bytes,
		arrived: Timestamp,
	) -> Reply<bool>;
}

/// A signature as data.
#[derive(Debug, Clone)]
pub struct HookSignature {
	/// The key itself, a public one for [`HookAlgorithm::Ed25519`], written in
	/// hex.
	pub secret: StoredSecret,
	pub algorithm: HookAlgorithm,
	pub encoding: HookEncoding,
	pub signature: HookField,
	pub timestamp: Option<HookTime>,
	/// What is signed, in order.
	pub covers: Vec<HookPiece>,
}

/// Where the time signed is, refused when older than `within`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookTime {
	pub field: HookField,
	pub millis: bool,
	pub within: Duration,
}

impl HookTime {
	/// How old a delivery may be unless its vendor names another.
	pub const WITHIN: Duration = Duration::from_secs(5 * 60);
}

/// A header, or one `key=value` part of it, ie Stripe's `v1`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookField {
	pub header: SmolStr,
	pub key: Option<SmolStr>,
}

impl HookField {
	pub fn header(header: impl Into<SmolStr>) -> Self {
		Self {
			header: header.into(),
			key: None,
		}
	}
	pub fn part(header: impl Into<SmolStr>, key: impl Into<SmolStr>) -> Self {
		Self {
			header: header.into(),
			key: Some(key.into()),
		}
	}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HookAlgorithm {
	HmacSha256,
	HmacSha1,
	Ed25519,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HookEncoding {
	Hex,
	Base64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookPiece {
	Method,
	/// The url the vendor was given, exactly as it was registered.
	Url,
	Timestamp,
	Header(SmolStr),
	Body,
	Literal(SmolStr),
}

/// A product's hook, landed on a child of its tag.
#[derive(Clone, Component)]
pub struct ProductHook {
	pub hook: Arc<dyn ChangeHook>,
	/// The secret the core mints for a vendor that lets us choose one.
	pub minted: StoredSecret,
	/// The feeds of its resources that `watch` names.
	pub feeds: Vec<ChangeFeed>,
}

impl ProductHook {
	/// Which hook this is, the same for every clone.
	pub(super) fn identity(&self) -> usize {
		Arc::as_ptr(&self.hook).cast::<()>() as usize
	}
}

impl core::fmt::Debug for ProductHook {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		write!(f, "ProductHook({})", self.hook.describe())
	}
}
