//! The contacts of an org, by its
//! [REST guide](https://developer.salesforce.com/docs/atlas.en-us.api_rest.meta/api_rest/using_resources_working_with_records.htm).
use crate::client::*;
use crate::prelude::*;
use crate::soql::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

impl SalesforceClient {
	/// What is asked of a contact, whatever fields the org has made, those its
	/// user may not see left out.
	const FIELDS: &'static str = "Id, FirstName, LastName, Email, Phone, \
		Account.Name, IsDeleted, MasterRecordId, SystemModstamp, \
		FIELDS(CUSTOM)";

	fn contact_query() -> Soql {
		Soql::new(Self::FIELDS, "Contact", Soql::CUSTOM_ROWS)
	}

	/// A page of contacts.
	async fn contacts(
		&self,
		action: &'static str,
		query: Soql,
	) -> Result<Paged<Contact>> {
		let (found, next) =
			Self::query::<WireContact>(&self.api, action, query).await?;
		Paged {
			items: found
				.into_iter()
				.map(WireContact::read)
				.collect::<Result<Vec<_>>>()?,
			next,
		}
		.xok()
	}

	/// The contact `id` names, deleted or not, or the one it was merged into.
	async fn contact(
		&self,
		action: &'static str,
		id: &ContactId,
	) -> Result<Option<Contact>> {
		/// More merges than any one contact goes through.
		const MERGES: usize = 20;
		let mut id = SmolStr::new(id.as_str());
		for _ in 0..MERGES {
			if !Soql::is_id(&id) {
				return None.xok();
			}
			let query = Self::contact_query().with_deleted().equal("Id", &id);
			let found = Self::query::<WireContact>(&self.api, action, query);
			let found = match found.await {
				Err(err)
					if Self::is_failure(&err, ApiFailureKind::NotFound) =>
				{
					return None.xok();
				}
				found => found?.0.into_iter().next(),
			};
			match found {
				None => return None.xok(),
				Some(WireContact {
					master_record_id: Some(master),
					..
				}) => id = master,
				Some(found) => return found.read()?.xsome().xok(),
			}
		}
		Err(Self::invalid(action, None, "it was merged without end"))
	}

	/// The account of this name, which must be the one there is: a company is
	/// a record of its own, and one made or guessed here would be another's to
	/// put right.
	async fn company(
		&self,
		action: &'static str,
		name: &str,
	) -> Result<SmolStr> {
		let query = Soql::new("Id, Name", "Account", 2).equal("Name", name);
		let (found, _) =
			Self::query::<WireNamed>(&self.api, action, query).await?;
		let refused = |message: &str| {
			Self::invalid(action, Some("company_name".into()), message)
		};
		match found.as_slice() {
			[one] => one.id.clone().xok(),
			[] => Err(refused("no account has that name, so make it first")),
			_ => Err(refused("several accounts have that name")),
		}
	}

	/// The fields writing what `update` changes, an emptied one as null.
	///
	/// # Errors
	/// Errors for what a contact has no field for, and for what is no single
	/// value.
	async fn fields(
		&self,
		action: &'static str,
		update: ContactUpdate,
	) -> Result<Json> {
		// 1. what is refused with nothing asked
		if update.display_name != FieldUpdate::Keep {
			return Err(Unsupported {
				product: Salesforce::ID,
				ability: "display name".into(),
				tried: "a contact's name is made of its first and last",
			}
			.into());
		}
		let mut fields = serde_json::Map::new();
		for (name, value) in update.custom_fields {
			let refused = |message: String| {
				Self::invalid(action, Some(name.clone()), message)
			};
			if !WireContact::is_custom(&name) {
				return Err(refused(format!(
					"`{name}` is no field of the org's own, whose names end \
					 in `__c`"
				)));
			}
			let value = match value {
				FieldUpdate::Keep => continue,
				FieldUpdate::Clear => Json::Null,
				FieldUpdate::Set(
					value @ (Value::Bytes(_) | Value::Map(_) | Value::List(_)),
				) => {
					return Err(refused(format!(
						"`{name}` holds one value, several options being \
						 written `one;two`, and not a {}",
						value.kind()
					)));
				}
				FieldUpdate::Set(value) => json!(value),
			};
			fields.insert(name.to_string(), value);
		}
		for (name, value) in [
			("FirstName", update.given_name),
			("LastName", update.family_name),
			("Email", update.email),
			("Phone", update.phone),
		] {
			let value = match value {
				FieldUpdate::Keep => continue,
				FieldUpdate::Set(text) if !text.trim().is_empty() => {
					json!(text.trim())
				}
				_ if name == "LastName" => {
					return Err(Self::nameless());
				}
				_ => Json::Null,
			};
			fields.insert(name.into(), value);
		}
		// 2. the company, which is asked for
		let company = match update.company_name {
			FieldUpdate::Keep => return Json::Object(fields).xok(),
			FieldUpdate::Set(name) if !name.trim().is_empty() => {
				json!(self.company(action, name.trim()).await?)
			}
			_ => Json::Null,
		};
		fields.insert("AccountId".into(), company);
		Json::Object(fields).xok()
	}

	fn nameless() -> BevyError {
		ContactError::Missing {
			field: "family_name".into(),
		}
		.into()
	}

