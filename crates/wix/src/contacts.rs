//! The [contacts](https://dev.wix.com/docs/api-reference/crm/members-contacts/contacts/contacts-v5/introduction)
//! of a [`WixClient`]: whoever bought there, booked, wrote, joined or was added
//! by hand.
use crate::prelude::*;
use crate::product::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireContact {
	pub id: SmolStr,
	/// Counts its changes, each naming the one it is made to.
	revision: Option<SmolStr>,
	pub updated_date: WireTime,
	name: Option<WireName>,
	email: Option<WireEmail>,
	phone: Option<WirePhone>,
	company: Option<WireCompany>,
}

#[derive(Default, Clone, Deserialize)]
struct WireName {
	first: Option<SmolStr>,
	last: Option<SmolStr>,
}

#[derive(Clone, Deserialize)]
struct WireEmail {
	email: Option<SmolStr>,
}

#[derive(Clone, Deserialize)]
struct WirePhone {
	tag: Option<SmolStr>,
	phone: Option<SmolStr>,
}

#[derive(Default, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireCompany {
	name: Option<SmolStr>,
	job_title: Option<SmolStr>,
}

#[derive(Deserialize)]
struct WireOneContact {
	contact: WireContact,
}

impl WireContact {
	fn details(&self) -> ContactDetails {
		let name = self.name.clone().unwrap_or_default();
		ContactDetails {
			given_name: WireText::read(name.first),
			family_name: WireText::read(name.last),
			display_name: None,
			email: WireText::read(
				self.email.clone().and_then(|email| email.email),
			),
			phone: WireText::read(
				self.phone.clone().and_then(|phone| phone.phone),
			),
			company_name: WireText::read(
				self.company.clone().and_then(|company| company.name),
			),
			custom_fields: default(),
		}
	}

	pub fn read(self) -> Result<Contact> {
		Contact {
			id: ContactId::parse(&self.id)?,
			details: self.details(),
			archived: false,
			updated: Some(self.updated_date.0),
		}
		.xok()
	}

	/// What `update` changes, as
	/// [Update Contact](https://dev.wix.com/docs/api-reference/crm/members-contacts/contacts/contacts-v5/update-contact)
	/// takes it. Each part it changes is sent whole, with whatever else this
	/// holds of it.
	fn change(&self, update: ContactUpdate) -> Json {
		let held = self.details();
		let mut change = json!({ "revision": self.revision });
		let is_changed =
			|field: &FieldUpdate<SmolStr>| *field != FieldUpdate::Keep;
		if is_changed(&update.given_name) || is_changed(&update.family_name) {
			change["name"] = json!({
				"first": update.given_name.apply(held.given_name),
				"last": update.family_name.apply(held.family_name),
			});
		}
		if is_changed(&update.email) {
			change["email"] = match update.email.apply(held.email) {
				Some(email) => json!({ "email": email }),
				None => Json::Null,
			};
		}
		if is_changed(&update.phone) {
			change["phone"] = match update.phone.apply(held.phone) {
				Some(phone) => WixClient::phone(
					phone,
					self.phone.as_ref().and_then(|phone| phone.tag.clone()),
				),
				None => Json::Null,
			};
		}
		if is_changed(&update.company_name) {
			let company = self.company.clone().unwrap_or_default();
			change["company"] = json!({
				"name": update.company_name.apply(held.company_name),
				"jobTitle": company.job_title,
			});
		}
		change
	}
}

impl WixClient {
	const CONTACTS: &'static str = "contacts/v5/contacts";

	/// Contacts by when each was made, or when it last changed.
	pub(crate) fn contacts(since: Option<Timestamp>) -> Listing {
		Listing::new("list contacts", "contacts/v5/contacts/query", match since
		{
			Some(_) => "updatedDate",
			None => "createdDate",
		})
		.since("updatedDate", since)
	}

	fn phone(phone: SmolStr, tag: Option<SmolStr>) -> Json {
		json!({ "phone": phone, "tag": tag.unwrap_or("OTHER".into()) })
	}

	async fn find_contact(
		&self,
		action: &'static str,
		id: &str,
	) -> Result<Option<WireContact>> {
		self.find::<WireOneContact>(action, Self::CONTACTS, id, &[])
			.await?
			.map(|found| found.contact)
			.xok()
	}

	/// # Errors
	/// Errors for what a contact has no place for.
	fn check_writable(has_display_name: bool, has_custom: bool) -> Result {
		if has_display_name {
			return Err(Self::unsupported(
				"display name",
				"a contact has a first and a last name, and no other",
			));
		}
		match has_custom {
			true => Err(Self::unsupported("custom fields", Self::NO_CUSTOM)),
			false => OK,
		}
	}

	const NO_CUSTOM: &'static str = "a contact has them, in namespaces that Wix's reference does not say \
		 how to write to";

	/// Say which of the two that tell contacts apart another has, where that is
	/// why `answer` was refused.
	async fn explain_taken(
		&self,
		answer: Result<ApiResponse>,
		email: Option<&SmolStr>,
		phone: Option<&SmolStr>,
	) -> Result<ApiResponse> {
		let is_taken = answer
			.as_ref()
			.err()
			.and_then(Self::refusal)
			.is_some_and(|failure| failure.code == WixReader::DUPLICATE);
		if !is_taken {
			return answer;
		}
		let is_email = match (email, phone) {
			(Some(email), Some(_)) => {
				!self.contacts_at(email).await?.is_empty()
			}
			(email, _) => email.is_some(),
		};
		Err(ContactError::Taken {
			field: match is_email {
				true => "email",
				false => "phone",
			}
			.into(),
		}
		.into())
	}

