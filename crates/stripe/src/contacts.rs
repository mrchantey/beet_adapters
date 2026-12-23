//! The [customers](https://docs.stripe.com/api/customers) of a
//! [`StripeClient`].
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

impl WireCustomer {
	/// `None` for one deleted, whose id Stripe goes on answering for.
	fn read(self) -> Result<Option<Contact>> {
		if self.deleted {
			return None.xok();
		}
		let text =
			|field: Option<SmolStr>| field.filter(|text| !text.is_empty());
		Contact {
			id: ContactId::parse(&self.id)?,
			details: ContactDetails {
				given_name: None,
				family_name: None,
				display_name: text(self.name),
				email: text(self.email),
				phone: text(self.phone),
				company_name: text(self.business_name),
				custom_fields: self
					.metadata
					.into_iter()
					.map(|(key, value)| (key, Value::Str(value)))
					.collect(),
			},
			archived: false,
			updated: None,
		}
		.xsome()
		.xok()
	}

	/// As [`read`](Self::read), for one just written.
	fn written(self) -> Result<Contact> {
		self.read()?
			.ok_or_else(|| bevyhow!("the customer was deleted"))
	}
}

impl StripeClient {
	/// The fields `update` changes, an emptied one written as no text, which is
	/// how Stripe takes one away.
	fn write_customer(update: ContactUpdate) -> Result<StripeForm> {
		for (field, ability) in [
			(&update.given_name, "given name"),
			(&update.family_name, "family name"),
		] {
			if *field != FieldUpdate::Keep {
				return Err(Unsupported {
					product: Stripe::ID,
					ability: ability.into(),
					tried: "a customer has one `name`, whole",
				}
				.into());
			}
		}
		let mut form = StripeForm::default();
		for (key, field) in [
			("name", update.display_name),
			("email", update.email),
			("phone", update.phone),
			("business_name", update.company_name),
		] {
			form = match field {
				FieldUpdate::Keep => form,
				FieldUpdate::Set(text) => form.with(key, text),
				FieldUpdate::Clear => form.with(key, ""),
			};
		}
		for (key, field) in update.custom_fields {
			if key.contains(['[', ']']) {
				bevybail!(
					"`{key}` cannot name a field, Stripe taking no brackets"
				);
			}
			let text = match field {
				FieldUpdate::Keep => continue,
				FieldUpdate::Clear => SmolStr::default(),
				FieldUpdate::Set(Value::Str(text)) if !text.is_empty() => text,
				FieldUpdate::Set(_) => bevybail!(
					"the field `{key}` is no text, which is all Stripe's \
					 metadata holds"
				),
			};
			form = form.with(format!("metadata[{key}]"), text);
		}
		form.xok()
	}
}

impl ContactProvider for StripeClient {
	fn lacks(&self, ability: ContactAbility) -> Option<&'static str> {
		match ability {
			ContactAbility::ListUpdated => Some(
				"a customer says when it was made and never when it changed: \
				 `watch` the `contacts` to be told",
			),
			_ => None,
		}
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			let request = Self::listing("customers", page.as_ref());
			let answer =
				this.list::<WireCustomer>("list customers", request).await?;
			let next = answer.next();
			let items = answer
				.data
				.into_iter()
				.filter_map(|customer| customer.read().transpose())
				.collect::<Result<_>>()?;
			Paged { items, next }.xok()
		})
	}

	fn get(&self, id: ContactId) -> Reply<Option<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			let request = Request::get(format!("customers/{id}"));
			match this.find::<WireCustomer>("get customer", request).await? {
				Some(customer) => customer.read(),
				None => None.xok(),
			}
		})
	}

	/// By two calls, neither enough alone: the list finds one just made, but
	/// only in the case given, and the
	/// [search](https://docs.stripe.com/search) finds either case, but not what
	/// was made in the last minute.
	fn find_by_email(&self, email: SmolStr) -> Reply<Vec<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			let sought = email.to_lowercase();
			if sought.is_empty() {
				return Vec::new().xok();
			}
			// 1. as it was given, and as most are written
			let mut queries = vec![("customers", "email", email.to_string())];
			if sought != email {
				queries.push(("customers", "email", sought.clone()));
			}
			// 2. in any case
			let quoted = sought.replace('\\', "\\\\").replace('"', "\\\"");
			queries.push((
				"customers/search",
				"query",
				format!("email:\"{quoted}\""),
			));
			// 3. every page of each, each customer once, and nobody whose
			// address is only like it
			let mut found = Vec::<Contact>::new();
			for (path, key, value) in queries {
				// the parameter and value the next page is asked by
				let mut page = None::<(&str, SmolStr)>;
				loop {
					let mut request = Request::get(path)
						.with_param("limit", Self::PAGE)
						.with_param(key, &value);
					if let Some((param, cursor)) = &page {
						request = request.with_param(param, cursor);
					}
					let answer = this
						.list::<WireCustomer>("find customers", request)
						.await?;
					page = match answer.next_page {
						Some(token) => Some(("page", token)),
						None => answer
							.data
							.last()
							.map(|last| ("starting_after", last.id.clone())),
					}
					.filter(|_| answer.has_more);
					for customer in answer.data {
						let Some(contact) = customer.read()? else {
							continue;
						};
						let is_theirs = contact
							.details
							.email
							.as_ref()
							.is_some_and(|held| held.to_lowercase() == sought);
						let is_new =
							found.iter().all(|other| other.id != contact.id);
						if is_theirs && is_new {
							found.push(contact);
						}
					}
					if page.is_none() {
						break;
					}
				}
			}
			found.xok()
		})
	}

	fn create(
		&self,
		details: ContactDetails,
		token: CallToken,
	) -> Reply<Contact> {
		let this = self.clone();
		Box::pin(async move {
			let set = |field: Option<SmolStr>| match field {
				Some(text) => FieldUpdate::Set(text),
				None => FieldUpdate::Keep,
			};
			let form = Self::write_customer(ContactUpdate {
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
			this.write::<WireCustomer>(
				"create customer",
				"customers",
				form,
				&token,
			)
			.await?
			.written()
		})
	}

	fn update(&self, id: ContactId, update: ContactUpdate) -> Reply<Contact> {
		let this = self.clone();
		Box::pin(async move {
			let form = Self::write_customer(update)?;
			this.write::<WireCustomer>(
				"update customer",
				&format!("customers/{id}"),
				form,
				&CallToken::mint(),
			)
			.await?
			.written()
		})
	}
}
