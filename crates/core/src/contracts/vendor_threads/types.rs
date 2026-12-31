//! What a vendor's thread is called there, and what was said in it.
use crate::prelude::*;
use beet::prelude::*;

vendor_ids! {
	/// The address of a thread at its vendor, one path segment, and what a
	/// send takes.
	pub struct VendorThreadId;
	/// Unique only within its thread. A provider may join a post's kind to it,
	/// ie one whose text is a caption, wherever it writes one.
	pub struct VendorPostId;
}

impl VendorThreadId {
	/// Join a vendor's own ids, escaping what a path segment cannot hold and a
	/// leading `-`, which a command line would read as a flag.
	pub fn from_parts(parts: &[&str]) -> Result<Self> {
		if parts.is_empty() || parts.iter().any(|part| part.is_empty()) {
			bevybail!("a vendor's thread needs every part of its id");
		}
		parts
			.iter()
			.map(|part| VendorText::escape(part))
			.collect::<Vec<_>>()
			.join(":")
			.xmap(|id| Self::parse(&id))
	}
	/// The vendor's own ids, as [`from_parts`](Self::from_parts) was given
	/// them.
	pub fn parts(&self) -> Vec<SmolStr> {
		self.as_str().split(':').map(VendorText::unescape).collect()
	}
}

/// One thread the account is in.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct VendorThread {
	pub id: VendorThreadId,
	pub name: Option<SmolStr>,
	pub kind: VendorThreadKind,
}

#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub enum VendorThreadKind {
	/// The account and one other, ie a property and a guest.
	Direct,
	/// Several people, by invitation or a link, ie any Telegram group.
	Group,
	/// A place of a workspace, or a broadcast, ie a Telegram channel.
	Channel,
	/// One opened from a post of another, addressed as any thread is, so
	/// replying in one is only a send.
	Subthread {
		parent: VendorThreadId,
		/// The post it hangs from.
		beneath: Option<VendorPostId>,
	},
	Unknown(SmolStr),
}

/// Something said at the vendor and not yet a [`Post`]: its files unread, its
/// ids the vendor's. Never stored, it becomes posts by [`entry`](Self::entry).
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct VendorPost {
	pub id: VendorPostId,
	/// A person is of kind `User` and any other bot `Agent`, its id by
	/// [`VendorActor`].
	#[serde(with = "actor_serde")]
	pub author: ThreadActor,
	/// Markdown, by [`PostMarkup`].
	pub text: String,
	pub files: Vec<VendorFile>,
	pub sent: Timestamp,
	/// The one this quotes.
	pub reply_to: Option<VendorPostId>,
	/// The subthread beneath it.
	pub thread: Option<VendorThreadId>,
}

impl VendorPost {
	/// What a thread takes, `files` being this one's as they were read.
	pub fn entry(
		&self,
		address: &VendorThreadAddress,
		files: Vec<IntoPost>,
	) -> EntryPosts {
		let text = Some(self.text.trim())
			.filter(|text| !text.is_empty())
			.map(IntoPost::from);
		EntryPosts {
			author: self.author.clone(),
			posts: text.into_iter().chain(files).collect(),
			origin: Some(address.origin(&self.id)),
			reply_to: self.reply_to.as_ref().map(|post| address.origin(post)),
		}
	}
}

/// A file not yet read, `reference` being the provider's own, which may expire
/// and may hold a key, so it is never a `url` post.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct VendorFile {
	pub reference: SmolStr,
	pub name: Option<SmolStr>,
	pub media_type: Option<MediaType>,
	pub size: Option<u64>,
}

/// One thread of one account.
#[derive(
	Debug, Clone, PartialEq, Eq, Hash, Reflect, Serialize, Deserialize,
)]
pub struct VendorThreadAddress {
	pub product: SmolStr,
	/// The account's name, else the browser's profile.
	pub account: SmolStr,
	pub thread: VendorThreadId,
}

impl VendorThreadAddress {
	/// What a post that came from `post` carries as its `origin`, ie
	/// `slack/work/C123/1700000000.0001`.
	pub fn origin(&self, post: &VendorPostId) -> SmolStr {
		format!("{self}/{post}").into()
	}

