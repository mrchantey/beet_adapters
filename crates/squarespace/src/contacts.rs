//! The [contacts](https://developers.squarespace.com/commerce-apis/contacts-overview)
//! of a [`SquarespaceClient`]: whoever bought there, gave, has an account or
//! joined its mailing list.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireContact {
	pub id: SmolStr,
	first_name: Option<SmolStr>,
	last_name: Option<SmolStr>,
	pub primary_email: Option<WireEmail>,
	default_shipping_address: Option<WireEntry>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireEmail {
	pub email: SmolStr,
	pub created_on: Option<WireTime>,
	pub accepts_marketing: Option<WireMarketing>,
}

/// Whether they may be mailed, and when that last began and ended.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireMarketing {
	#[serde(default)]
	pub accepts_marketing: bool,
	pub joined_on: Option<WireTime>,
	pub left_on: Option<WireTime>,
}

#[derive(Clone, Deserialize)]
struct WireEntry {
	address: Option<WireAddress>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireAddress {
	phone_number: Option<SmolStr>,
}

/// What a read or a write of one answers.
#[derive(Deserialize)]
pub(crate) struct WireOneContact {
	pub contact: WireContact,
}

impl WireContact {
	fn read(self) -> Result<Contact> {
		Contact {
			id: ContactId::parse(&self.id)?,
			details: ContactDetails {
				given_name: WireText::read(self.first_name),
				family_name: WireText::read(self.last_name),
				email: self.primary_email.map(|held| held.email),
				phone: self
					.default_shipping_address
					.and_then(|entry| entry.address)
					.and_then(|address| WireText::read(address.phone_number)),
				..default()
			},
			archived: false,
			updated: None,
		}
		.xok()
	}

	pub fn is_at(&self, email: &str) -> bool {
		self.primary_email.as_ref().is_some_and(|held| {
			held.email.to_lowercase() == email.to_lowercase()
		})
	}
}

impl SquarespaceClient {
	pub(crate) const CONTACTS: &'static str = "v1/contacts";
	/// How many contacts one answer holds, of the thousand it may.
	pub(crate) const PAGE: usize = 250;
	/// The language a site that says none is taken to speak.
	const LOCALE: &'static str = "en-US";

	pub(crate) async fn contacts_page(
		&self,
		page: Option<&PageCursor>,
	) -> Result<Paged<WireContact>> {
		let request = Request::get(Self::CONTACTS)
			.with_param("pageSize", &Self::PAGE.to_string());
		let request = match page {
			Some(page) => request.with_param("cursor", page.as_str()),
			None => request,
		};
		self.read_page("list contacts", request, page).await
	}

	/// The one contact at `email`, by a
	/// [search](https://developers.squarespace.com/commerce-apis/contacts) of
	/// names and addresses that contain it.
	pub(crate) async fn contact_at(
		&self,
		email: &str,
	) -> Result<Option<WireContact>> {
		let mut page = None::<PageCursor>;
		loop {
			let mut query = json!({
				"searchString": email,
				"pageSize": Self::PAGE,
			});
			if let Some(page) = &page {
				query["cursor"] = page.as_str().into();
			}
			let request = Request::post(format!("{}/query", Self::CONTACTS))
				.with_json_body(&query)?;
			let answer = self
				.read_page::<WireContact>(
					"find contact",
					request,
					page.as_ref(),
				)
				.await?;
			let found = answer.items.into_iter().find(|held| held.is_at(email));
			if found.is_some() || answer.next.is_none() {
				return found.xok();
			}
			page = answer.next;
		}
	}

	/// What a new contact is
	/// [made with](https://developers.squarespace.com/commerce-apis/contacts),
	/// each field being needed and a name nobody gave being blank.
	pub(crate) fn new_contact(
		site: WireSite,
		names: [Option<SmolStr>; 2],
		email: &str,
		is_subscribed: bool,
	) -> Result<Request> {
		let [given, family] = names.map(Option::unwrap_or_default);
		Request::post(Self::CONTACTS).with_json_body(&json!({
			"firstName": given,
			"lastName": family,
			"locale": WireText::read(site.language)
				.unwrap_or(Self::LOCALE.into()),
			"primaryEmail": {
				"email": email,
				"acceptsMarketing": is_subscribed,
			},
		}))
	}

	/// For a write that twice is as once, though whether it was done is told by
	/// its answer alone.
	pub(crate) fn repeatable() -> Resend {
		/// Longer than any one call is asked again for.
		const REPEATABLE: Duration = Duration::from_secs(60);
		Resend::Keyed {
			until: Timestamp::now() + REPEATABLE,
		}
	}

	/// Change the fields of a contact that `body` names.
	pub(crate) async fn patch_contact(
		&self,
		action: &'static str,
		id: &str,
		body: &Json,
	) -> Result<ApiResponse> {
		if !Self::is_id(id) {
			return Err(Self::failure(
				action,
				ApiFailureKind::NotFound,
				format!("there is no contact `{id}`"),
			));
		}
		let request = Request::patch(format!("{}/{id}", Self::CONTACTS))
			.with_body(serde_json::to_vec(body)?)
			.with_header_raw("content-type", "application/merge-patch+json");
		self.api.send(action, request, Self::repeatable()).await
	}

