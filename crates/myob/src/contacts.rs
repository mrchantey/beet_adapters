//! The customers of a [`MyobCompanyFile`], by
//! [customers](https://developer.myob.com/apis/business/v2/contact/customer/).
//! A supplier is a card of another kind, read and updated by its id and listed
//! by the books alone.
use crate::product::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// What a card is of, which MYOB keeps the names of in different fields.
#[derive(Clone, Copy, PartialEq, Eq)]
enum MyobCard {
	Person,
	Company,
}

impl MyobCompanyFile {
	/// A page of `ledger`'s contacts in use whose name holds `name`, in either
	/// case.
	pub(crate) async fn active_contacts(
		&self,
		action: &'static str,
		ledger: &MyobLedger,
		name: Option<SmolStr>,
		page: Option<PageCursor>,
	) -> Result<Paged<Contact>> {
		let name = name.unwrap_or_default().to_lowercase();
		let (page, _) = self
			.page::<WireContact>(
				action,
				&[MyobList::new(ledger.contacts)],
				page,
			)
			.await?;
		Paged {
			items: page
				.items
				.into_iter()
				.filter(|held| {
					held.is_active != Some(false)
						&& held.name().to_lowercase().contains(&name)
				})
				.map(|held| held.read(ledger))
				.collect::<Result<Vec<_>>>()?,
			next: page.next,
		}
		.xok()
	}

	/// The names of a card, `None` for one left as it is.
	///
	/// # Errors
	/// Errors for a name the kind of card has no field for, and one it must
	/// have being emptied.
	fn write_names(
		update: &ContactUpdate,
		card: MyobCard,
	) -> Result<Vec<(&'static str, SmolStr)>> {
		let unsupported = |ability: &str, tried| {
			Unsupported {
				product: Myob::ID,
				ability: ability.into(),
				tried,
			}
			.xinto::<BevyError>()
		};
		if matches!(update.display_name, FieldUpdate::Set(_)) {
			return Err(unsupported(
				"display name",
				"MYOB makes a person's of their given and family names, and a \
				 company's is its company name",
			));
		}
		let mut names = Vec::new();
		for (key, field, name, kind) in [
			(
				"FirstName",
				&update.given_name,
				"given_name",
				MyobCard::Person,
			),
			(
				"LastName",
				&update.family_name,
				"family_name",
				MyobCard::Person,
			),
			(
				"CompanyName",
				&update.company_name,
				"company_name",
				MyobCard::Company,
			),
		] {
			match (field, kind == card) {
				(FieldUpdate::Keep, _) | (FieldUpdate::Clear, false) => {}
				(FieldUpdate::Set(_), false) => {
					return Err(unsupported(
						&name.replace('_', " "),
						"a card in MYOB is a person's or a company's, and holds \
						 the names of one",
					));
				}
				(FieldUpdate::Set(text), true) if !text.trim().is_empty() => {
					names.push((key, text.clone()));
				}
				(_, true) => return Err(Self::missing(name)),
			}
		}
		names.xok()
	}

	fn missing(field: &str) -> BevyError {
		ContactError::Missing {
			field: field.into(),
		}
		.into()
	}

	/// Write `update` over the card `body`, everything else kept.
	fn write_card(body: &mut Json, update: &ContactUpdate) -> Result {
		let card = match body["IsIndividual"].as_bool() {
			Some(true) => MyobCard::Person,
			_ => MyobCard::Company,
		};
		for (key, name) in Self::write_names(update, card)? {
			body[key] = json!(name);
		}
		// the first of its addresses, made where there is none
		let reached = [("Email", &update.email), ("Phone1", &update.phone)];
		if reached
			.iter()
			.all(|(_, field)| **field == FieldUpdate::Keep)
		{
			return OK;
		}
		if !body["Addresses"].is_array() {
			body["Addresses"] = json!([]);
		}
		let Some(addresses) = body["Addresses"].as_array_mut() else {
			return OK;
		};
		let first = json!(WireContact::FIRST);
		let place = addresses
			.iter()
			.position(|address| address["Location"] == first)
			.unwrap_or_else(|| {
				addresses.push(json!({ "Location": first }));
				addresses.len() - 1
			});
		for (key, field) in reached {
			match field {
				FieldUpdate::Keep => {}
				FieldUpdate::Set(text) => addresses[place][key] = json!(text),
				FieldUpdate::Clear => addresses[place][key] = Json::Null,
			}
		}
		OK
	}
}