	/// The vendor's id for the post `origin` names, `None` for one of another
	/// thread.
	pub fn post_of(&self, origin: &str) -> Option<VendorPostId> {
		let post = origin.strip_prefix(&self.to_string())?.strip_prefix('/')?;
		VendorPostId::parse(post).ok()
	}

	/// The name of the account that the product at or above `caller` signs in
	/// with, `None` where it signs in with none.
	pub(super) async fn account_of(caller: &AsyncEntity) -> Option<SmolStr> {
		caller
			.with_state::<VendorAccountQuery, _>(|entity, accounts| {
				accounts
					.of(entity)
					.ok()
					.map(|account| SmolStr::from(account.name()))
			})
			.await
			.ok()
			.flatten()
	}

	/// The tag of the product this is a thread of, once it has landed.
	pub(super) async fn product_tag(
		&self,
		world: &AsyncWorld,
	) -> Option<AsyncEntity> {
		let address = self.clone();
		world
			.with(move |world: &mut World| {
				world
					.with_state::<(Query<(Entity, &VendorThreads)>, VendorAccountQuery), _>(
						|(products, accounts)| {
							products
								.iter()
								.filter(|(_, threads)| {
									threads.provider().id() == address.product
								})
								// a site's has no account to compare
								.find(|(tag, _)| {
									accounts.of(*tag).map_or(true, |account| {
										account.name()
											== address.account.as_str()
									})
								})
								.map(|(tag, _)| tag)
						},
					)
			})
			.await
			.map(|tag| world.entity(tag))
	}
}

impl core::fmt::Display for VendorThreadAddress {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		write!(f, "{}/{}/{}", self.product, self.account, self.thread)
	}
}

/// Makes a vendor's person an [`ActorId`] and back, so that one is the same
/// actor in every thread.
pub struct VendorActor;

impl VendorActor {
	/// `slack:U123`, whatever an [`ActorId`] cannot hold escaped.
	pub fn id(product: &str, vendor_id: &str) -> Result<ActorId> {
		if vendor_id.is_empty() {
			bevybail!("`{product}` named nobody");
		}
		ActorId::parse(&format!("{product}:{}", VendorText::escape(vendor_id)))
	}
	/// The vendor's own id, or an error where `id` is another product's.
	pub fn vendor_id(product: &str, id: &ActorId) -> Result<SmolStr> {
		id.as_str()
			.strip_prefix(product)
			.and_then(|rest| rest.strip_prefix(':'))
			.map(VendorText::unescape)
			.ok_or_else(|| {
				bevyhow!(
					"`{id}` is no actor of `{product}`, ie `{product}:U123`"
				)
			})
	}
}

/// Writes any text as one path segment that is also part of an [`ActorId`]: a
/// character neither may hold is `~` and the two hex digits of each byte.
struct VendorText;

impl VendorText {
	fn escape(text: &str) -> String {
		// a flag to a command line, and a folder to a path
		let risky = matches!(text, "." | "..") || text.starts_with('-');
		let mut escaped = String::with_capacity(text.len());
		for (index, byte) in text.bytes().enumerate() {
			let plain = byte.is_ascii_alphanumeric()
				|| matches!(byte, b'.' | b'_' | b'-');
			match plain && !(risky && index == 0) {
				true => escaped.push(byte as char),
				false => escaped.push_str(&format!("~{byte:02X}")),
			}
		}
		escaped
	}

	/// The text [`escape`](Self::escape) wrote, a `~` it did not write kept.
	fn unescape(text: &str) -> SmolStr {
		let mut bytes = Vec::with_capacity(text.len());
		let mut rest = text.as_bytes();
		while let Some((byte, after)) = rest.split_first() {
			let escaped = (*byte == b'~')
				.then(|| after.get(..2))
				.flatten()
				.and_then(|hex| core::str::from_utf8(hex).ok())
				.and_then(|hex| u8::from_str_radix(hex, 16).ok());
			match escaped {
				Some(escaped) => {
					bytes.push(escaped);
					rest = &after[2..];
				}
				None => {
					bytes.push(*byte);
					rest = after;
				}
			}
		}
		String::from_utf8_lossy(&bytes).as_ref().into()
	}
}

