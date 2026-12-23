//! The contacts of a [`HubSpotClient`], by
//! [its guide](https://developers.hubspot.com/docs/api-reference/latest/crm/objects/contacts/guide).
use crate::client::*;
use crate::properties::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

impl HubSpotClient {
	fn contacts(segments: &[&str]) -> Result<Url> {
		Self::path("crm/objects", &[&["contacts"], segments].concat())
	}

	/// `request` with a body, for `action`.
	fn with_json(request: Request, body: &Json) -> Result<Request> {
		request
			.with_body(Body::from_json(body)?)
			.with_content_type(MediaType::Json)
			.xok()
	}

	/// The contact `id` names, by the property `by` where it is no id of its
	/// own, archived or not as asked.
	async fn read_contact(
		&self,
		action: &'static str,
		id: &str,
		by: Option<&str>,
		is_archived: bool,
	) -> Result<Option<Contact>> {
		let custom = self.custom().await?;
		let request = Request::get(Self::contacts(&[id])?)
			.with_param("properties", &custom.names().join(","))
			.with_param("archived", &is_archived.to_string());
		let request = match by {
			Some(by) => request.with_param("idProperty", by),
			None => request,
		};
		let answer = self.api.send(action, request, Resend::Safe).await;
		match Self::found(answer)? {
			Some(response) => custom.contact(response.json()?)?.xsome().xok(),
			None => None.xok(),
		}
	}

	async fn with_email(
		&self,
		action: &'static str,
		email: &str,
	) -> Result<Option<Contact>> {
		match Self::address(email) {
			email if email.is_empty() => None.xok(),
			email => {
				self.read_contact(action, &email, Some("email"), false)
					.await
			}
		}
	}

	/// A refusal as [`ContactError::Taken`] where another holds the address,
	/// how HubSpot words it being documented nowhere.
	async fn explain_taken<T>(
		&self,
		action: &'static str,
		answer: Result<T>,
		properties: &Json,
		own: Option<&ContactId>,
	) -> Result<T> {
		let err = match answer {
			Err(err)
				if Self::is_failure(&err, ApiFailureKind::Conflict)
					|| Self::is_failure(&err, ApiFailureKind::Invalid) =>
			{
				err
			}
			answer => return answer,
		};
		let holder = match properties["email"].as_str() {
			Some(email) => self.with_email(action, email).await?,
			None => None,
		};
		match holder.is_some_and(|holder| own != Some(&holder.id)) {
			true => Err(ContactError::Taken {
				field: "email".into(),
			}
			.into()),
			false => Err(err),
		}
	}

	/// A page of contacts not archived, every one there is, by id.
	pub async fn list_contacts(
		&self,
		action: &'static str,
		custom: &CustomProperties,
		page: Option<&PageCursor>,
	) -> Result<WirePage<WireContact>> {
		let request = Request::get(Self::contacts(&[])?)
			.with_param("limit", &Self::PAGE.to_string())
			.with_param("properties", &custom.names().join(","));
		let request = match page {
			Some(page) => request.with_param("after", page.as_str()),
			None => request,
		};
		self.api.send(action, request, Resend::Safe).await?.json()
	}

	/// A page of contacts last changed at or after `since`, and where to go on.
	///
	/// By
	/// [search](https://developers.hubspot.com/docs/api-reference/latest/crm/search-the-crm),
	/// each page asked for from the last id seen and not by its place, so one
	/// that changes meanwhile moves no other past a page and the 10,000 any one
	/// query answers are never met.
	pub async fn search_updated(
		&self,
		action: &'static str,
		since: Timestamp,
		page: Option<&PageCursor>,
	) -> Result<(Vec<WireContact>, Option<PageCursor>)> {
		let after = page.map_or("0", PageCursor::as_str);
		let body = json!({
			"filterGroups": [{ "filters": [
				{
					"propertyName": "lastmodifieddate",
					"operator": "GTE",
					"value": since.millis().to_string(),
				},
				{
					"propertyName": "hs_object_id",
					"operator": "GT",
					"value": after,
				},
			] }],
			"sorts": [{
				"propertyName": "hs_object_id",
				"direction": "ASCENDING",
			}],
			"limit": Self::PAGE,
		});
		let request = Self::with_json(
			Request::post(Self::contacts(&["search"])?),
			&body,
		)?;
		let found = self
			.api
			.send(action, request, Resend::Safe)
			.await?
			.json::<WirePage<WireContact>>()?;
		let next = found
			.next()
			.and_then(|_| found.results.last())
			.map(|last| PageCursor::new(last.id.clone()));
		(found.results, next).xok()
	}

