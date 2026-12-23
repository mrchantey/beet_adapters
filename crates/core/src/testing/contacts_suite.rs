//! The suite of [`ContactBook`].
use super::*;
use crate::prelude::*;
use beet::exports::futures_lite::StreamExt;
use beet::prelude::*;

/// What a mock holds for the suite of [`ContactBook`].
#[derive(Debug, Clone)]
pub struct ContactMockIds {
	/// Every contact not archived, over at least three pages, one of them last
	/// changed two days or more ago.
	pub contacts: Vec<ContactId>,
	/// One that is archived, `None` where the product archives none.
	pub archived: Option<ContactId>,
	/// One of `contacts`, alone in holding `email`.
	pub contact: ContactId,
	/// Its address as the vendor writes it, a letter among it.
	pub email: SmolStr,
	/// A contact with every field the product stores, custom ones included, and
	/// no other. The suite writes its own over the address, the names and the
	/// end of the number, so none is found among those held.
	pub details: ContactDetails,
}

impl ContractSuite for ContactBook {
	type MockIds = ContactMockIds;

	fn run(handle: Self, mock: MockTransport, ids: Self::MockIds) -> Reply {
		Box::pin(async move {
			let suite = ContactsSuite {
				checks: ContractChecks::new(&mock),
				mock,
				handle,
				ids,
			};
			suite.listings().await?;
			suite.finds().await?;
			suite.reads().await?;
			suite.creates().await?;
			suite.updates().await?;
			suite.abilities().await?;
			suite.checks.hides_credential(&suite.handle)
		})
	}
}

struct ContactsSuite {
	checks: ContractChecks,
	mock: MockTransport,
	handle: ContactBook,
	ids: ContactMockIds,
}

/// A field of [`ContactDetails`] and its twin in [`ContactUpdate`].
struct ContactField {
	name: &'static str,
	of: fn(&mut ContactDetails) -> &mut Option<SmolStr>,
	update: fn(&mut ContactUpdate) -> &mut FieldUpdate<SmolStr>,
}

impl ContactsSuite {
	const FIELDS: [ContactField; 6] = [
		ContactField {
			name: "given name",
			of: |details| &mut details.given_name,
			update: |update| &mut update.given_name,
		},
		ContactField {
			name: "family name",
			of: |details| &mut details.family_name,
			update: |update| &mut update.family_name,
		},
		ContactField {
			name: "display name",
			of: |details| &mut details.display_name,
			update: |update| &mut update.display_name,
		},
		ContactField {
			name: "email",
			of: |details| &mut details.email,
			update: |update| &mut update.email,
		},
		ContactField {
			name: "phone",
			of: |details| &mut details.phone,
			update: |update| &mut update.phone,
		},
		ContactField {
			name: "company name",
			of: |details| &mut details.company_name,
			update: |update| &mut update.company_name,
		},
	];

	/// Every contact is listed once, but for one archived.
	async fn listings(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		let all = checks.pages("list", |page| handle.list(page)).await?;
		let is_whole = all.len() == ids.contacts.len()
			&& ids
				.contacts
				.iter()
				.all(|contact| all.iter().any(|listed| listed.id == *contact));
		if !is_whole {
			bevybail!(
				"`list` listed {} of the {} contacts its mock holds, or others",
				all.len(),
				ids.contacts.len()
			);
		}
		// an archived one is still there to be read
		let Some(archived) = &ids.archived else {
			return OK;
		};
		let read = handle.get(archived.clone()).await;
		let is_archived =
			checks.ok("get", read)?.is_some_and(|read| read.archived);
		self.expect("get", "archived contact", is_archived)
	}

	/// An address finds whoever holds it, in either case, and nobody whose own
	/// is only like it.
	async fn finds(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		for email in [
			ids.email.clone(),
			ids.email.to_uppercase().into(),
			ids.email.to_lowercase().into(),
		] {
			let found = handle.find_by_email(email).await;
			let found = checks.ok("find by email", found)?;
			let is_theirs =
				matches!(found.as_slice(), [one] if one.id == ids.contact);
			self.expect("find by email", "contact, in either case", is_theirs)?;
		}
		let piece = ids.email.chars().skip(1).collect::<String>();
		let found = handle.find_by_email(piece.into()).await;
		let found = checks.ok("find by email", found)?;
		self.expect("find by email", "whole address", found.is_empty())
	}

	/// Each read, met by every way a vendor refuses one.
	async fn reads(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		let get = || handle.get(ids.contact.clone());
		checks.read("list", || handle.list(None)).await?;
		checks.read("get", get).await?;
		checks.missing("get", get).await?;
		checks
			.read("find by email", || handle.find_by_email(ids.email.clone()))
			.await
	}

