//! The contacts of a [`QuickBooksCompany`], its customers and its vendors, by
//! the
//! [guide to lists](https://developer.intuit.com/app/developer/qbo/docs/learn/explore-the-quickbooks-online-api).
use crate::product::QuickBooksCompany;
use crate::query::Query;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

impl QuickBooksCompany {
	/// The page of `query` that `page` names, each a contact of `family`.
	pub(crate) async fn query_contacts(
		&self,
		action: &'static str,
		family: ContactFamily,
		query: &Query,
		page: Option<PageCursor>,
	) -> Result<Paged<Contact>> {
		let held = self.query::<WireContact>(action, query, page).await?;
		Paged {
			items: held
				.items
				.into_iter()
				.map(|contact| contact.read(family))
				.collect::<Result<Vec<_>>>()?,
			next: held.next,
		}
		.xok()
	}

	/// The contact at `id` with the list it is in, as it is sent, `None` where
	/// `id` names neither list.
	async fn find_record(
		&self,
		action: &'static str,
		id: &ContactId,
	) -> Result<Option<(ContactFamily, Json)>> {
		let Some((family, id)) = ContactFamily::split(id) else {
			return None.xok();
		};
		self.find::<Json>(action, format!("{}/{id}", family.as_str()))
			.await?
			.map(|mut reply| (family, reply[family.entity()].take()))
			.xok()
	}

	pub(crate) async fn find_contact(
		&self,
		action: &'static str,
		id: &ContactId,
	) -> Result<Option<Contact>> {
		match self.find_record(action, id).await? {
			Some((family, record)) => {
				serde_json::from_value::<WireContact>(record)?
					.read(family)?
					.xsome()
			}
			None => None,
		}
		.xok()
	}

	/// The contact a write of one of `family` answered.
	fn read_written(
		answer: Result<ApiResponse>,
		family: ContactFamily,
	) -> Result<Contact> {
		match answer {
			// a customer, a vendor and an employee share their names
			Err(err) if Self::is_code(&err, &["6240"]) => {
				Err(ContactError::Taken {
					field: "display_name".into(),
				}
				.into())
			}
			Err(err) => Err(err),
			Ok(response) => {
				let mut reply = response.json::<Json>()?;
				serde_json::from_value::<WireContact>(
					reply[family.entity()].take(),
				)?
				.read(family)
			}
		}
	}

	fn missing_name() -> BevyError {
		ContactError::Missing {
			field: "display_name".into(),
		}
		.into()
	}
}

