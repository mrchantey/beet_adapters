//! The members of a [`MomenceClient`]'s studio.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

impl WireMember {
	fn read(&self) -> Result<Contact> {
		Contact {
			id: ContactId::parse(&self.id.to_string())?,
			details: ContactDetails {
				given_name: said(self.first_name.clone()),
				family_name: said(self.last_name.clone()),
				email: said(self.email.clone()),
				phone: said(self.phone_number.clone()),
				..default()
			},
			archived: false,
			updated: None,
		}
		.xok()
	}
}

/// One change to a member, each being a call of its own.
struct MemberChange {
	/// What it changes, for an error to say.
	field: &'static str,
	request: Request,
}

impl ContactProvider for MomenceClient {
	fn lacks(&self, ability: ContactAbility) -> Option<&'static str> {
		match ability {
			ContactAbility::ListUpdated => Some(
				"members are listed by when they were first or last seen, and \
				 none says when it changed",
			),
			ContactAbility::CustomFields => {
				Some("a member's own fields are read there and never written")
			}
			ContactAbility::Keyed => Some("it takes no key"),
		}
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			let page = match &page {
				Some(page) => page.as_str().parse()?,
				None => 0,
			};
			let (members, next) = this
				.page::<WireMember>(
					"list members",
					Self::members(),
					page,
					Self::MOST,
				)
				.await?;
			Paged {
				items: members
					.iter()
					.map(WireMember::read)
					.collect::<Result<_>>()?,
				next: next.map(|page| PageCursor::new(page.to_string())),
			}
			.xok()
		})
	}

	fn get(&self, id: ContactId) -> Reply<Option<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			// every id of Momence's is a number
			let Ok(id) = id.as_str().parse() else {
				return None.xok();
			};
			this.find_member(id)
				.await?
				.map(|member| member.read())
				.transpose()
		})
	}

	fn find_by_email(&self, email: SmolStr) -> Reply<Vec<Contact>> {
		let this = self.clone();
		Box::pin(async move { this.by_email(&email).await })
	}

	/// Momence says nothing of an address somebody has already, so it is looked
	/// for first.
	fn create(
		&self,
		details: ContactDetails,
		_token: CallToken,
	) -> Reply<Contact> {
		/// By [Add member](https://api.docs.momence.com/reference/apiv2hostmemberscontroller_create).
		#[derive(Deserialize)]
		#[serde(rename_all = "camelCase")]
		struct Added {
			member_id: i64,
		}
		let this = self.clone();
		Box::pin(async move {
			const ACTION: &str = "add member";
			// 1. all it needs, and nothing it does not keep
			Self::check_kept(
				details.display_name.is_some(),
				details.company_name.is_some(),
			)?;
			let need = |field: &'static str, held: &Option<SmolStr>| {
				said(held.clone()).ok_or_else(|| {
					BevyError::from(ContactError::Missing {
						field: field.into(),
					})
				})
			};
			let given_name = need("given_name", &details.given_name)?;
			let family_name = need("family_name", &details.family_name)?;
			let email = need("email", &details.email)?;
			this.check_free(&email, None).await?;
			// 2. added
			let mut body = json!({
				"email": email,
				"firstName": given_name,
				"lastName": family_name,
			});
			if let Some(phone) = said(details.phone) {
				body["phoneNumber"] = json!(phone);
			}
			let request =
				Request::post("host/members").with_json_body(&body)?;
			let added = this
				.api
				.send(ACTION, request, Resend::Once {
					look: "look for them by `contacts/find`",
				})
				.await?
				.json::<Added>()?;
			// 3. as they then read
			this.member_after(ACTION, added.member_id, "they were added")
				.await
		})
	}

	fn update(&self, id: ContactId, update: ContactUpdate) -> Reply<Contact> {
		let this = self.clone();
		Box::pin(async move { this.update_member(id, update).await })
	}
}

impl MomenceClient {
	/// Every member, whoever came first first
	/// ([Get members](https://api.docs.momence.com/reference/apiv2hostmemberscontroller_list)).
	fn members() -> Request {
		Self::sorted(Request::get("host/members"), "firstSeenAt")
	}

	/// Whoever has the address `email`, in either case. A search finds more than
	/// that, no page saying how it matches.
	async fn by_email(&self, email: &str) -> Result<Vec<Contact>> {
		let sought = email.trim().to_lowercase();
		// a search for nothing would be every member
		if sought.is_empty() {
			return Vec::new().xok();
		}
		let request = Self::members().with_param("query", email.trim());
		self.all::<WireMember>("find member", request)
			.await?
			.iter()
			.filter(|member| {
				member
					.email
					.as_ref()
					.is_some_and(|held| held.trim().to_lowercase() == sought)
			})
			.map(WireMember::read)
			.collect()
	}

