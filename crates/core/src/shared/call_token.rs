//! [`CallToken`]: the name of one act.
use beet::prelude::*;
use uuid::Uuid;

/// The name of one act. The same act asked twice under one token happens once.
/// Minted and derived ones are UUIDs, which every vendor's key holds, and a
/// caller's own is sent to the vendor as the UUID hashed from it.
#[derive(
	Debug, Clone, PartialEq, Eq, Hash, Reflect, Serialize, Deserialize,
)]
pub struct CallToken {
	token: SmolStr,
	minted: bool,
}

impl CallToken {
	/// The namespace every token here is hashed under.
	const NAMESPACE: Uuid =
		Uuid::from_u128(0x6265_6574_5f61_4461_8074_6572_735f_6361);

	/// A caller's own, kept in a [`CallReceipt`](crate::verb::CallReceipt).
	pub fn new(token: impl Into<SmolStr>) -> Self {
		Self {
			token: token.into(),
			minted: false,
		}
	}

	/// A fresh one for an act nobody will ask for again, so no receipt is kept.
	pub fn mint() -> Self {
		Self {
			token: Uuid::new_v4().to_string().into(),
			minted: true,
		}
	}

	/// Hashed from everything a request says, so the same decision always has
	/// the same token.
	///
	/// # Errors
	/// Errors where `request` cannot be written as JSON.
	pub fn derive(request: &impl Serialize) -> Result<Self> {
		let bytes = serde_json::to_vec(request)?;
		Self::new(Uuid::new_v5(&Self::NAMESPACE, &bytes).to_string()).xok()
	}

	/// The token of one part of an act sent as several.
	pub fn part(&self, index: usize) -> Self {
		Self {
			token: format!("{}/{index}", self.token).into(),
			minted: self.minted,
		}
	}

	/// Whether nobody holds this token to ask again with.
	pub fn is_minted(&self) -> bool { self.minted }

	pub fn as_str(&self) -> &str { &self.token }

	/// What a vendor is sent as its idempotency key.
	pub fn vendor_key(&self) -> Uuid {
		Uuid::parse_str(&self.token).unwrap_or_else(|_| {
			Uuid::new_v5(&Self::NAMESPACE, self.token.as_bytes())
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn names_an_act() {
		CallToken::derive(&("remind", 7))
			.unwrap()
			.xpect_eq(CallToken::derive(&("remind", 7)).unwrap());
		CallToken::mint().xpect_not_eq(CallToken::mint());
		// a uuid is sent as it is, any other text as the uuid hashed from it
		let minted = CallToken::mint();
		minted.vendor_key().to_string().xpect_eq(minted.as_str());
		let token = CallToken::new("july rent");
		token.vendor_key().xpect_eq(token.vendor_key());
		token.vendor_key().xpect_not_eq(token.part(0).vendor_key());
	}
}
