//! The contacts of a [`XeroOrganization`], customers and suppliers alike, by
//! [contacts](https://developer.xero.com/documentation/api/accounting/contacts).
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

impl XeroOrganization {
	/// What was tried for a company beside the contact's name.
	const NO_COMPANY: &'static str =
		"a contact has one `Name`, a person's or a company's";

	/// Every contact not archived that `term` finds in its names or address, in
	/// either case.
	async fn search_contacts(
		&self,
		action: &'static str,
		term: &str,
	) -> Result<Vec<Contact>> {
		let mut found = Vec::new();
		let mut page = None;
		loop {
			let request = Self::listing("Contacts", page.as_ref())
				.with_param("searchTerm", term);
			let response = self.api.send(action, request, Resend::Safe).await?;
			let answer = WireReply::<WireContact>::read(&response)?
				.paged(|contact| contact.read()?.xsome().xok())?;
			found.extend(answer.items);
			match answer.next {
				Some(next) => page = Some(next),
				None => return found.xok(),
			}
		}
	}

	/// A refusal as [`ContactError::Taken`] where another contact, not `own`,
	/// has this name, which the refusal says in prose alone.
	async fn explain_name<T>(
		&self,
		answer: Result<T>,
		name: Option<&SmolStr>,
		own: Option<&ContactId>,
	) -> Result<T> {
		let err = match answer {
			Err(err) if Self::is_failure(&err, ApiFailureKind::Invalid) => err,
			answer => return answer,
		};
		let Some(name) = name else {
			return Err(err);
		};
		let is_same = |contact: &Contact| {
			Some(&contact.id) != own
				&& contact.details.display_name.as_ref().is_some_and(|held| {
					held.to_lowercase() == name.to_lowercase()
				})
		};
		match self.search_contacts("find contact", name).await {
			Ok(found) if found.iter().any(is_same) => {
				Err(ContactError::Taken {
					field: "display_name".into(),
				}
				.into())
			}
			_ => Err(err),
		}
	}

	/// The fields `update` changes, an emptied one written as no text.
	fn write_contact(&self, update: &ContactUpdate) -> Result<Json> {
		if update.company_name != FieldUpdate::Keep {
			return Err(Unsupported {
				product: Xero::ID,
				ability: "company name".into(),
				tried: Self::NO_COMPANY,
			}
			.into());
		}
		let is_unnamed = match &update.display_name {
			FieldUpdate::Keep => false,
			FieldUpdate::Set(name) => name.trim().is_empty(),
			FieldUpdate::Clear => true,
		};
		if is_unnamed {
			return Err(Self::missing_name());
		}
		let mut body = json!({});
		for (key, field) in [
			("Name", &update.display_name),
			("FirstName", &update.given_name),
			("LastName", &update.family_name),
			("EmailAddress", &update.email),
		] {
			match field {
				FieldUpdate::Keep => {}
				FieldUpdate::Set(text) => body[key] = json!(text),
				FieldUpdate::Clear => body[key] = json!(""),
			}
		}
		let phone = match &update.phone {
			FieldUpdate::Keep => return body.xok(),
			FieldUpdate::Set(phone) => phone.as_str(),
			FieldUpdate::Clear => "",
		};
		body["Phones"] = json!([WirePhone::write(phone)]);
		body.xok()
	}

	/// The one field a contact must have.
	fn missing_name() -> BevyError {
		ContactError::Missing {
			field: "display_name".into(),
		}
		.into()
	}
}

impl ContactProvider for XeroOrganization {
	fn lacks(&self, ability: ContactAbility) -> Option<&'static str> {
		match ability {
			ContactAbility::CustomFields => {
				Some("a contact holds Xero's own fields and no others")
			}
			_ => None,
		}
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<Contact>> {
		let api = self.api.clone();
		Box::pin(async move {
			let request = Self::listing("Contacts", page.as_ref());
			let response =
				api.send("list contacts", request, Resend::Safe).await?;
			WireReply::<WireContact>::read(&response)?
				.paged(|contact| contact.read()?.xsome().xok())
		})
	}

