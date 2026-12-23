//! The profiles of a [`KlaviyoClient`] as contacts, by
//! [profiles](https://developers.klaviyo.com/en/reference/profiles_api_overview).
use crate::client::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

impl WireProfile {
	/// As a contact, whatever is empty left out.
	fn contact(self) -> Result<Contact> {
		let held =
			|field: Option<SmolStr>| field.filter(|text| !text.is_empty());
		let mut custom_fields = self.attributes.properties.unwrap_or_default();
		custom_fields.retain(|_, value| !value.is_null());
		Contact {
			id: ContactId::parse(&self.id)?,
			archived: false,
			updated: self.attributes.updated,
			details: ContactDetails {
				given_name: held(self.attributes.first_name),
				family_name: held(self.attributes.last_name),
				display_name: None,
				email: held(self.attributes.email),
				phone: held(self.attributes.phone_number),
				company_name: held(self.attributes.organization),
				custom_fields,
			},
		}
		.xok()
	}
}

impl KlaviyoClient {
	/// The resource writing what `update` changes.
	///
	/// # Errors
	/// Errors with nothing sent for what a profile has no field for.
	fn write_profile(update: ContactUpdate) -> Result<Json> {
		if update.display_name != FieldUpdate::Keep {
			return Err(Unsupported {
				product: Klaviyo::ID,
				ability: "display name".into(),
				tried: "a profile has a first and a last name",
			}
			.into());
		}
		// 1. its own fields, an emptied one as null
		let mut attributes = json!({});
		for (field, value) in [
			("first_name", update.given_name),
			("last_name", update.family_name),
			("email", update.email),
			("phone_number", update.phone),
			("organization", update.company_name),
		] {
			attributes[field] = match value {
				FieldUpdate::Keep => continue,
				FieldUpdate::Set(text) if !text.trim().is_empty() => {
					json!(text)
				}
				_ => Json::Null,
			};
		}
		// 2. its custom properties, each emptied by its name
		let mut unset = Vec::new();
		for (key, value) in update.custom_fields {
			match value {
				FieldUpdate::Keep => {}
				FieldUpdate::Set(value) => {
					attributes["properties"][key.as_str()] = json!(value);
				}
				FieldUpdate::Clear => unset.push(key),
			}
		}
		let mut data = json!({ "type": "profile", "attributes": attributes });
		if !unset.is_empty() {
			data["meta"] = json!({ "patch_properties": { "unset": unset } });
		}
		data.xok()
	}

	/// A refusal as [`ContactError::Taken`], naming whichever of the two that
	/// tell profiles apart another holds.
	async fn explain_taken<T>(
		&self,
		answer: Result<T>,
		data: &Json,
		own: Option<&ContactId>,
	) -> Result<T> {
		let err = match answer {
			Err(err) if Self::is_failure(&err, ApiFailureKind::Conflict) => err,
			answer => return answer,
		};
		let held = |field: &str| data["attributes"][field].as_str();
		let is_email = match held("email") {
			Some(email) => self
				.with_email("find contact", email)
				.await?
				.iter()
				.any(|held| own.is_none_or(|own| held.id != own.as_str())),
			None => false,
		};
		let field = match (is_email, held("phone_number")) {
			(true, _) => "email",
			(false, Some(_)) => "phone",
			(false, None) => return Err(err),
		};
		Err(ContactError::Taken {
			field: field.into(),
		}
		.into())
	}

	async fn with_email(
		&self,
		action: &'static str,
		email: &str,
	) -> Result<Vec<WireProfile>> {
		let query = ProfileQuery {
			filter: Self::by_email([email]).xsome(),
			..default()
		};
		self.profiles(action, None, query).await?.data.xok()
	}
}

impl ContactProvider for KlaviyoClient {
	fn lacks(&self, ability: ContactAbility) -> Option<&'static str> {
		match ability {
			ContactAbility::Keyed => Some("no key is documented"),
			_ => None,
		}
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			let query = ProfileQuery {
				sort: Some("id"),
				cursor: page.as_ref().map(PageCursor::as_str),
				..default()
			};
			let page = this.profiles("list contacts", None, query).await?;
			Paged {
				next: page.next()?.map(PageCursor::new),
				items: page
					.data
					.into_iter()
					.map(WireProfile::contact)
					.collect::<Result<Vec<_>>>()?,
			}
			.xok()
		})
	}

	fn get(&self, id: ContactId) -> Reply<Option<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			let request = Request::get(Self::path("profiles", &[id.as_str()])?);
			let answer =
				this.api.send("get contact", request, Resend::Safe).await;
			match Self::found(answer)? {
				Some(response) => response
					.json::<WireDocument<WireProfile>>()?
					.data
					.contact()?
					.xsome()
					.xok(),
				None => None.xok(),
			}
		})
	}

	fn find_by_email(&self, email: SmolStr) -> Reply<Vec<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			this.with_email("find contact", &email)
				.await?
				.into_iter()
				.map(WireProfile::contact)
				.collect()
		})
	}

	/// With no consent, so nobody is mailed for being kept.
	fn create(&self, details: ContactDetails, _: CallToken) -> Reply<Contact> {
		let this = self.clone();
		Box::pin(async move {
			// 1. what tells one profile from another
			let is_given = |field: &Option<SmolStr>| {
				field.as_ref().is_some_and(|text| !text.trim().is_empty())
			};
			if !is_given(&details.email) && !is_given(&details.phone) {
				let field = "email".into();
				return Err(ContactError::Missing { field }.into());
			}
			// 2. as an update of nothing
			let set = |field: Option<SmolStr>| match field {
				Some(text) => FieldUpdate::Set(text),
				None => FieldUpdate::Keep,
			};
			let data = Self::write_profile(ContactUpdate {
				given_name: set(details.given_name),
				family_name: set(details.family_name),
				display_name: set(details.display_name),
				email: set(details.email),
				phone: set(details.phone),
				company_name: set(details.company_name),
				custom_fields: details
					.custom_fields
					.into_iter()
					.map(|(key, value)| (key, FieldUpdate::Set(value)))
					.collect(),
			})?;
			// 3. a second of one address is refused, and never written over
			let request = Self::document(Request::post("profiles"), &data)?;
			let resend = Resend::Once {
				look: "find the contact by its address",
			};
			let answer = this.api.send("create contact", request, resend).await;
			this.explain_taken(answer, &data, None)
				.await?
				.json::<WireDocument<WireProfile>>()?
				.data
				.contact()
		})
	}

	fn update(&self, id: ContactId, update: ContactUpdate) -> Reply<Contact> {
		let this = self.clone();
		Box::pin(async move {
			let mut data = Self::write_profile(update)?;
			data["id"] = json!(id.as_str());
			let request = Self::document(
				Request::patch(Self::path("profiles", &[id.as_str()])?),
				&data,
			)?;
			let answer =
				this.api.send("update contact", request, Resend::Safe).await;
			this.explain_taken(answer, &data, Some(&id))
				.await?
				.json::<WireDocument<WireProfile>>()?
				.data
				.contact()
		})
	}

	/// What a person did changes their profile too, ie an email they opened.
	fn list_updated(
		&self,
		since: Timestamp,
		page: Option<PageCursor>,
	) -> Reply<Paged<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			let (profiles, next) = this
				.updated_profiles(
					"list updated contacts",
					Some(since),
					page.as_ref(),
				)
				.await?;
			Paged {
				items: profiles
					.into_iter()
					.map(WireProfile::contact)
					.collect::<Result<Vec<_>>>()?,
				next,
			}
			.xok()
		})
	}
}
