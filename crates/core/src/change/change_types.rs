//! [`Change`], one thing that changed at a vendor.
use beet::prelude::*;

/// Where a reader has got to, in the provider's own words. Kept between runs.
#[derive(
	Debug, Clone, PartialEq, Eq, Hash, Reflect, Serialize, Deserialize,
)]
pub struct ChangeCursor(SmolStr);

impl ChangeCursor {
	/// The provider's own words for where to read from.
	pub fn new(cursor: impl Into<SmolStr>) -> Self { Self(cursor.into()) }
	pub fn as_str(&self) -> &str { &self.0 }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Change {
	/// Names this change and no other in its feed: the vendor's event id, else
	/// the item and its version.
	pub id: SmolStr,
	/// The contract's word for what changed, ie `mail`, or a vendor's own, ie
	/// `stripe/dispute`.
	pub resource: SmolStr,
	pub event: ChangeEvent,
	/// JSON, only for what cannot be read again. A new post always holds its
	/// [`PostArrival`](crate::contracts::PostArrival).
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub body: Option<Value>,
}

impl Change {
	/// `item` created or updated, `version` telling this change from its last.
	pub fn changed(
		resource: impl Into<SmolStr>,
		item: impl Into<SmolStr>,
		version: impl core::fmt::Display,
	) -> Self {
		let item = item.into();
		Self {
			id: format!("{item}@{version}").into(),
			resource: resource.into(),
			event: ChangeEvent::Changed { item },
			body: None,
		}
	}

	/// `item` gone from its vendor, `version` telling this removal from any
	/// before it.
	pub fn removed(
		resource: impl Into<SmolStr>,
		item: impl Into<SmolStr>,
		version: impl core::fmt::Display,
	) -> Self {
		let item = item.into();
		Self {
			id: format!("{item}@{version}/removed").into(),
			resource: resource.into(),
			event: ChangeEvent::Removed { item },
			body: None,
		}
	}

	/// One item of a reply that would not parse, landed as parked for
	/// `changes/failed` to show and sent to nobody. `error` says where it broke
	/// and quotes none of it.
	pub fn unread(
		resource: impl Into<SmolStr>,
		item: impl Into<SmolStr>,
		error: impl Into<String>,
	) -> Self {
		let item = item.into();
		Self {
			id: format!("{item}@unread").into(),
			resource: resource.into(),
			event: ChangeEvent::Unread {
				item,
				error: error.into(),
			},
			body: None,
		}
	}

	/// Any other event, `name` the vendor's own word for it.
	pub fn named(
		resource: impl Into<SmolStr>,
		name: impl Into<SmolStr>,
		item: impl Into<SmolStr>,
		id: impl Into<SmolStr>,
	) -> Self {
		Self {
			id: id.into(),
			resource: resource.into(),
			event: ChangeEvent::Named {
				name: name.into(),
				item: item.into(),
			},
			body: None,
		}
	}

	pub fn with_body(mut self, body: Value) -> Self {
		self.body = Some(body);
		self
	}
}

/// `item` is always what the contract's read verb takes, ie
/// `receivable:1f0c` for an invoice, and one needing two ids is them joined
/// with `:`, ie `<form>:<response>`. `table-rows` and `shifts` have no read of
/// one, so their `item` says which list to read. For `subscriptions` it is the
/// audience and a digest of the address, which is in `body` and in no path or
/// log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ChangeEvent {
	/// Created or updated. Most cursors do not say which.
	Changed {
		item: SmolStr,
	},
	Removed {
		item: SmolStr,
	},
	/// Present during a resync.
	Listed {
		item: SmolStr,
		resync: Tid,
	},
	/// Every present item has been sent as [`Self::Listed`].
	Resynced {
		resync: Tid,
	},
	/// Changes since then may be gone and cannot be listed.
	Lost {
		since: Timestamp,
	},
	/// Any other, by the vendor's name, ie `invoice.paid`.
	Named {
		name: SmolStr,
		item: SmolStr,
	},
	/// It would not parse, so it is parked as it lands. See
	/// [`Change::unread`].
	Unread {
		item: SmolStr,
		error: String,
	},
}

impl ChangeEvent {
	/// The word a request's `event` param carries, ie `changed`.
	pub fn name(&self) -> &str {
		match self {
			Self::Changed { .. } => "changed",
			Self::Removed { .. } => "removed",
			Self::Listed { .. } => "listed",
			Self::Resynced { .. } => "resynced",
			Self::Lost { .. } => "lost",
			Self::Named { name, .. } => name,
			Self::Unread { .. } => "unread",
		}
	}

	/// The item this is about, `None` for what is about the whole feed.
	pub fn item(&self) -> Option<&SmolStr> {
		match self {
			Self::Changed { item }
			| Self::Removed { item }
			| Self::Listed { item, .. }
			| Self::Named { item, .. }
			| Self::Unread { item, .. } => Some(item),
			Self::Resynced { .. } | Self::Lost { .. } => None,
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn names_its_event() {
		let change = Change::changed("invoices", "receivable:1f0c", 7);
		change.id.xpect_eq("receivable:1f0c@7");
		change.event.name().xpect_eq("changed");
		change
			.event
			.item()
			.unwrap()
			.as_str()
			.xpect_eq("receivable:1f0c");
		ChangeEvent::Named {
			name: "invoice.paid".into(),
			item: "1".into(),
		}
		.name()
		.xpect_eq("invoice.paid");
		ChangeEvent::Resynced { resync: Tid::now() }
			.item()
			.xpect_none();
	}
}