	/// A contact is created as asked, once for each token, whatever becomes of
	/// the reply, and a field the product cannot store is refused.
	async fn creates(&self) -> Result {
		let Self {
			checks,
			handle,
			mock,
			..
		} = self;
		// 1. read back as it was asked for
		let asked = self.details(checks.next_act());
		let created = checks.ok(
			"create",
			handle.create(asked.clone(), CallToken::mint()).await,
		)?;
		let read = self.read(&created.id).await?;
		self.expect("create", "contact as it then reads", read == created)?;
		self.expect("create", "fields", read.details == asked)?;
		self.expect("create", "place in the list", !read.archived)?;
		// 2. nothing is dropped unsaid
		for field in self.unstored() {
			let mut details = self.details(checks.next_act());
			*(field.of)(&mut details) = Some("Conformance".into());
			let answer = handle.create(details, CallToken::mint());
			checks
				.ability(
					&format!("create with a {}", field.name),
					false,
					answer,
				)
				.await?;
		}
		// 3. one with nothing in it is made, or refused with nothing sent
		let sent = mock.calls().len();
		let answer = handle
			.create(ContactDetails::default(), CallToken::mint())
			.await;
		if let Err(err) = answer
			&& let Some(ContactError::Missing { .. }) =
				err.downcast_ref::<ContactError>()
		{
			let is_unsent = mock.calls().len() == sent;
			self.expect("create", "refusal before sending", is_unsent)?;
		}
		// 4. once
		checks
			.act(
				"create",
				handle.supports(ContactAbility::Keyed),
				|act, token| handle.create(self.details(act), token),
				|act| self.count(Self::email(act)),
			)
			.await
	}

	/// Each field is set and cleared alone, the rest kept.
	async fn updates(&self) -> Result {
		let Self { checks, handle, .. } = self;
		let mut held = self.details(checks.next_act());
		let created = handle.create(held.clone(), CallToken::mint()).await;
		let contact = checks.ok("create", created)?.id;
		let other = self.details(checks.next_act());
		// 1. each field set
		for field in Self::FIELDS {
			let Some(value) = (field.of)(&mut other.clone()).clone() else {
				continue;
			};
			let mut update = ContactUpdate::default();
			*(field.update)(&mut update) = FieldUpdate::Set(value.clone());
			*(field.of)(&mut held) = Some(value);
			self.update(&contact, field.name, update, &held).await?;
		}
		// 2. the phone cleared, no product needing one
		if held.phone.is_some() {
			held.phone = None;
			let update = ContactUpdate {
				phone: FieldUpdate::Clear,
				..default()
			};
			self.update(&contact, "phone cleared", update, &held)
				.await?;
		}
		// 3. what the product cannot store
		for field in self.unstored() {
			let mut update = ContactUpdate::default();
			*(field.update)(&mut update) =
				FieldUpdate::Set("Conformance".into());
			let answer = handle.update(contact.clone(), update);
			checks
				.ability(&format!("update of a {}", field.name), false, answer)
				.await?;
		}
		OK
	}

	/// What the product declares works, and what it lacks says so.
	async fn abilities(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		// 1. those changed since one was
		let created = handle
			.create(self.details(checks.next_act()), CallToken::mint())
			.await;
		let created = checks.ok("create", created)?;
		let is_listed = handle.supports(ContactAbility::ListUpdated);
		let since = created.updated.unwrap_or_else(Timestamp::now);
		checks
			.ability(
				"list updated",
				is_listed,
				handle.list_updated(since, None),
			)
			.await?;
		if is_listed {
			let updated = checks
				.listing("list updated", |page| {
					handle.list_updated(since, page)
				})
				.await?;
			// a vendor may keep whole seconds
			let earliest = since - Duration::from_secs(1);
			self.expect(
				"list updated",
				"contact just made",
				updated.iter().any(|updated| updated.id == created.id),
			)?;
			self.expect(
				"list updated",
				"time",
				updated.iter().all(|updated| {
					updated.updated.is_none_or(|time| time >= earliest)
				}),
			)?;
			checks
				.read("list updated", || handle.list_updated(since, None))
				.await?;
		}
		// 2. the product's own fields
		let has_custom = handle.supports(ContactAbility::CustomFields);
		if has_custom == ids.details.custom_fields.is_empty() {
			bevybail!(
				"give the mock's details custom fields where its product has \
				 `CustomFields`, and none where it lacks them"
			);
		}
		if !has_custom {
			let mut details = self.details(checks.next_act());
			details
				.custom_fields
				.insert("conformance".into(), Value::Bool(true));
			let answer = handle.create(details, CallToken::mint());
			checks
				.ability("create with custom fields", false, answer)
				.await?;
		}
		OK
	}

