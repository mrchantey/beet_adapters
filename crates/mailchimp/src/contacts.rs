//! The contacts of one audience of a [`MailchimpClient`], by
//! [members](https://mailchimp.com/developer/marketing/api/list-members/) and
//! their [merge fields](https://mailchimp.com/developer/marketing/docs/merge-fields/).
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::collections::BTreeMap;

/// The merge fields a new audience has for what a contact holds.
const GIVEN_NAME: &str = "FNAME";
const FAMILY_NAME: &str = "LNAME";
const PHONE: &str = "PHONE";

impl WireMember {
	/// As a contact, a merge field that is empty left out.
	fn contact(self) -> Result<Contact> {
		let archived = self.status == Self::ARCHIVED;
		let mut fields = self.merge_fields.unwrap_or_default();
		fields.retain(|_, value| {
			!value.is_null() && !value.as_str().is_ok_and(str::is_empty)
		});
		let mut take = |tag: &str| {
			fields.remove(tag).map(|value| match value.as_str() {
				Ok(text) => text.into(),
				Err(_) => value.to_string().into(),
			})
		};
		Contact {
			id: ContactId::parse(&self.contact_id)?,
			archived,
			updated: Some(self.last_changed),
			details: ContactDetails {
				given_name: take(GIVEN_NAME),
				family_name: take(FAMILY_NAME),
				phone: take(PHONE),
				email: self.email_address.filter(|email| !email.is_empty()),
				display_name: None,
				company_name: None,
				custom_fields: fields,
			},
		}
		.xok()
	}
}

impl MailchimpClient {
	/// The most a field of text holds, the rest being cut off unsaid.
	const TEXT_BYTES: usize = 255;

	/// The body writing what `update` changes, an emptied field as no text.
	///
	/// # Errors
	/// Errors with nothing sent for what the audience has no field for, which
	/// Mailchimp would drop unsaid.
	async fn write_contact(
		&self,
		action: &'static str,
		audience: &str,
		update: ContactUpdate,
	) -> Result<Json> {
		// 1. what no audience holds
		for (field, ability, tried) in [
			(
				&update.display_name,
				"display name",
				"a contact has a given and a family name",
			),
			(
				&update.company_name,
				"company name",
				"a company is a field of the audience's own, where it has one",
			),
		] {
			if *field != FieldUpdate::Keep {
				return Err(Unsupported {
					product: Mailchimp::ID,
					ability: ability.into(),
					tried,
				}
				.into());
			}
		}
		// 2. the address, which each must have
		let mut body = json!({});
		match update.email {
			FieldUpdate::Keep => {}
			FieldUpdate::Set(email) if !email.trim().is_empty() => {
				body["email_address"] = json!(email);
			}
			_ => {
				let field = "email".into();
				return Err(ContactError::Missing { field }.into());
			}
		}
		// 3. the rest, each under its tag
		let mut fields = BTreeMap::new();
		for (tag, value) in update.custom_fields {
			if [GIVEN_NAME, FAMILY_NAME, PHONE].contains(&tag.as_str()) {
				return Err(Self::invalid(
					action,
					format!(
						"`{tag}` is a contact's own field, and not a custom one"
					),
				));
			}
			fields.insert(tag, value);
		}
		for (tag, value) in [
			(GIVEN_NAME, update.given_name),
			(FAMILY_NAME, update.family_name),
			(PHONE, update.phone),
		] {
			let value = match value {
				FieldUpdate::Keep => continue,
				FieldUpdate::Set(text) => FieldUpdate::Set(Value::from(text)),
				FieldUpdate::Clear => FieldUpdate::Clear,
			};
			fields.insert(tag.into(), value);
		}
		let fields = fields
			.into_iter()
			.filter_map(|(tag, value)| match value {
				FieldUpdate::Keep => None,
				FieldUpdate::Set(value) => Some((tag, value)),
				FieldUpdate::Clear => Some((tag, Value::from(""))),
			})
			.collect::<BTreeMap<SmolStr, Value>>();
		if !fields.is_empty() {
			self.check_fields(action, audience, &fields).await?;
			body["merge_fields"] = json!(fields);
		}
		body.xok()
	}

	/// Refuse a field the audience does not define, and text it would cut.
	async fn check_fields(
		&self,
		action: &'static str,
		audience: &str,
		fields: &BTreeMap<SmolStr, Value>,
	) -> Result {
		let defined = self.merge_fields(audience).await?;
		for (tag, value) in fields {
			let Some(field) = defined.iter().find(|field| field.tag == *tag)
			else {
				return Err(Self::invalid(
					action,
					format!("the audience has no merge field `{tag}`"),
				));
			};
			let is_cut = field.kind == "text"
				&& value
					.as_str()
					.is_ok_and(|text| text.len() > Self::TEXT_BYTES);
			if is_cut {
				return Err(Self::invalid(
					action,
					format!("`{tag}` holds {} bytes at most", Self::TEXT_BYTES),
				));
			}
		}
		OK
	}

	/// Every field the audience defines.
	async fn merge_fields(
		&self,
		audience: &str,
	) -> Result<Vec<WireMergeField>> {
		let mut found = Vec::new();
		let mut offset = Offset::default();
		loop {
			let request =
				Request::get(Self::beneath(audience, &["merge-fields"])?);
			let request =
				offset.ask(request, "merge_fields.tag,merge_fields.type");
			let page = self
				.api
				.send("list merge fields", request, Resend::Safe)
				.await?
				.json::<WireMergeFields>()?;
			let next = offset.next(page.merge_fields.len(), page.total_items);
			found.extend(page.merge_fields);
			match next {
				Some(next) => offset = next,
				None => return found.xok(),
			}
		}
	}