	/// Error where somebody but `own` has the address `email`.
	async fn check_free(&self, email: &str, own: Option<&ContactId>) -> Result {
		let is_taken = self
			.by_email(email)
			.await?
			.iter()
			.any(|held| Some(&held.id) != own);
		match is_taken {
			true => Err(ContactError::Taken {
				field: "email".into(),
			}
			.into()),
			false => OK,
		}
	}

	/// Error for a name Momence keeps no place for.
	fn check_kept(has_display_name: bool, has_company_name: bool) -> Result {
		let (ability, tried) = match (has_display_name, has_company_name) {
			(true, _) => (
				"display name",
				"a member has a first and a last name, and no other",
			),
			(_, true) => ("company name", "a member is a person"),
			_ => return OK,
		};
		Err(Unsupported {
			product: Momence::ID,
			ability: ability.into(),
			tried,
		}
		.into())
	}

	/// The member `id` once `done`, a failure to read them being no sign that
	/// nothing was.
	async fn member_after(
		&self,
		action: &'static str,
		id: i64,
		done: &str,
	) -> Result<Contact> {
		let unread = |why: String| {
			Self::failure(
				action,
				ApiFailureKind::OutcomeUnknown,
				format!(
					"{done}, and member `{id}` would not then be read: {why}"
				),
			)
		};
		match self.find_member(id).await {
			Ok(Some(member)) => member.read(),
			Ok(None) => Err(unread("there is none".into())),
			Err(err) => Err(unread(err.to_string())),
		}
	}

	async fn update_member(
		&self,
		id: ContactId,
		update: ContactUpdate,
	) -> Result<Contact> {
		const ACTION: &str = "update member";
		// 1. whom, and nothing Momence does not keep
		Self::check_kept(
			update.display_name != FieldUpdate::Keep,
			update.company_name != FieldUpdate::Keep,
		)?;
		let held = match id.as_str().parse() {
			Ok(id) => self.find_member(id).await?,
			Err(_) => None,
		}
		.ok_or_else(|| {
			Self::failure(
				ACTION,
				ApiFailureKind::NotFound,
				format!("there is no member `{id}`"),
			)
		})?;
		// 2. what that comes to, before any of it is sent
		let changes = self.member_changes(&id, &held, update).await?;
		if changes.is_empty() {
			return held.read();
		}
		// 3. one after another, an error saying which were made
		let mut made = Vec::<&str>::new();
		for MemberChange { field, request } in changes {
			// each sets what it names, so may be sent again
			if let Err(err) = self.api.send(ACTION, request, Resend::Safe).await
			{
				return match made.is_empty() {
					true => Err(err),
					false => Err(Self::failure(
						ACTION,
						ApiFailureKind::OutcomeUnknown,
						format!(
							"their {} was changed, and then their {field} was \
							 not: {err}",
							made.join(" and ")
						),
					)),
				};
			}
			made.push(field);
		}
		self.member_after(
			ACTION,
			held.id,
			&format!("their {} was changed", made.join(" and ")),
		)
		.await
	}

	/// The calls that make `held` what `update` says, none for what it is
	/// already.
	async fn member_changes(
		&self,
		id: &ContactId,
		held: &WireMember,
		update: ContactUpdate,
	) -> Result<Vec<MemberChange>> {
		let path = format!("host/members/{}", held.id);
		let now = held.read()?.details;
		let need = |field: &'static str, value: Option<SmolStr>| {
			said(value).ok_or_else(|| {
				BevyError::from(ContactError::Missing {
					field: field.into(),
				})
			})
		};
		let mut changes = Vec::new();
		// 1. the two names, one call setting both
		let names = (
			update.given_name.apply(now.given_name.clone()),
			update.family_name.apply(now.family_name.clone()),
		);
		if names != (now.given_name, now.family_name) {
			changes.push(MemberChange {
				field: "name",
				request: Request::put(format!("{path}/name")).with_json_body(
					&json!({
						"firstName": need("given_name", names.0)?,
						"lastName": need("family_name", names.1)?,
					}),
				)?,
			});
		}
		// 2. the phone, which may be none
		let phone = said(update.phone.apply(now.phone.clone()));
		if phone != now.phone {
			let path = format!("{path}/phone-number");
			changes.push(MemberChange {
				field: "phone",
				request: match phone {
					Some(phone) => Request::put(path)
						.with_json_body(&json!({ "phoneNumber": phone }))?,
					None => Request::delete(path),
				},
			});
		}
		// 3. the address they sign in with, last, somebody else's never taken
		let email = update.email.apply(now.email.clone());
		if email != now.email {
			let email = need("email", email)?;
			self.check_free(&email, Some(id)).await?;
			changes.push(MemberChange {
				field: "email",
				request: Request::put(format!("{path}/email"))
					.with_json_body(&json!({ "email": email }))?,
			});
		}
		changes.xok()
	}
}