/// The fields an update sets and clears, by their names in a record.
struct ContactFields(Vec<(&'static str, Option<Json>)>);

impl ContactFields {
	/// # Errors
	/// Errors where the name would be cleared, the one field a contact needs.
	fn read(update: ContactUpdate) -> Result<Self> {
		let wrap = |key: &'static str| {
			move |text: SmolStr| match key {
				"PrimaryEmailAddr" => json!({ "Address": text }),
				"PrimaryPhone" => json!({ "FreeFormNumber": text }),
				_ => json!(text),
			}
		};
		let fields = [
			("DisplayName", update.display_name),
			("GivenName", update.given_name),
			("FamilyName", update.family_name),
			("CompanyName", update.company_name),
			("PrimaryEmailAddr", update.email),
			("PrimaryPhone", update.phone),
		]
		.into_iter()
		.filter_map(|(key, field)| match field {
			FieldUpdate::Keep => None,
			FieldUpdate::Set(text) if !text.trim().is_empty() => {
				Some((key, Some(wrap(key)(text))))
			}
			// one emptied is one cleared
			FieldUpdate::Set(_) | FieldUpdate::Clear => Some((key, None)),
		})
		.collect::<Vec<_>>();
		if fields.iter().any(|field| *field == ("DisplayName", None)) {
			return Err(QuickBooksCompany::missing_name());
		}
		Self(fields).xok()
	}

	/// What to send over `record`. A field is cleared only by a full update,
	/// which clears whatever it leaves out, so the record goes back whole but
	/// for those. One that clears nothing names its own fields alone.
	fn write(&self, record: &Json) -> Json {
		let is_full = self.0.iter().any(|(_, value)| value.is_none());
		let mut body = match is_full {
			true => record.clone(),
			false => json!({
				"Id": record["Id"],
				"SyncToken": record["SyncToken"],
				"sparse": true,
			}),
		};
		if let Some(body) = body.as_object_mut() {
			for (key, value) in &self.0 {
				match value {
					Some(value) => body.insert((*key).into(), value.clone()),
					None => body.remove(*key),
				};
			}
			if is_full {
				body.insert("sparse".into(), json!(false));
			}
		}
		body
	}
}

/// A listing is of customers, whom [`AccountingClient`] lists beside vendors. A
/// contact is read and updated in either list.
impl ContactProvider for QuickBooksCompany {
	fn lacks(&self, ability: ContactAbility) -> Option<&'static str> {
		match ability {
			ContactAbility::CustomFields => Some(
				"the accounting API tells an invoice's custom fields and none of \
				 a contact, which the Advanced plan alone gives any",
			),
			_ => None,
		}
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			let family = ContactFamily::Customer;
			let query = Query::new(family.entity());
			this.query_contacts("list contacts", family, &query, page)
				.await
		})
	}

	fn get(&self, id: ContactId) -> Reply<Option<Contact>> {
		let this = self.clone();
		Box::pin(async move { this.find_contact("get contact", &id).await })
	}

	/// A customer may hold several addresses with commas between.
	fn find_by_email(&self, email: SmolStr) -> Reply<Vec<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			let sought = email.trim().to_lowercase();
			if sought.is_empty() {
				return Vec::new().xok();
			}
			let family = ContactFamily::Customer;
			let query = Query::new(family.entity())
				.contains("PrimaryEmailAddr", &sought);
			this.query_all::<WireContact>("find contact", &query)
				.await?
				.into_iter()
				.map(|contact| contact.read(family))
				.filter(|contact| {
					contact.as_ref().is_ok_and(|contact| {
						contact.details.email.as_ref().is_some_and(|held| {
							held.split(',').any(|held| {
								held.trim().to_lowercase() == sought
							})
						})
					})
				})
				.collect()
		})
	}

	/// A customer, named by its company where it has no other name.
	fn create(
		&self,
		details: ContactDetails,
		token: CallToken,
	) -> Reply<Contact> {
		let this = self.clone();
		Box::pin(async move {
			let family = ContactFamily::Customer;
			let set = |field: Option<SmolStr>| match field
				.filter(|text| !text.trim().is_empty())
			{
				Some(text) => FieldUpdate::Set(text),
				None => FieldUpdate::Keep,
			};
			let mut update = ContactUpdate {
				given_name: set(details.given_name),
				family_name: set(details.family_name),
				display_name: set(details.display_name),
				email: set(details.email),
				phone: set(details.phone),
				company_name: set(details.company_name),
				custom_fields: default(),
			};
			// a person's name is made of its parts by QuickBooks
			let is_unnamed = [
				&update.display_name,
				&update.given_name,
				&update.family_name,
			]
			.into_iter()
			.all(|name| *name == FieldUpdate::Keep);
			if is_unnamed {
				if update.company_name == FieldUpdate::Keep {
					return Err(Self::missing_name());
				}
				update.display_name = update.company_name.clone();
			}
			let body = ContactFields::read(update)?
				.0
				.into_iter()
				.collect::<HashMap<_, _>>();
			let request = Request::post(family.as_str());
			let _listing = this.listing.lock().await;
			let answer = this
				.write("create contact", request, &json!(body), &token)
				.await;
			Self::read_written(answer, family)
		})
	}

	fn update(&self, id: ContactId, update: ContactUpdate) -> Reply<Contact> {
		let this = self.clone();
		Box::pin(async move {
			let action = "update contact";
			let fields = ContactFields::read(update)?;
			let _listing = this.listing.lock().await;
			for _ in 0..2 {
				// the version it is of, without which none is taken
				let (family, record) =
					this.find_record(action, &id).await?.ok_or_else(|| {
						Self::failure(
							action,
							ApiFailureKind::NotFound,
							format!("there is no contact `{id}`"),
						)
					})?;
				let request = Request::post(family.as_str());
				let body = fields.write(&record);
				let answer = this
					.write(action, request, &body, &CallToken::mint())
					.await;
				match answer {
					Err(err) if Self::is_stale(&err) => {}
					answer => return Self::read_written(answer, family),
				}
			}
			Err(ContactError::Conflict { id }.into())
		})
	}

	/// Those made inactive among them, since that is a change.
	fn list_updated(
		&self,
		since: Timestamp,
		page: Option<PageCursor>,
	) -> Reply<Paged<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			let family = ContactFamily::Customer;
			let query = Query::new(family.entity())
				.with_inactive()
				.since(Some(since));
			let mut held = this
				.query_contacts("list updated contacts", family, &query, page)
				.await?;
			// asked for by the second
			held.items.retain(|contact| {
				contact
					.updated
					.is_none_or(|updated| updated.secs() >= since.secs())
			});
			held.xok()
		})
	}
}
