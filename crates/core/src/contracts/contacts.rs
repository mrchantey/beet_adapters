//! Contacts: the people and companies a product keeps, shared by shops,
//! accounts and mailing lists.
//!
//! Consent to be mailed is never here, and a match across products is a
//! person's to confirm.
use crate::prelude::*;
use beet::prelude::*;
use std::collections::BTreeMap;

vendor_ids! {
	/// Never an email address. Named by orders, payments and invoices too.
	pub struct ContactId;
}

/// The contacts one account keeps.
pub trait ContactProvider: ProductProvider {
	/// What was tried for an ability the product has not got.
	fn lacks(&self, ability: ContactAbility) -> Option<&'static str>;

	/// Archived ones left out.
	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<Contact>>;
	/// Archived or not. Its id differs from `id` where the product merged the
	/// two: keep the one answered.
	fn get(&self, id: ContactId) -> Reply<Option<Contact>>;
	/// Regardless of case. More than one is ordinary, and one is a suggestion.
	fn find_by_email(&self, email: SmolStr) -> Reply<Vec<Contact>>;
	/// Never overwriting a contact already there.
	fn create(
		&self,
		details: ContactDetails,
		token: CallToken,
	) -> Reply<Contact>;
	fn update(&self, id: ContactId, update: ContactUpdate) -> Reply<Contact>;

	// by ability

	/// Those changed at or after `since`. Needs
	/// [`ContactAbility::ListUpdated`].
	fn list_updated(
		&self,
		since: Timestamp,
		page: Option<PageCursor>,
	) -> Reply<Paged<Contact>> {
		let _ = (since, page);
		Unsupported::reply(self, ContactAbility::ListUpdated)
	}
}

#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Reflect,
)]
pub enum ContactAbility {
	ListUpdated,
	/// [`ContactDetails::custom_fields`], read and written.
	CustomFields,
	/// The vendor itself honors the token of a create.
	Keyed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct Contact {
	pub id: ContactId,
	pub details: ContactDetails,
	pub archived: bool,
	pub updated: Option<Timestamp>,
}

/// A company has no given name.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct ContactDetails {
	pub given_name: Option<SmolStr>,
	pub family_name: Option<SmolStr>,
	/// The whole name as one string, never split into the two above.
	pub display_name: Option<SmolStr>,
	pub email: Option<SmolStr>,
	pub phone: Option<SmolStr>,
	pub company_name: Option<SmolStr>,
	/// By the vendor's own key, in order so equal details digest alike.
	#[reflect(@OnMissing::Zero)]
	pub custom_fields: BTreeMap<SmolStr, Value>,
}

/// A field left out is kept as it is.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct ContactUpdate {
	#[reflect(@OnMissing::Zero)]
	pub given_name: FieldUpdate<SmolStr>,
	#[reflect(@OnMissing::Zero)]
	pub family_name: FieldUpdate<SmolStr>,
	#[reflect(@OnMissing::Zero)]
	pub display_name: FieldUpdate<SmolStr>,
	#[reflect(@OnMissing::Zero)]
	pub email: FieldUpdate<SmolStr>,
	#[reflect(@OnMissing::Zero)]
	pub phone: FieldUpdate<SmolStr>,
	#[reflect(@OnMissing::Zero)]
	pub company_name: FieldUpdate<SmolStr>,
	#[reflect(@OnMissing::Zero)]
	pub custom_fields: BTreeMap<SmolStr, FieldUpdate<Value>>,
}

/// `Keep` by default.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum FieldUpdate<T> {
	#[default]
	Keep,
	Set(T),
	Clear,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ContactError {
	/// Nothing was sent.
	#[error("a contact here needs its `{field}`, so nothing was sent")]
	Missing { field: SmolStr },
	/// Another contact holds this value.
	#[error("another contact already holds this `{field}`")]
	Taken { field: SmolStr },
	/// It changed while it was being updated, twice.
	#[error("contact `{id}` keeps changing while it is updated")]
	Conflict { id: ContactId },
}

contract_handle! {
	/// The contacts of the product it was landed by.
	pub struct ContactBook(ContactProvider, ContactAbility);
	fn list(page: Option<PageCursor>) -> Paged<Contact>;
	fn get(id: ContactId) -> Option<Contact>;
	fn find_by_email(email: SmolStr) -> Vec<Contact>;
	fn list_updated(since: Timestamp, page: Option<PageCursor>) -> Paged<Contact>, needs ListUpdated;
}

impl ContactBook {
	/// [`ContactProvider::create`], once for each token.
	pub fn create(
		&self,
		details: ContactDetails,
		token: CallToken,
	) -> Reply<Contact> {
		if !details.custom_fields.is_empty()
			&& let Err(err) = self.require(ContactAbility::CustomFields)
		{
			return Box::pin(async move { Err(err.into()) });
		}
		let provider = self.provider.clone();
		let reader = self.provider.clone();
		CallReceipts::once(
			self.receipts.as_ref(),
			"contacts/create",
			token,
			details.clone(),
			move |token| provider.create(details, token),
			|contact| vec![contact.id.as_str().into()],
			move |ids| {
				Box::pin(async move {
					let id = ContactId::parse(
						ids.first().map(SmolStr::as_str).unwrap_or_default(),
					)?;
					reader.get(id.clone()).await?.ok_or_else(|| {
						bevyhow!("contact `{id}` was created and is now gone")
					})
				})
			},
		)
	}

