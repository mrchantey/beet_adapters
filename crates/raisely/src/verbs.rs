//! What Raisely says beside its contract: a donation whole.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

/// One donation, with what no payment has a word for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RaiselyGift {
	pub payment: Payment,
	/// When it was received, of one written down by hand.
	pub received: Option<Timestamp>,
	pub is_offline: bool,
	/// Whether the donor asked not to be named in public.
	pub is_anonymous: bool,
	/// What the donor wrote beside it.
	pub message: Option<SmolStr>,
	/// How it was paid, ie `CREDIT_CARD`.
	pub method: Option<SmolStr>,
	/// Why it was refused, by its bank.
	pub declined: Option<SmolStr>,
	/// Raisely's part of it.
	pub fee: Option<Money>,
	/// The regular giving it is one of.
	pub subscription: Option<SmolStr>,
	/// The page it was given on, ie a runner's.
	pub profile: Option<RaiselyName>,
	/// What it is to be spent on, the largest part of one that is split.
	pub designation: Option<RaiselyName>,
	/// Each part of one split between designations, empty where Raisely
	/// splits none.
	pub allocations: Vec<RaiselyAllocation>,
	pub items: Vec<RaiselyItem>,
	/// The campaign's own fields, as they are.
	pub public: Json,
	/// Those shown to no donor.
	pub private: Json,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RaiselyName {
	pub id: SmolStr,
	pub name: Option<SmolStr>,
}

/// The part of a donation one designation has.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RaiselyAllocation {
	pub designation: Option<RaiselyName>,
	pub amount: Money,
	/// How much of this part has been given back.
	pub refunded: Money,
}

/// What some of a donation was for, ie a `TICKET` or a `REGISTRATION`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RaiselyItem {
	pub kind: SmolStr,
	pub name: Option<SmolStr>,
	pub amount: Money,
	pub quantity: u32,
}

impl WireNamed {
	fn read(self) -> RaiselyName {
		RaiselyName {
			id: self.uuid,
			name: self.name.or(self.public_name),
		}
	}
}

impl WireDonation {
	fn gift(self) -> Result<RaiselyGift> {
		RaiselyGift {
			payment: self.payment()?,
			received: self.date.map(|date| date.0),
			is_offline: self.r#type == "OFFLINE",
			is_anonymous: self.anonymous.unwrap_or_default(),
			fee: self.fee.map(|fee| self.money(fee)).transpose()?,
			items: self
				.items
				.iter()
				.flatten()
				.map(|item| {
					RaiselyItem {
						kind: item.r#type.clone(),
						name: item.description.clone(),
						amount: self.money(item.amount)?,
						quantity: item.quantity.unwrap_or(1),
					}
					.xok()
				})
				.collect::<Result<_>>()?,
			allocations: self
				.allocations
				.iter()
				.flatten()
				.map(|part| {
					RaiselyAllocation {
						designation: part
							.designation
							.clone()
							.map(WireNamed::read),
						amount: self.money(part.amount)?,
						refunded: self
							.money(part.amount_refunded.unwrap_or_default())?,
					}
					.xok()
				})
				.collect::<Result<_>>()?,
			message: self.message.filter(|message| !message.is_empty()),
			method: self.method_type.or(self.method),
			declined: self.decline_code,
			subscription: self.subscription_uuid,
			profile: self.profile.map(WireNamed::read),
			designation: self.designation.map(WireNamed::read),
			public: self.public,
			private: self.private,
		}
		.xok()
	}
}

/// One donation as Raisely has it, ie the page it was given on, its message,
/// what it was for and the campaign's own fields, `null` where there is none.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn RaiselyDonation(
	/// The donation's uuid.
	#[param(path)]
	payment: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let gift = ProductMount::own_of::<RaiselyClient>(&cx.caller)
		.await?
		.donation(&payment)
		.await?
		.map(WireDonation::gift)
		.transpose()?;
	MediaBytes::serialize(MediaType::Json, &gift)
}