	/// A refusal as [`ContactError::Taken`] where a rule of the org's own keeps
	/// a second contact out and another does hold the address.
	async fn explain_taken<T>(
		&self,
		action: &'static str,
		answer: Result<T>,
		fields: &Json,
		own: Option<&ContactId>,
	) -> Result<T> {
		let err = match answer {
			Err(err) if Self::is_failure(&err, ApiFailureKind::Conflict) => err,
			answer => return answer,
		};
		let holders = match fields["Email"].as_str() {
			Some(email) => {
				let query = Self::contact_query().equal("Email", email);
				self.contacts(action, query).await?.items
			}
			None => Vec::new(),
		};
		// an id given as 15 characters is answered as 18
		let is_own = |holder: &Contact| {
			own.is_some_and(|own| holder.id.as_str().starts_with(own.as_str()))
		};
		match holders.iter().any(|holder| !is_own(holder)) {
			true => Err(ContactError::Taken {
				field: "email".into(),
			}
			.into()),
			false => Err(err),
		}
	}
}

impl ContactProvider for SalesforceClient {
	fn lacks(&self, ability: ContactAbility) -> Option<&'static str> {
		match ability {
			ContactAbility::Keyed => Some(
				"only a field the org makes for it could tell a second from \
				 a first",
			),
			_ => None,
		}
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			let query = Self::contact_query().after(page.as_ref())?;
			this.contacts("list contacts", query).await
		})
	}

	fn get(&self, id: ContactId) -> Reply<Option<Contact>> {
		let this = self.clone();
		Box::pin(async move { this.contact("get contact", &id).await })
	}

	/// A comparison being
	/// [in any case](https://developer.salesforce.com/docs/atlas.en-us.soql_sosl.meta/soql_sosl/sforce_api_calls_soql_select_comparisonoperators.htm).
	fn find_by_email(&self, email: SmolStr) -> Reply<Vec<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			let email = email.trim();
			if email.is_empty() {
				return Vec::new().xok();
			}
			let query = Self::contact_query().equal("Email", email);
			this.contacts("find contact", query).await?.items.xok()
		})
	}

	fn create(&self, details: ContactDetails, _: CallToken) -> Reply<Contact> {
		let this = self.clone();
		Box::pin(async move {
			let action = "create contact";
			if details.family_name.is_none() {
				return Err(Self::nameless());
			}
			// 1. as an update of nothing
			let asked = details.clone();
			let set = |field: Option<SmolStr>| match field {
				Some(text) => FieldUpdate::Set(text),
				None => FieldUpdate::Keep,
			};
			let update = ContactUpdate {
				given_name: set(details.given_name),
				family_name: set(details.family_name),
				display_name: set(details.display_name),
				email: set(details.email),
				phone: set(details.phone),
				company_name: set(details.company_name),
				custom_fields: details
					.custom_fields
					.into_iter()
					.map(|(name, value)| (name, FieldUpdate::Set(value)))
					.collect(),
			};
			let fields = this.fields(action, update).await?;
			// 2. once, the org's own rules against a second left to stand
			let request = Request::post("sobjects/Contact")
				.with_body(Body::from_json(&fields)?)
				.with_content_type(MediaType::Json);
			let resend = Resend::Once {
				look: "find the contact by its address or name",
			};
			let answer = this.api.send(action, request, resend).await;
			let created = this
				.explain_taken(action, answer, &fields, None)
				.await?
				.json::<WireCreated>()?;
			let id = ContactId::parse(&created.id)?;
			// 3. whole, since only its id was answered
			match this.contact(action, &id).await {
				Ok(Some(contact)) => contact.xok(),
				// it was made, whatever became of this read
				_ => Contact {
					id,
					details: asked,
					archived: false,
					updated: None,
				}
				.xok(),
			}
		})
	}

	fn update(&self, id: ContactId, update: ContactUpdate) -> Reply<Contact> {
		let this = self.clone();
		Box::pin(async move {
			let action = "update contact";
			if !Soql::is_id(id.as_str()) {
				return Err(Self::invalid(
					action,
					Some("id".into()),
					format!("`{id}` is no id of a contact"),
				));
			}
			let fields = this.fields(action, update).await?;
			// nothing to change is nothing to send
			if fields.as_object().is_some_and(|fields| !fields.is_empty()) {
				let url = Url::parse("sobjects/Contact")?.push(id.as_str());
				let request = Request::patch(url)
					.with_body(Body::from_json(&fields)?)
					.with_content_type(MediaType::Json);
				let answer = this.api.send(action, request, Resend::Safe).await;
				// answered with nothing
				this.explain_taken(action, answer, &fields, Some(&id))
					.await?;
			}
			this.contact(action, &id).await?.ok_or_else(|| {
				Self::invalid(action, None, "it is not there to be read again")
			})
		})
	}

	fn list_updated(
		&self,
		since: Timestamp,
		page: Option<PageCursor>,
	) -> Reply<Paged<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			let query = Self::contact_query()
				.changed_since(since)
				.after(page.as_ref())?;
			let mut found =
				this.contacts("list updated contacts", query).await?;
			// a query tells a time by the second
			found.items.retain(|contact| {
				contact.updated.is_none_or(|updated| updated >= since)
			});
			found.xok()
		})
	}
}