	fn get(&self, id: ContactId) -> Reply<Option<Contact>> {
		let api = self.api.clone();
		Box::pin(async move {
			let action = "get contact";
			let request = Request::get(format!("Contacts/{id}"));
			match api.send(action, request, Resend::Safe).await {
				Ok(response) => {
					WireReply::<WireContact>::one(action, &response)?
						.read()?
						.xsome()
						.xok()
				}
				Err(err)
					if Self::is_failure(&err, ApiFailureKind::NotFound) =>
				{
					None.xok()
				}
				Err(err) => Err(err),
			}
		})
	}

	fn find_by_email(&self, email: SmolStr) -> Reply<Vec<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			let sought = email.to_lowercase();
			if sought.is_empty() {
				return Vec::new().xok();
			}
			// the search is of every name too, and of any part of one
			this.search_contacts("find contact", &email)
				.await?
				.into_iter()
				.filter(|contact| {
					contact
						.details
						.email
						.as_ref()
						.is_some_and(|held| held.to_lowercase() == sought)
				})
				.collect::<Vec<_>>()
				.xok()
		})
	}

	/// `PUT` alone, since `POST` overwrites a contact of the same name.
	fn create(
		&self,
		details: ContactDetails,
		token: CallToken,
	) -> Reply<Contact> {
		let this = self.clone();
		Box::pin(async move {
			let action = "create contact";
			let set = |field: Option<SmolStr>| match field {
				Some(text) => FieldUpdate::Set(text),
				None => FieldUpdate::Keep,
			};
			let update = ContactUpdate {
				given_name: set(details.given_name),
				family_name: set(details.family_name),
				display_name: set(details.display_name.clone()),
				email: set(details.email),
				phone: set(details.phone),
				company_name: set(details.company_name),
				custom_fields: default(),
			};
			let body = this.write_contact(&update)?;
			let name = details.display_name.ok_or_else(Self::missing_name)?;
			let body = json!({ "Contacts": [body] });
			let answer = this
				.write(action, Request::put("Contacts"), &body, &token)
				.await
				.and_then(|response| {
					WireReply::<WireContact>::one(action, &response)
				});
			this.explain_name(answer, Some(&name), None).await?.read()
		})
	}

	fn update(&self, id: ContactId, update: ContactUpdate) -> Reply<Contact> {
		let this = self.clone();
		Box::pin(async move {
			let action = "update contact";
			let mut body = this.write_contact(&update)?;
			body["ContactID"] = json!(id.as_str());
			let body = json!({ "Contacts": [body] });
			let request = Request::post(format!("Contacts/{id}"));
			let answer = this
				.write(action, request, &body, &CallToken::mint())
				.await
				.and_then(|response| {
					WireReply::<WireContact>::one(action, &response)
				});
			let name = match &update.display_name {
				FieldUpdate::Set(name) => Some(name),
				_ => None,
			};
			this.explain_name(answer, name, Some(&id)).await?.read()
		})
	}

	/// Those archived among them, since archiving is a change.
	fn list_updated(
		&self,
		since: Timestamp,
		page: Option<PageCursor>,
	) -> Reply<Paged<Contact>> {
		let api = self.api.clone();
		Box::pin(async move {
			let request = Self::listing("Contacts", page.as_ref())
				.with_param("includeArchived", "true");
			let request = Self::modified_since(request, Some(since));
			let response = api
				.send("list updated contacts", request, Resend::Safe)
				.await?;
			WireReply::<WireContact>::read(&response)?.paged(|contact| {
				contact
					.read()?
					.xsome()
					.filter(|contact| {
						contact.updated.is_none_or(|updated| updated >= since)
					})
					.xok()
			})
		})
	}
}