	/// A refusal as [`ContactError::Taken`] where somebody else, not `own`,
	/// has this address, which the refusal says in prose alone.
	async fn explain_email<T>(
		&self,
		answer: Result<T>,
		audience: &str,
		email: Option<&str>,
		own: Option<&ContactId>,
	) -> Result<T> {
		let err = match answer {
			Err(err) if Self::is_failure(&err, ApiFailureKind::Invalid) => err,
			answer => return answer,
		};
		let Some(email) = email else {
			return Err(err);
		};
		match self.member("find contact", audience, email).await {
			Ok(Some(held))
				if own.is_none_or(|own| held.contact_id != own.as_str()) =>
			{
				let field = "email".into();
				Err(ContactError::Taken { field }.into())
			}
			_ => Err(err),
		}
	}
}

impl ContactProvider for MailchimpClient {
	fn lacks(&self, ability: ContactAbility) -> Option<&'static str> {
		match ability {
			ContactAbility::Keyed => Some("no key is documented"),
			_ => None,
		}
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			let offset = Offset::read(page.as_ref())?;
			let audience = this.audience.get().await?.id;
			let (members, next) = this
				.members("list contacts", &audience, None, offset)
				.await?;
			Paged {
				items: members
					.into_iter()
					.filter(|member| member.status != WireMember::ARCHIVED)
					.map(WireMember::contact)
					.collect::<Result<Vec<_>>>()?,
				next: next.map(Offset::cursor),
			}
			.xok()
		})
	}

	fn get(&self, id: ContactId) -> Reply<Option<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			let audience = this.audience.get().await?.id;
			this.member("get contact", &audience, id.as_str())
				.await?
				.map(WireMember::contact)
				.transpose()
		})
	}

	/// An audience holds an address once.
	fn find_by_email(&self, email: SmolStr) -> Reply<Vec<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			// a hash or a contact's id would find somebody too
			if !email.contains('@') {
				return Vec::new().xok();
			}
			let audience = this.audience.get().await?.id;
			this.member("find contact", &audience, &email)
				.await?
				.map(WireMember::contact)
				.transpose()?
				.into_iter()
				.collect::<Vec<_>>()
				.xok()
		})
	}

	/// As `transactional`, a contact who agreed to no mail.
	fn create(&self, details: ContactDetails, _: CallToken) -> Reply<Contact> {
		let this = self.clone();
		Box::pin(async move {
			let action = "create contact";
			let set = |field: Option<SmolStr>| match field {
				Some(text) => FieldUpdate::Set(text),
				None => FieldUpdate::Keep,
			};
			let email = details.email.clone();
			let update = ContactUpdate {
				given_name: set(details.given_name),
				family_name: set(details.family_name),
				display_name: set(details.display_name),
				email: details
					.email
					.map_or(FieldUpdate::Clear, FieldUpdate::Set),
				phone: set(details.phone),
				company_name: set(details.company_name),
				custom_fields: details
					.custom_fields
					.into_iter()
					.map(|(tag, value)| (tag, FieldUpdate::Set(value)))
					.collect(),
			};
			let audience = this.audience.get().await?.id;
			let mut body =
				this.write_contact(action, &audience, update).await?;
			body["status"] = json!(WireMember::TRANSACTIONAL);
			let request =
				Request::post(Self::beneath(&audience, &["members"])?)
					.with_param("skip_merge_validation", "true")
					.with_json_body(&body)?;
			let resend = Resend::Once {
				look: "find the contact by its address",
			};
			let answer = this.api.send(action, request, resend).await;
			this.explain_email(answer, &audience, email.as_deref(), None)
				.await?
				.json::<WireMember>()?
				.contact()
		})
	}

	fn update(&self, id: ContactId, update: ContactUpdate) -> Reply<Contact> {
		let this = self.clone();
		Box::pin(async move {
			let action = "update contact";
			let email = match &update.email {
				FieldUpdate::Set(email) => Some(email.clone()),
				_ => None,
			};
			let audience = this.audience.get().await?.id;
			let body = this.write_contact(action, &audience, update).await?;
			let request = Request::patch(Self::beneath(&audience, &[
				"members",
				id.as_str(),
			])?)
			.with_param("skip_merge_validation", "true")
			.with_json_body(&body)?;
			let answer = this.api.send(action, request, Resend::Safe).await;
			this.explain_email(answer, &audience, email.as_deref(), Some(&id))
				.await?
				.json::<WireMember>()?
				.contact()
		})
	}

	/// Those archived among them, since archiving is a change.
	fn list_updated(
		&self,
		since: Timestamp,
		page: Option<PageCursor>,
	) -> Reply<Paged<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			let offset = Offset::read(page.as_ref())?;
			let audience = this.audience.get().await?.id;
			let (members, next) = this
				.members(
					"list updated contacts",
					&audience,
					Some(since),
					offset,
				)
				.await?;
			Paged {
				items: members
					.into_iter()
					.map(WireMember::contact)
					.collect::<Result<Vec<_>>>()?,
				next: next.map(Offset::cursor),
			}
			.xok()
		})
	}
}