/// A [`ThreadActor`] with its id, which its own serde leaves to its row's key.
pub(crate) mod actor_serde {
	use beet::prelude::*;
	use serde::Deserializer;
	use serde::Serializer;

	#[derive(Serialize)]
	struct Written<'a> {
		id: &'a ActorId,
		name: &'a str,
		kind: ThreadActorKind,
	}

	pub fn serialize<S: Serializer>(
		actor: &ThreadActor,
		serializer: S,
	) -> Result<S::Ok, S::Error> {
		Written {
			id: actor.id(),
			name: actor.name(),
			kind: actor.kind(),
		}
		.serialize(serializer)
	}

	pub fn deserialize<'de, D: Deserializer<'de>>(
		deserializer: D,
	) -> Result<ThreadActor, D::Error> {
		ThreadActor::deserialize(deserializer)
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn an_id_keeps_its_parts() {
		let id =
			VendorThreadId::from_parts(&["-100:7", "spaces/A b", "é"]).unwrap();
		id.as_str().contains('/').xpect_false();
		id.as_str().starts_with('-').xpect_false();
		id.parts().xpect_eq(vec![
			SmolStr::new("-100:7"),
			SmolStr::new("spaces/A b"),
			SmolStr::new("é"),
		]);
		VendorThreadId::from_parts(&["C123"])
			.unwrap()
			.as_str()
			.xpect_eq("C123");
		VendorThreadId::from_parts(&["C123", ""]).unwrap_err();
	}

	#[beet::test]
	fn an_actor_is_its_products() {
		let id = VendorActor::id("slack", "U123").unwrap();
		id.as_str().xpect_eq("slack:U123");
		VendorActor::vendor_id("slack", &id)
			.unwrap()
			.xpect_eq("U123");
		VendorActor::vendor_id("discord", &id).unwrap_err();
		// a phone number and a path round trip
		for vendor_id in ["+61400000000", "users/12", "a~b"] {
			let id = VendorActor::id("twilio", vendor_id).unwrap();
			VendorActor::vendor_id("twilio", &id)
				.unwrap()
				.xpect_eq(vendor_id);
		}
	}

	pub(crate) fn said(text: &str) -> VendorPost {
		VendorPost {
			id: VendorPostId::parse("1700.1").unwrap(),
			author: ThreadActor::new_with_id(
				VendorActor::id("slack", "U1").unwrap(),
				"Ann",
				ThreadActorKind::User,
			),
			text: text.into(),
			files: Vec::new(),
			sent: Timestamp::from_millis(1_700_000_000_000),
			reply_to: Some(VendorPostId::parse("1699.9").unwrap()),
			thread: None,
		}
	}

	#[beet::test]
	fn an_entry_carries_its_origin() {
		let address = VendorThreadAddress {
			product: "slack".into(),
			account: "work".into(),
			thread: VendorThreadId::parse("C123").unwrap(),
		};
		let entry = said("hi").entry(&address, vec!["a file".into()]);
		entry.posts.len().xpect_eq(2);
		entry
			.origin
			.clone()
			.xpect_eq(Some(SmolStr::new("slack/work/C123/1700.1")));
		entry
			.reply_to
			.xpect_eq(Some(SmolStr::new("slack/work/C123/1699.9")));
		let origin = entry.origin.unwrap();
		address
			.post_of(&origin)
			.xpect_eq(Some(VendorPostId::parse("1700.1").unwrap()));
		address.post_of("slack/work/C1234/1700.1").xpect_none();
		// a picture alone is one post and no empty text
		said("")
			.entry(&address, vec!["a file".into()])
			.posts
			.len()
			.xpect_eq(1);
	}

	/// The author's id is written, which a `ThreadActor` alone leaves out.
	#[beet::test]
	fn json_keeps_the_author() {
		let post = said("hi");
		let json = serde_json::to_string(&post).unwrap();
		serde_json::from_str::<VendorPost>(&json)
			.unwrap()
			.xpect_eq(post);
	}
}
