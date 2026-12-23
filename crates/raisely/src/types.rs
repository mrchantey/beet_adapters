//! What Raisely sends, by its
//! [reference](https://developers.raisely.com/reference/getdonation).
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

/// What every answer of one thing is.
#[derive(Deserialize)]
pub(crate) struct WireData<T> {
	pub data: T,
}

/// What every [answer of several](https://developers.raisely.com/docs/pagination-sorting)
/// is.
#[derive(Deserialize)]
pub(crate) struct WirePage<T> {
	pub data: Vec<T>,
	pub pagination: WirePagination,
}

#[derive(Deserialize)]
pub(crate) struct WirePagination {
	/// How many there are in all.
	pub total: usize,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(try_from = "String")]
pub(crate) struct WireTime(pub Timestamp);

impl TryFrom<String> for WireTime {
	type Error = &'static str;
	fn try_from(text: String) -> core::result::Result<Self, Self::Error> {
		Timestamp::parse_rfc3339(&text)
			.map(Self)
			.ok_or("it is no time")
	}
}

/// A donation, the user it is of and the card it was by left out.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireDonation {
	pub uuid: SmolStr,
	pub campaign_uuid: Option<SmolStr>,
	pub order_uuid: Option<SmolStr>,
	pub created_at: WireTime,
	pub updated_at: WireTime,
	/// `ONLINE`, or `OFFLINE` for one written down by hand.
	pub r#type: SmolStr,
	pub mode: SmolStr,
	pub status: SmolStr,
	pub currency: SmolStr,
	/// What the donor paid, whatever part of it was a fee.
	pub total: i64,
	pub fee: Option<i64>,
	pub amount_refunded: Option<i64>,
	pub email: Option<SmolStr>,
	pub full_name: Option<SmolStr>,
	pub first_name: Option<SmolStr>,
	pub last_name: Option<SmolStr>,

	// ---- what a payment has no word for ----
	/// When one written down by hand was received.
	pub date: Option<WireTime>,
	pub method: Option<SmolStr>,
	pub method_type: Option<SmolStr>,
	pub anonymous: Option<bool>,
	pub message: Option<SmolStr>,
	pub decline_code: Option<SmolStr>,
	pub subscription_uuid: Option<SmolStr>,
	pub profile: Option<WireNamed>,
	pub designation: Option<WireNamed>,
	/// Of an organisation that splits a donation between designations.
	#[serde(default)]
	pub allocations: Option<Vec<WireAllocation>>,
	#[serde(default)]
	pub items: Option<Vec<WireItem>>,
	#[serde(default)]
	pub public: Json,
	#[serde(default)]
	pub private: Json,
}

/// A fundraising page, or what a donation was given for.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireNamed {
	pub uuid: SmolStr,
	pub name: Option<SmolStr>,
	pub public_name: Option<SmolStr>,
}

/// The part of a donation one designation has.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireAllocation {
	pub designation: Option<WireNamed>,
	pub amount: i64,
	pub amount_refunded: Option<i64>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireItem {
	pub r#type: SmolStr,
	pub description: Option<SmolStr>,
	pub amount: i64,
	pub quantity: Option<u32>,
}

impl WireDonation {
	/// Money of this donation's, by its cents.
	pub fn money(&self, cents: i64) -> Result<Money> {
		Money::from_minor_units(cents, Currency::parse(&self.currency)?).xok()
	}

	/// How it is named to whoever looks after the campaign, whether or not the
	/// donor is shown to others.
	pub fn donor(&self) -> Option<SmolStr> {
		let is_said = |name: &SmolStr| !name.trim().is_empty();
		self.full_name.clone().filter(is_said).or_else(|| {
			[&self.first_name, &self.last_name]
				.into_iter()
				.flatten()
				.filter(|name| is_said(name))
				.map(SmolStr::as_str)
				.collect::<Vec<_>>()
				.join(" ")
				.xmap(SmolStr::from)
				.xsome()
				.filter(is_said)
		})
	}

	pub fn payment(&self) -> Result<Payment> {
		let refunded = self.amount_refunded.unwrap_or_default();
		Payment {
			id: PaymentId::parse(&self.uuid)?,
			created: self.created_at.0,
			status: match self.status.as_str() {
				"OK" | "REFUNDED" => PaymentStatus::Paid,
				"PENDING" => PaymentStatus::Pending,
				"FAILED" => PaymentStatus::Failed,
				// one written down by hand and struck out
				"DELETED" => PaymentStatus::Canceled,
				other => PaymentStatus::Unknown(other.into()),
			},
			amount: self.money(self.total)?,
			refunded: self.money(match self.status.as_str() {
				// said to be, and not how much
				"REFUNDED" if refunded == 0 => self.total,
				_ => refunded,
			})?,
			buyer: Buyer {
				contact: None,
				name: self.donor(),
				email: self.email.clone(),
			},
			order: self
				.order_uuid
				.as_deref()
				.map(OrderId::parse)
				.transpose()?,
			is_test: self.mode == "TEST",
		}
		.xok()
	}
}