	// ---- what the checks are made of ----

	/// The address of the act of this number, unlike any the mock holds.
	fn email(act: usize) -> SmolStr {
		format!("conformance-{act}@example.com").into()
	}

	/// The mock's number with the act's own last digits, written as its vendor
	/// writes one, since a shop may let one contact alone hold it.
	fn phone(held: &str, act: usize) -> SmolStr {
		let digits = held.chars().filter(char::is_ascii_digit).count();
		let own = format!("{:04}", act % 10_000);
		let mut place = 0;
		held.chars()
			.map(|char| {
				if !char.is_ascii_digit() {
					return char;
				}
				place += 1;
				// the last four of them
				(place + own.len())
					.checked_sub(digits + 1)
					.and_then(|index| own.chars().nth(index))
					.unwrap_or(char)
			})
			.collect::<String>()
			.into()
	}

	/// The mock's details as those of the act of this number.
	fn details(&self, act: usize) -> ContactDetails {
		let own = |held: &Option<SmolStr>, own: String| {
			held.is_some().then(|| own.into())
		};
		let held = &self.ids.details;
		ContactDetails {
			given_name: own(&held.given_name, format!("Given{act}")),
			family_name: own(&held.family_name, format!("Family{act}")),
			display_name: own(
				&held.display_name,
				format!("Given{act} Family{act}"),
			),
			email: own(&held.email, Self::email(act).into()),
			phone: held.phone.as_deref().map(|phone| Self::phone(phone, act)),
			company_name: own(&held.company_name, format!("Company {act}")),
			custom_fields: held.custom_fields.clone(),
		}
	}

	/// The fields the product does not store.
	fn unstored(&self) -> Vec<ContactField> {
		Self::FIELDS
			.into_iter()
			.filter(|field| (field.of)(&mut self.ids.details.clone()).is_none())
			.collect()
	}

	/// Apply `update`, after which the contact is `held` and answered as it
	/// reads.
	async fn update(
		&self,
		contact: &ContactId,
		what: &str,
		update: ContactUpdate,
		held: &ContactDetails,
	) -> Result {
		let answer = self.handle.update(contact.clone(), update).await;
		let answer = self.checks.ok("update", answer)?;
		let read = self.read(contact).await?;
		self.expect("update", "contact as it then reads", read == answer)?;
		self.expect("update", what, read.details == *held)
	}

	/// The contact as it reads now, which must be there.
	async fn read(&self, contact: &ContactId) -> Result<Contact> {
		let read = self.handle.get(contact.clone()).await;
		match self.checks.ok("get", read)? {
			Some(read) => read.xok(),
			None => bevybail!("`get` finds no contact `{contact}`"),
		}
	}

	/// How many contacts have this address.
	fn count(&self, email: SmolStr) -> Reply<usize> {
		let handle = self.handle.clone();
		Box::pin(async move {
			let mut contacts =
				Box::pin(Paged::stream(move |page| handle.list(page)));
			let mut count = 0;
			while let Some(contact) = contacts.next().await {
				if contact?.details.email.as_ref() == Some(&email) {
					count += 1;
				}
			}
			count.xok()
		})
	}

	fn expect(&self, what: &str, field: &str, holds: bool) -> Result {
		match holds {
			true => OK,
			false => bevybail!("`{what}` did not give its {field}"),
		}
	}
}

#[cfg(test)]
mod test {
	use super::super::accounting_suite::test::*;
	use super::*;
	use serde_json::json;
	use std::sync::Arc;
	use std::sync::Mutex;
	use std::sync::MutexGuard;
	use std::sync::PoisonError;

	// ---- the adapter ----

	/// Its contacts, which hold fields of their own, no company, and no time.
	#[derive(Debug, Clone, Component, Reflect)]
	#[reflect(Component)]
	#[component(on_insert = ProductMount::on_insert::<OfficeContacts>)]
	struct OfficeContacts {
		#[entities]
		account: Entity,
		#[reflect(default)]
		flaw: OfficeFlaw,
		#[reflect(default)]
		verbs: Vec<SmolStr>,
	}

