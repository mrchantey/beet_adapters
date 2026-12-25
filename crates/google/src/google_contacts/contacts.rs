//! [`GooglePeople`], the `contacts` contract.
use super::api::*;
use super::person::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// The contacts of one Google account.
#[derive(Clone)]
pub(super) struct GooglePeople {
	pub api: GoogleContactsApi,
}

impl GooglePeople {
	/// The page a caller reads.
	const PAGE: usize = 100;
	/// The most a page may hold, for a search through all of them.
	const WHOLE_PAGE: usize = 1000;
	const OLDEST_FIRST: &'static str = "LAST_MODIFIED_ASCENDING";
	const NEWEST_FIRST: &'static str = "LAST_MODIFIED_DESCENDING";

	/// # Errors
	/// Errors for a whole name, which would be dropped unsaid or undo the parts.
	fn check_name(is_given: bool) -> Result {
		match is_given {
			true => Err(Unsupported {
				product: "google_contacts",
				ability: "display name".into(),
				tried: "Google makes it of the given and the family name, and \
				        does not say what a free form one does to them",
			}
			.into()),
			false => OK,
		}
	}

	/// What `request` answers of a contact written.
	async fn write(
		&self,
		action: &'static str,
		request: Request,
		body: &Json,
		look: &'static str,
	) -> Result<Contact> {
		let request =
			GoogleContactsApi::asking_all(request).with_json_body(body)?;
		self.api
			.writes
			.send(action, request, Resend::Once { look })
			.await?
			.json::<Json>()?
			.xmap(Person::new)
			.read()
	}

	async fn change(
		&self,
		id: ContactId,
		update: ContactUpdate,
	) -> Result<Contact> {
		const ACTION: &str = GoogleContactsApi::UPDATE;
		Self::check_name(update.display_name != FieldUpdate::Keep)?;
		// against what it now is, and once more where it changed between
		for _ in 0..2 {
			let mut held =
				self.api.find(ACTION, &id).await?.ok_or_else(|| ApiError {
					product: self.id().into(),
					action: ACTION.into(),
					failure: ApiFailure::new(
						ApiFailureKind::NotFound,
						format!("there is no contact `{id}`"),
					),
				})?;
			// what is not sent back is lost
			if held.is_cut_short() {
				held = self.api.whole(ACTION, &held.id()?).await?;
			}
			let Some((person, mask)) = held.change(update.clone())? else {
				return held.read();
			};
			// the id it has now, which may be another
			let path = GoogleContactsApi::contact(
				held.id()?.as_str(),
				":updateContact",
			);
			let request =
				Request::patch(path).with_param("updatePersonFields", &mask);
			let answer = self
				.write(
					ACTION,
					request,
					&person,
					"read the contact before changing it again",
				)
				.await;
			match answer {
				Err(err)
					if GoogleContactsApi::is(
						&err,
						ApiFailureKind::Conflict,
					) => {}
				answer => return answer,
			}
		}
		Err(ContactError::Conflict { id }.into())
	}
}

impl ProductProvider for GooglePeople {
	fn id(&self) -> &'static str { "google_contacts" }
	fn describe(&self) -> String { "google contacts".into() }
}

impl ContactProvider for GooglePeople {
	fn lacks(&self, ability: ContactAbility) -> Option<&'static str> {
		match ability {
			ContactAbility::ListUpdated | ContactAbility::CustomFields => None,
			ContactAbility::Keyed => Some("createContact takes no key"),
		}
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<Contact>> {
		let api = self.api.clone();
		Box::pin(async move {
			let found = api
				.page(
					"list contacts",
					Self::OLDEST_FIRST,
					Self::PAGE,
					page.as_ref(),
				)
				.await?;
			Paged {
				next: found.next(),
				items: found
					.connections
					.into_iter()
					.map(Person::new)
					.filter(Person::is_contact)
					.map(|person| person.read())
					.collect::<Result<_>>()?,
			}
			.xok()
		})
	}

	fn get(&self, id: ContactId) -> Reply<Option<Contact>> {
		let api = self.api.clone();
		Box::pin(async move {
			api.find("get contact", &id)
				.await?
				.map(|person| person.read())
				.transpose()
		})
	}

	/// Through every contact, since Google's own search answers from a cache,
	/// seconds after it is warmed, and gives thirty and no more.
	fn find_by_email(&self, email: SmolStr) -> Reply<Vec<Contact>> {
		let api = self.api.clone();
		Box::pin(async move {
			let mut found = Vec::new();
			if email.trim().is_empty() {
				return found.xok();
			}
			let mut page = None;
			loop {
				let people = api
					.page(
						"find contact",
						Self::OLDEST_FIRST,
						Self::WHOLE_PAGE,
						page.as_ref(),
					)
					.await?;
				page = people.next();
				for mut person in people
					.connections
					.into_iter()
					.map(Person::new)
					.filter(Person::is_contact)
				{
					if !person.has_email(&email) && person.is_cut_short() {
						person =
							api.whole("find contact", &person.id()?).await?;
					}
					if person.has_email(&email) {
						found.push(person.read()?);
					}
				}
				if page.is_none() {
					return found.xok();
				}
			}
		})
	}

	fn create(&self, details: ContactDetails, _: CallToken) -> Reply<Contact> {
		let this = self.clone();
		Box::pin(async move {
			Self::check_name(details.display_name.is_some())?;
			let set = |field: Option<SmolStr>| match field {
				Some(text) => FieldUpdate::Set(text),
				None => FieldUpdate::Keep,
			};
			let update = ContactUpdate {
				given_name: set(details.given_name),
				family_name: set(details.family_name),
				display_name: default(),
				email: set(details.email),
				phone: set(details.phone),
				company_name: set(details.company_name),
				custom_fields: details
					.custom_fields
					.into_iter()
					.map(|(key, value)| (key, FieldUpdate::Set(value)))
					.collect(),
			};
			let person = Person::new(json!({}))
				.change(update)?
				.map(|(person, _)| person)
				.unwrap_or_else(|| json!({}));
			this.write(
				"create contact",
				Request::post("v1/people:createContact"),
				&person,
				"find the contact by its email before adding it again",
			)
			.await
		})
	}

	fn update(&self, id: ContactId, update: ContactUpdate) -> Reply<Contact> {
		let this = self.clone();
		Box::pin(async move { this.change(id, update).await })
	}

	/// Newest first, to a page of none but older ones. A page with nobody on
	/// it may have more to come, and no page says the order is by the very time
	/// a contact gives.
	fn list_updated(
		&self,
		since: Timestamp,
		page: Option<PageCursor>,
	) -> Reply<Paged<Contact>> {
		let api = self.api.clone();
		Box::pin(async move {
			let found = api
				.page(
					"list updated contacts",
					Self::NEWEST_FIRST,
					Self::PAGE,
					page.as_ref(),
				)
				.await?;
			let next = found.next();
			let people = found
				.connections
				.into_iter()
				.map(Person::new)
				.filter(Person::is_contact)
				.collect::<Vec<_>>();
			let is_older = |person: &Person| {
				person.updated().is_some_and(|updated| updated < since)
			};
			Paged {
				next: next.filter(|_| {
					people.is_empty() || !people.iter().all(is_older)
				}),
				items: people
					.iter()
					.filter(|person| !is_older(person))
					.map(Person::read)
					.collect::<Result<_>>()?,
			}
			.xok()
		})
	}
}