	/// The answer of a write, an address somebody has told as that.
	fn written(answer: Result<ApiResponse>) -> Result<Contact> {
		match answer {
			Err(err)
				if Self::refusal(&err)
					.is_some_and(SquarespaceReader::is_taken) =>
			{
				Err(ContactError::Taken {
					field: "email".into(),
				}
				.into())
			}
			answer => answer?.json::<WireOneContact>()?.contact.read(),
		}
	}

	/// # Errors
	/// Errors for what a contact has no place for, or none that can be written.
	fn check_writable(
		has_display_name: bool,
		has_phone: bool,
		has_company_name: bool,
	) -> Result {
		if has_display_name {
			return Err(Self::unsupported(
				"display name",
				"a contact has a first and a last name, and no other",
			));
		}
		if has_phone {
			return Err(Self::unsupported(
				"phone",
				"a number is part of an address, which is written with its \
				 country or not at all, so it is only read",
			));
		}
		if has_company_name {
			return Err(Self::unsupported(
				"company name",
				"a contact has no place for one",
			));
		}
		OK
	}
}

impl ContactProvider for SquarespaceClient {
	fn lacks(&self, ability: ContactAbility) -> Option<&'static str> {
		match ability {
			ContactAbility::ListUpdated => Some(
				"a contact says when it was made and never when it changed, \
				 which its webhooks do, and those are refused to a key",
			),
			ContactAbility::CustomFields => {
				Some("a contact has no fields but its own")
			}
			ContactAbility::Keyed => Some(
				"a contact is made under no key: a second of one address is \
				 refused",
			),
		}
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			let Paged { items, next } =
				this.contacts_page(page.as_ref()).await?;
			Paged {
				items: items
					.into_iter()
					.map(WireContact::read)
					.collect::<Result<_>>()?,
				next,
			}
			.xok()
		})
	}

	fn get(&self, id: ContactId) -> Reply<Option<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			this.find::<WireOneContact>(
				"get contact",
				Self::CONTACTS,
				id.as_str(),
			)
			.await?
			.map(|found| found.contact.read())
			.transpose()
		})
	}

	fn find_by_email(&self, email: SmolStr) -> Reply<Vec<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			this.contact_at(&email)
				.await?
				.map(WireContact::read)
				.transpose()?
				.into_iter()
				.collect::<Vec<_>>()
				.xok()
		})
	}

	/// Off the mailing list, which only a [`NewsletterClient`] puts anybody
	/// on.
	fn create(&self, details: ContactDetails, _: CallToken) -> Reply<Contact> {
		let this = self.clone();
		Box::pin(async move {
			Self::check_writable(
				details.display_name.is_some(),
				details.phone.is_some(),
				details.company_name.is_some(),
			)?;
			let email = WireText::read(details.email).ok_or_else(|| {
				ContactError::Missing {
					field: "email".into(),
				}
			})?;
			let request = Self::new_contact(
				WireSite::read(&this.api).await?,
				[details.given_name, details.family_name],
				&email,
				false,
			)?;
			let answer = this
				.api
				.send("create contact", request, Resend::Once {
					look: "find the contact by its email before adding it \
					       again",
				})
				.await;
			Self::written(answer)
		})
	}

	fn update(&self, id: ContactId, update: ContactUpdate) -> Reply<Contact> {
		let this = self.clone();
		Box::pin(async move {
			let action = "update contact";
			let keeps =
				|field: &FieldUpdate<SmolStr>| *field == FieldUpdate::Keep;
			Self::check_writable(
				!keeps(&update.display_name),
				!keeps(&update.phone),
				!keeps(&update.company_name),
			)?;
			let mut body = serde_json::Map::new();
			for (name, field) in [
				("firstName", update.given_name),
				("lastName", update.family_name),
			] {
				match field {
					FieldUpdate::Keep => {}
					FieldUpdate::Set(text) => {
						body.insert(name.into(), json!(text));
					}
					// a name is text, as a contact made without one has it
					FieldUpdate::Clear => {
						body.insert(name.into(), json!(""));
					}
				}
			}
			match update.email {
				FieldUpdate::Keep => {}
				FieldUpdate::Set(email) if !email.trim().is_empty() => {
					body.insert(
						"primaryEmail".into(),
						json!({ "email": email }),
					);
				}
				_ => {
					return Err(ContactError::Missing {
						field: "email".into(),
					}
					.into());
				}
			}
			if body.is_empty() {
				return ContactProvider::get(&this, id.clone())
					.await?
					.ok_or_else(|| {
						Self::failure(
							action,
							ApiFailureKind::NotFound,
							format!("there is no contact `{id}`"),
						)
					});
			}
			let answer =
				this.patch_contact(action, id.as_str(), &body.into()).await;
			Self::written(answer)
		})
	}
}