	/// Those whose main address is `email`, which Wix keeps in lower case.
	async fn contacts_at(&self, email: &str) -> Result<Vec<WireContact>> {
		let listing = Self::contacts(None)
			.matching("email.email", email.trim().to_lowercase());
		let mut found = Vec::new();
		let mut page = None;
		loop {
			let Paged { items, next } =
				self.page::<WireContact>(&listing, page.as_ref()).await?;
			found.extend(items);
			page = next;
			if page.is_none() {
				return found.xok();
			}
		}
	}

	async fn create_contact(&self, details: ContactDetails) -> Result<Contact> {
		const ACTION: &str = "create contact";
		Self::check_writable(
			details.display_name.is_some(),
			!details.custom_fields.is_empty(),
		)?;
		// 1. one of three it needs, a company being none of them
		let [given, family, email, phone, company] = [
			details.given_name,
			details.family_name,
			details.email,
			details.phone,
			details.company_name,
		]
		.map(WireText::read);
		if [&given, &family, &email, &phone]
			.iter()
			.all(|field| field.is_none())
		{
			return Err(ContactError::Missing {
				field: "email".into(),
			}
			.into());
		}
		// 2. what there is of it
		let mut contact = json!({});
		if given.is_some() || family.is_some() {
			contact["name"] = json!({ "first": given, "last": family });
		}
		if let Some(email) = &email {
			contact["email"] = json!({ "email": email });
		}
		if let Some(phone) = &phone {
			contact["phone"] = Self::phone(phone.clone(), None);
		}
		if let Some(company) = company {
			contact["company"] = json!({ "name": company });
		}
		// 3. a second of one address or number is refused
		let request = Request::post(Self::CONTACTS).with_json_body(
			&json!({ "contact": contact, "allowDuplicates": false }),
		)?;
		let answer = self
			.api
			.send(ACTION, request, Resend::Once {
				look: "find the contact by its email before adding it again",
			})
			.await;
		self.explain_taken(answer, email.as_ref(), phone.as_ref())
			.await?
			.json::<WireOneContact>()?
			.contact
			.read()
	}

	async fn update_contact(
		&self,
		id: ContactId,
		update: ContactUpdate,
	) -> Result<Contact> {
		const ACTION: &str = "update contact";
		Self::check_writable(
			update.display_name != FieldUpdate::Keep,
			!update.custom_fields.is_empty(),
		)?;
		let set = |field: &FieldUpdate<SmolStr>| match field {
			FieldUpdate::Set(text) => Some(text.clone()),
			_ => None,
		};
		let (email, phone) = (set(&update.email), set(&update.phone));
		// against what it now is, and once more where it changed between
		for _ in 0..2 {
			let held = self
				.find_contact(ACTION, id.as_str())
				.await?
				.ok_or_else(|| {
					Self::failure(
						ACTION,
						ApiFailureKind::NotFound,
						format!("there is no contact `{id}`"),
					)
				})?;
			if update == ContactUpdate::default() {
				return held.read();
			}
			let request = Request::patch(format!("{}/{id}", Self::CONTACTS))
				.with_json_body(&json!({
					"contact": held.change(update.clone()),
					"allowDuplicates": false,
				}))?;
			// sent again it would be refused for its own change
			let answer = self
				.api
				.send(ACTION, request, Resend::Once {
					look: "read the contact before changing it again",
				})
				.await;
			let answer = self
				.explain_taken(answer, email.as_ref(), phone.as_ref())
				.await;
			let is_stale =
				answer.as_ref().err().and_then(Self::refusal).is_some_and(
					|failure| failure.kind == ApiFailureKind::Conflict,
				);
			if !is_stale {
				return answer?.json::<WireOneContact>()?.contact.read();
			}
		}
		Err(ContactError::Conflict { id }.into())
	}
}

impl ContactProvider for WixClient {
	fn lacks(&self, ability: ContactAbility) -> Option<&'static str> {
		match ability {
			ContactAbility::ListUpdated => None,
			ContactAbility::CustomFields => Some(Self::NO_CUSTOM),
			ContactAbility::Keyed => Some(
				"a contact is made under no key: a second of one address or \
				 number is refused",
			),
		}
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			this.page::<WireContact>(&Self::contacts(None), page.as_ref())
				.await?
				.try_map(WireContact::read)
		})
	}

	fn get(&self, id: ContactId) -> Reply<Option<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			this.find_contact("get contact", id.as_str())
				.await?
				.map(WireContact::read)
				.transpose()
		})
	}

	fn find_by_email(&self, email: SmolStr) -> Reply<Vec<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			this.contacts_at(&email)
				.await?
				.into_iter()
				.map(WireContact::read)
				.collect()
		})
	}

	/// With no consent, so nobody is mailed for being kept.
	fn create(&self, details: ContactDetails, _: CallToken) -> Reply<Contact> {
		let this = self.clone();
		Box::pin(async move { this.create_contact(details).await })
	}

	fn update(&self, id: ContactId, update: ContactUpdate) -> Reply<Contact> {
		let this = self.clone();
		Box::pin(async move { this.update_contact(id, update).await })
	}

	fn list_updated(
		&self,
		since: Timestamp,
		page: Option<PageCursor>,
	) -> Reply<Paged<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			this.page::<WireContact>(
				&Self::contacts(Some(since)),
				page.as_ref(),
			)
			.await?
			.try_map(WireContact::read)
		})
	}
}