	/// The contacts of these ids as they are now, those archived left out.
	///
	/// By a batch, whose body holds any number of properties, where a search
	/// holds 3,000 characters.
	async fn read_batch(
		&self,
		action: &'static str,
		ids: Vec<SmolStr>,
	) -> Result<Vec<Contact>> {
		if ids.is_empty() {
			return Vec::new().xok();
		}
		let custom = self.custom().await?;
		let body = json!({
			"properties": custom.names(),
			"propertiesWithHistory": [],
			"inputs": ids
				.iter()
				.map(|id| json!({ "id": id.as_str() }))
				.collect::<Vec<_>>(),
		});
		let request = Self::with_json(
			Request::post(Self::contacts(&["batch", "read"])?),
			&body,
		)?;
		self.api
			.send(action, request, Resend::Safe)
			.await?
			.json::<WirePage<WireContact>>()?
			.results
			.into_iter()
			.map(|contact| custom.contact(contact))
			.collect()
	}
}

impl ContactProvider for HubSpotClient {
	fn lacks(&self, ability: ContactAbility) -> Option<&'static str> {
		match ability {
			ContactAbility::Keyed => Some("no key is documented"),
			_ => None,
		}
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			let custom = this.custom().await?;
			let page = this
				.list_contacts("list contacts", &custom, page.as_ref())
				.await?;
			Paged {
				next: page.next(),
				items: page
					.results
					.into_iter()
					.map(|contact| custom.contact(contact))
					.collect::<Result<Vec<_>>>()?,
			}
			.xok()
		})
	}

	fn get(&self, id: ContactId) -> Reply<Option<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			let read = async |is_archived: bool| {
				this.read_contact("get contact", id.as_str(), None, is_archived)
					.await
			};
			match read(false).await? {
				Some(contact) => Some(contact).xok(),
				None => read(true).await,
			}
		})
	}

	fn find_by_email(&self, email: SmolStr) -> Reply<Vec<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			this.with_email("find contact", &email)
				.await?
				.into_iter()
				.collect::<Vec<_>>()
				.xok()
		})
	}

	/// With no consent, being kept being no permission to be mailed.
	fn create(&self, details: ContactDetails, _: CallToken) -> Reply<Contact> {
		let this = self.clone();
		Box::pin(async move {
			let action = "create contact";
			// 1. one of the three it requires
			let is_given =
				[&details.email, &details.given_name, &details.family_name]
					.into_iter()
					.flatten()
					.any(|text| !text.trim().is_empty());
			if !is_given {
				let field = "email".into();
				return Err(ContactError::Missing { field }.into());
			}
			// 2. as an update of nothing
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
			let custom = this.custom_for(&update).await?;
			let properties = custom.write(action, update)?;
			// 3. a second of one address is refused, and never written over
			let request = Self::with_json(
				Request::post(Self::contacts(&[])?),
				&json!({ "properties": properties }),
			)?;
			let resend = Resend::Once {
				look: "find the contact by its address or name",
			};
			let answer = this.api.send(action, request, resend).await;
			let created = this
				.explain_taken(action, answer, &properties, None)
				.await?
				.json::<WireContact>()
				.and_then(|created| custom.contact(created))?;
			// 4. whole, which the answer to a write is not said to be
			match this
				.read_contact(action, created.id.as_str(), None, false)
				.await
			{
				Ok(Some(contact)) => contact.xok(),
				// it was made, whatever became of this read
				_ => created.xok(),
			}
		})
	}

	fn update(&self, id: ContactId, update: ContactUpdate) -> Reply<Contact> {
		let this = self.clone();
		Box::pin(async move {
			let action = "update contact";
			let custom = this.custom_for(&update).await?;
			let properties = custom.write(action, update)?;
			let request = Self::with_json(
				Request::patch(Self::contacts(&[id.as_str()])?),
				&json!({ "properties": properties }),
			)?;
			let answer = this.api.send(action, request, Resend::Safe).await;
			// another id where the two were merged
			let id = this
				.explain_taken(action, answer, &properties, Some(&id))
				.await?
				.json::<WireContact>()?
				.id;
			this.read_contact(action, &id, None, false)
				.await?
				.ok_or_else(|| {
					Self::invalid(action, None, "it was archived meanwhile")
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
			let action = "list updated contacts";
			let (found, next) =
				this.search_updated(action, since, page.as_ref()).await?;
			let ids = found.into_iter().map(|contact| contact.id).collect();
			Paged {
				items: this.read_batch(action, ids).await?,
				next,
			}
			.xok()
		})
	}
}