	/// [`ContactProvider::update`]. The product's own keys are refused where
	/// it has none.
	pub fn update(
		&self,
		id: ContactId,
		update: ContactUpdate,
	) -> Reply<Contact> {
		if !update.custom_fields.is_empty()
			&& let Err(err) = self.require(ContactAbility::CustomFields)
		{
			return Box::pin(async move { Err(err.into()) });
		}
		self.provider.update(id, update)
	}
}

impl<T> FieldUpdate<T> {
	/// What the field holds once updated, `current` being what it holds now.
	pub fn apply(self, current: Option<T>) -> Option<T> {
		match self {
			Self::Keep => current,
			Self::Set(value) => Some(value),
			Self::Clear => None,
		}
	}
}

// ---- verbs ----

impl Contract for ContactBook {
	const PREFIX: &'static str = "contacts";

	fn verbs() -> Vec<Verb> {
		vec![
			Verb::read::<ContactsList>("contacts/list"),
			Verb::read::<ContactsUpdated>("contacts/updated"),
			Verb::read::<ContactsGet>("contacts/get"),
			Verb::read::<ContactsFind>("contacts/find"),
			Verb::write::<ContactsCreate>("contacts/create"),
			Verb::write::<ContactsUpdate>("contacts/update"),
		]
	}
	fn provider(&self) -> &dyn ProductProvider { &*self.provider }
	fn with_receipts(mut self, receipts: CallReceipts) -> Self {
		self.receipts = Some(receipts);
		self
	}
}

/// The contacts not archived, a page at a time.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn ContactsList(
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let contacts = ContactBook::of(&cx.caller)
		.await?
		.list(page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &contacts)
}

/// The contacts changed since a time.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn ContactsUpdated(
	/// The earliest change, ie `2026-07-01T00:00:00Z`.
	#[param]
	since: SmolStr,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let contacts = ContactBook::of(&cx.caller)
		.await?
		.list_updated(
			PrecisionDate::parse(&since)?.timestamp()?,
			page.map(PageCursor::new),
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &contacts)
}

/// One contact, `null` where there is none.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn ContactsGet(
	/// The contact's id.
	#[param(path)]
	contact: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let contact = ContactBook::of(&cx.caller)
		.await?
		.get(ContactId::parse(&contact)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &contact)
}

/// The contacts with an email address, which is in no log.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn ContactsFind(
	cx: ActionContext<ContactsFindInput>,
) -> Result<MediaBytes> {
	let contacts = ContactBook::of(&cx.caller)
		.await?
		.find_by_email(cx.input.email.trim().into())
		.await?;
	MediaBytes::serialize(MediaType::Json, &contacts)
}

/// The arguments of a [`ContactsFind`] call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ContactsFindInput {
	/// The address, in either case.
	pub email: SmolStr,
}

/// Add a contact.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn ContactsCreate(
	cx: ActionContext<ContactsCreateInput>,
) -> Result<MediaBytes> {
	let ContactsCreateInput { details, token } = cx.input;
	let contact = ContactBook::of(&cx.caller)
		.await?
		.create(details, token.map_or_else(CallToken::mint, CallToken::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &contact)
}

/// The arguments of a [`ContactsCreate`] call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ContactsCreateInput {
	pub details: ContactDetails,
	/// Names this act, so asking again under it makes no second contact.
	#[serde(default)]
	pub token: Option<SmolStr>,
}

/// Change a contact, a field left out kept as it is.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn ContactsUpdate(
	cx: ActionContext<ContactsUpdateInput>,
) -> Result<MediaBytes> {
	let ContactsUpdateInput { contact, update } = cx.input;
	let contact = ContactBook::of(&cx.caller)
		.await?
		.update(contact, update)
		.await?;
	MediaBytes::serialize(MediaType::Json, &contact)
}

/// The arguments of a [`ContactsUpdate`] call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ContactsUpdateInput {
	pub contact: ContactId,
	pub update: ContactUpdate,
}

#[cfg(test)]
mod test {
	use super::*;

	/// A field left out, one cleared and one set are three different things.
	#[beet::test]
	fn updates_read_as_json() {
		let input = serde_json::from_str::<ContactsUpdateInput>(
			r#"{
				"contact": "42",
				"update": { "email": { "Set": "ada@example.com" }, "phone": "Clear" }
			}"#,
		)
		.unwrap();
		input.contact.xpect_eq(ContactId::parse("42").unwrap());
		input.update.xpect_eq(ContactUpdate {
			email: FieldUpdate::Set("ada@example.com".into()),
			phone: FieldUpdate::Clear,
			..default()
		});
	}

	#[beet::test]
	fn updates_apply() {
		FieldUpdate::Keep.apply(Some(1)).xpect_eq(Some(1));
		FieldUpdate::Set(2).apply(Some(1)).xpect_eq(Some(2));
		FieldUpdate::Clear.apply(Some(1)).xpect_eq(None);
	}
}