	impl ProductTag for OfficeContacts {
		const ID: &'static str = "office_contacts";
		fn source(&self) -> ProductSource {
			ProductSource::Account(self.account)
		}
		fn verbs(&self) -> &[SmolStr] { &self.verbs }
		fn scopes() -> Vec<ScopeNeed> { Vec::new() }
		fn land(&self, mount: &mut ProductMount) -> Result {
			let api = mount.api(
				OfficeAccount::base()?,
				Audience::Account,
				StatusReader,
			)?;
			mount.contract(ContactBook::new(OfficeCards {
				api: OfficeApi(api),
				flaw: self.flaw,
			}))
		}
	}

	#[derive(Clone)]
	struct OfficeCards {
		api: OfficeApi,
		flaw: OfficeFlaw,
	}

	impl OfficeCards {
		/// Refuse the field it cannot store.
		fn check(&self, has_company: bool) -> Result {
			match has_company && self.flaw != OfficeFlaw::Drops {
				true => Err(Unsupported {
					product: self.id(),
					ability: "company name".into(),
					tried: "a contact is a person",
				}
				.into()),
				false => OK,
			}
		}
	}

	impl ProductProvider for OfficeCards {
		fn id(&self) -> &'static str { "office_contacts" }
		fn describe(&self) -> String { "office contacts".into() }
	}