impl ContactProvider for MyobCompanyFile {
	fn lacks(&self, ability: ContactAbility) -> Option<&'static str> {
		match ability {
			ContactAbility::CustomFields => Some(
				"MYOB has three fields of the user's own, in AccountRight \
				 alone, and none is read yet",
			),
			ContactAbility::Keyed => {
				Some("MYOB takes no key, and a repeat makes a second card")
			}
			_ => None,
		}
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			let ledger = &MyobLedger::SALES;
			this.active_contacts("list contacts", ledger, None, page)
				.await
		})
	}

	fn get(&self, id: ContactId) -> Reply<Option<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			let (ledger, uid) = MyobLedger::of_contact(&id)?;
			this.one::<WireContact>(
				"get contact",
				format!("{}/{uid}", ledger.contacts),
			)
			.await?
			.map(|held| held.read(ledger))
			.transpose()
		})
	}

	/// By reading every customer: MYOB does not say whether its own filter
	/// tells the cases apart.
	fn find_by_email(&self, email: SmolStr) -> Reply<Vec<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			let sought = email.to_lowercase();
			let ledger = &MyobLedger::SALES;
			let mut found = Vec::new();
			let mut page = None;
			loop {
				let answer = this
					.active_contacts("find contact", ledger, None, page)
					.await?;
				found.extend(answer.items.into_iter().filter(|contact| {
					contact
						.details
						.email
						.as_ref()
						.is_some_and(|held| held.to_lowercase() == sought)
				}));
				match answer.next {
					Some(next) => page = Some(next),
					None => return found.xok(),
				}
			}
		})
	}

	fn create(
		&self,
		details: ContactDetails,
		_token: CallToken,
	) -> Reply<Contact> {
		let this = self.clone();
		Box::pin(async move {
			let action = "create contact";
			let ledger = &MyobLedger::SALES;
			// 1. a person where either of their names is given, both of which
			// MYOB needs
			let is_person =
				details.given_name.is_some() || details.family_name.is_some();
			if is_person {
				for (name, held) in [
					("given_name", &details.given_name),
					("family_name", &details.family_name),
				] {
					if held.is_none() {
						return Err(Self::missing(name));
					}
				}
			} else if details.company_name.is_none() {
				return Err(Self::missing("family_name"));
			}
			// 2. the card, checked before anything is asked
			let set = |field: Option<SmolStr>| match field {
				Some(text) => FieldUpdate::Set(text),
				None => FieldUpdate::Keep,
			};
			let mut body = json!({
				"IsIndividual": is_person,
				"IsActive": true,
			});
			Self::write_card(&mut body, &ContactUpdate {
				given_name: set(details.given_name),
				family_name: set(details.family_name),
				display_name: set(details.display_name),
				email: set(details.email),
				phone: set(details.phone),
				company_name: set(details.company_name),
				custom_fields: default(),
			})?;
			// 3. how it is sold to, by the file's own defaults
			let terms = this
				.preferences(action)
				.await?
				.sales
				.and_then(|sales| sales.terms)
				.unwrap_or_default();
			let (Some(tax), Some(freight)) =
				(terms.tax_code, terms.freight_tax_code)
			else {
				bevybail!(
					"the preferences of the company file name no tax codes for \
					 a new customer, which MYOB needs, so nothing was sent"
				);
			};
			body["SellingDetails"] = json!({
				"SaleLayout": "NoDefault",
				"InvoiceDelivery": "Print",
				"TaxCode": { "UID": tax.uid },
				"FreightTaxCode": { "UID": freight.uid },
			});
			this.create::<WireContact>(
				action,
				ledger.contacts,
				&body,
				"the customers",
			)
			.await?
			.read(ledger)
		})
	}

	/// Read, changed and written whole, since MYOB empties what is left out. One
	/// changed meanwhile is refused by its version and read again, once.
	fn update(&self, id: ContactId, update: ContactUpdate) -> Reply<Contact> {
		let this = self.clone();
		Box::pin(async move {
			let action = "update contact";
			let (ledger, uid) = MyobLedger::of_contact(&id)?;
			let path = format!("{}/{uid}", ledger.contacts);
			for _ in 0..2 {
				let mut body = this
					.one::<Json>(action, path.clone())
					.await?
					.ok_or_else(|| {
						Self::failure(
							action,
							ApiFailureKind::NotFound,
							format!("there is no contact `{id}`"),
						)
					})?;
				Self::write_card(&mut body, &update)?;
				let request = Request::put(path.clone())
					.with_param(Self::WHOLE.0, Self::WHOLE.1)
					.with_json_body(&body)?;
				match this.api.send(action, request, Resend::Safe).await {
					Ok(response) => {
						return response.json::<WireContact>()?.read(ledger);
					}
					Err(err)
						if Self::is_failure(&err, ApiFailureKind::Conflict) => {}
					Err(err) => return Err(err),
				}
			}
			Err(ContactError::Conflict { id }.into())
		})
	}

	/// Those no longer in use among them, since that is a change.
	fn list_updated(
		&self,
		since: Timestamp,
		page: Option<PageCursor>,
	) -> Reply<Paged<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			let ledger = &MyobLedger::SALES;
			let (page, _) = this
				.page::<WireContact>(
					"list updated contacts",
					&[MyobList::new(ledger.contacts)
						.with_filter(Self::since("LastModified", since))],
					page,
				)
				.await?;
			Paged {
				items: page
					.items
					.into_iter()
					.map(|held| held.read(ledger))
					.collect::<Result<Vec<_>>>()?,
				next: page.next,
			}
			.xok()
		})
	}
}