	impl ContactProvider for OfficeCards {
		fn lacks(&self, ability: ContactAbility) -> Option<&'static str> {
			match ability {
				ContactAbility::CustomFields => None,
				ContactAbility::ListUpdated => Some("it keeps no time"),
				ContactAbility::Keyed => Some("no key is documented"),
			}
		}
		fn list(&self, page: Option<PageCursor>) -> Reply<Paged<Contact>> {
			self.api.call("list", json!(page), Resend::Safe)
		}
		fn get(&self, id: ContactId) -> Reply<Option<Contact>> {
			self.api.find("get", json!(id))
		}
		/// The vendor searches for any part of an address, in either case.
		fn find_by_email(&self, email: SmolStr) -> Reply<Vec<Contact>> {
			let is_whole = self.flaw != OfficeFlaw::ForgetsFilters;
			let found = self.api.call::<Vec<Contact>>(
				"search",
				json!(email),
				Resend::Safe,
			);
			Box::pin(async move {
				found
					.await?
					.into_iter()
					.filter(|contact| {
						!is_whole
							|| contact.details.email.as_ref().is_some_and(
								|held| held.eq_ignore_ascii_case(&email),
							)
					})
					.collect::<Vec<_>>()
					.xok()
			})
		}
		fn create(
			&self,
			details: ContactDetails,
			_: CallToken,
		) -> Reply<Contact> {
			if let Err(err) = self.check(details.company_name.is_some()) {
				return Box::pin(async move { Err(err) });
			}
			if details.email.is_none() {
				let field = "email".into();
				return Box::pin(async move {
					Err(ContactError::Missing { field }.into())
				});
			}
			let details = ContactDetails {
				company_name: None,
				..details
			};
			self.api.call("create", json!(details), self.flaw.resend())
		}
		fn update(
			&self,
			id: ContactId,
			update: ContactUpdate,
		) -> Reply<Contact> {
			let has_company = update.company_name != FieldUpdate::Keep;
			if let Err(err) = self.check(has_company) {
				return Box::pin(async move { Err(err) });
			}
			self.api.call("update", json!([id, update]), Resend::Safe)
		}
	}

	// ---- its mock ----

	/// Seven contacts, three to a page, and one archived.
	#[derive(Clone)]
	struct CardsMock(Arc<Mutex<Vec<Contact>>>);

	impl Default for CardsMock {
		fn default() -> Self {
			let mut cards = (1..=8)
				.map(|index| {
					Self::card(index, ContactDetails {
						email: Some(format!("P{index}@Example.com").into()),
						..default()
					})
				})
				.collect::<Vec<_>>();
			cards[7].archived = true;
			Self(Arc::new(Mutex::new(cards)))
		}
	}

	impl CardsMock {
		fn card(index: usize, details: ContactDetails) -> Contact {
			Contact {
				id: ContactId::parse(&index.to_string()).unwrap(),
				details,
				archived: false,
				updated: None,
			}
		}

		fn cards(&self) -> MutexGuard<'_, Vec<Contact>> {
			self.0.lock().unwrap_or_else(PoisonError::into_inner)
		}

		fn ids(&self) -> ContactMockIds {
			let id =
				|index: usize| ContactId::parse(&index.to_string()).unwrap();
			ContactMockIds {
				contacts: (1..=7).map(id).collect(),
				archived: Some(id(8)),
				contact: id(1),
				email: "P1@Example.com".into(),
				details: ContactDetails {
					given_name: Some("Wren".into()),
					family_name: Some("Hill".into()),
					display_name: Some("Wren Hill".into()),
					email: Some("wren@example.com".into()),
					phone: Some("5550 1234".into()),
					company_name: None,
					custom_fields: [("desk".into(), Value::Bool(true))].into(),
				},
			}
		}

		fn reply(&self, action: &str, body: &[u8]) -> Result<Response> {
			let mut cards = self.cards();
			match action {
				"list" => {
					let listed = cards
						.iter()
						.filter(|card| !card.archived)
						.cloned()
						.collect();
					Response::with_json(&OfficeReplies::page(
						listed,
						serde_json::from_slice(body)?,
					))
				}
				"get" => {
					let id = serde_json::from_slice::<ContactId>(body)?;
					match cards.iter().find(|card| card.id == id) {
						Some(card) => Response::with_json(card),
						None => Response::not_found().xok(),
					}
				}
				"search" => {
					let term =
						serde_json::from_slice::<String>(body)?.to_lowercase();
					let found = cards
						.iter()
						.filter(|card| {
							card.details.email.as_ref().is_some_and(|email| {
								email.to_lowercase().contains(&term)
							})
						})
						.collect::<Vec<_>>();
					Response::with_json(&found)
				}
				"create" => {
					let details = serde_json::from_slice(body)?;
					let card = Self::card(cards.len() + 1, details);
					cards.push(card.clone());
					Response::with_json(&card)
				}
				"update" => {
					let (id, update) = serde_json::from_slice::<(
						ContactId,
						ContactUpdate,
					)>(body)?;
					let Some(card) =
						cards.iter_mut().find(|card| card.id == id)
					else {
						return Response::not_found().xok();
					};
					for field in ContactsSuite::FIELDS {
						let held = (field.of)(&mut card.details);
						let update =
							(field.update)(&mut update.clone()).clone();
						*held = update.apply(held.take());
					}
					Response::with_json(card)
				}
				_ => Response::not_found().xok(),
			}
		}
	}

	impl VendorMock for CardsMock {
		fn install(&self, app: &mut App) {
			app.register_type::<OfficeAccount>()
				.register_type::<OfficeContacts>();
		}
		fn answer(
			&self,
			request: Request,
		) -> SendBoxedFuture<Result<Response>> {
			let this = self.clone();
			Box::pin(async move {
				let (parts, body) = request.into_parts();
				let body = body.into_bytes().await?;
				let action = parts.path().last().cloned().unwrap_or_default();
				this.reply(&action, &body)
			})
		}
		fn refuse(
			&self,
			_: &Request,
			refusal: MockRefusal,
		) -> Option<Response> {
			OfficeReplies::refuse(refusal)
		}
		fn happen(&self, _: MockEvent) {}
	}

	// ---- its suite ----

	async fn run(flaw: OfficeFlaw) -> Result {
		let mock = CardsMock::default();
		let ids = mock.ids();
		let scene = format!(
			r#"
<OfficeAccount bx:ref="office" name="office"/>
<OfficeContacts account=$entity:office flaw={flaw:?} verbs=["contacts"]/>
"#
		);
		MockTransport::new(mock)
			.run(&scene, move |scene| async move {
				let contacts = scene.handle::<ContactBook>().await?;
				ContactBook::run(contacts, scene.mock.clone(), ids).await
			})
			.await
	}

	async fn found(flaw: OfficeFlaw) -> String {
		run(flaw).await.unwrap_err().to_string()
	}

	/// Contacts with fields of their own, no time and no key.
	#[beet::test(timeout_ms = 30_000)]
	async fn conforms() { run(OfficeFlaw::Absent).await.unwrap(); }

	/// One that creates again when its reply is lost is found out.
	#[beet::test(timeout_ms = 30_000)]
	async fn finds_an_act_done_twice() {
		found(OfficeFlaw::Resends)
			.await
			.xpect_contains("happened 2 times");
	}

	/// An address like the one sought is another person's.
	#[beet::test(timeout_ms = 30_000)]
	async fn finds_a_near_match() {
		found(OfficeFlaw::ForgetsFilters)
			.await
			.xpect_contains("whole address");
	}

	/// A company nobody stored is one nobody was told of.
	#[beet::test(timeout_ms = 30_000)]
	async fn finds_a_field_dropped() {
		found(OfficeFlaw::Drops)
			.await
			.xpect_contains("company name");
	}
}
