//! The [customers](https://developer.squareup.com/reference/square/customers-api)
//! of a [`SquareClient`]'s seller, each
//! [custom attribute](https://developer.squareup.com/docs/customer-custom-attributes-api/overview)
//! a field of its own.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde::de::IgnoredAny;
use serde_json::Value as Json;
use serde_json::json;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireCustomer {
	pub id: SmolStr,
	#[serde(flatten)]
	pub name: WireName,
	company_name: Option<SmolStr>,
	pub email_address: Option<SmolStr>,
	pub phone_number: Option<SmolStr>,
	updated_at: Option<WireTime>,
}

#[derive(Deserialize)]
struct WireDefinition {
	key: SmolStr,
}

#[derive(Deserialize)]
struct WireAttribute {
	key: SmolStr,
	#[serde(default)]
	value: Value,
}

/// Each customer asked for, under the id it was asked for by.
#[derive(Deserialize)]
struct WireCustomers {
	#[serde(default)]
	responses: HashMap<SmolStr, WireCustomerAnswer>,
}

#[derive(Deserialize)]
struct WireCustomerAnswer {
	customer: Option<WireCustomer>,
}

impl WireCustomer {
	fn read(self, custom_fields: BTreeMap<SmolStr, Value>) -> Result<Contact> {
		let text =
			|field: Option<SmolStr>| field.filter(|text| !text.is_empty());
		Contact {
			id: ContactId::parse(&self.id)?,
			details: ContactDetails {
				given_name: text(self.name.given_name),
				family_name: text(self.name.family_name),
				display_name: None,
				email: text(self.email_address),
				phone: text(self.phone_number),
				company_name: text(self.company_name),
				custom_fields,
			},
			archived: false,
			updated: self.updated_at.map(|time| time.0),
		}
		.xok()
	}
}

impl SquareClient {
	pub(crate) const CUSTOMERS: &'static str = "v2/customers";
	const FIELDS: &'static str = "custom-attributes";

	/// Every customer there is.
	pub(crate) fn every_customer() -> Listing {
		Listing::get("list customers", Self::CUSTOMERS).with("limit", 100)
	}

	fn search_customers(filter: Json) -> Listing {
		Listing::search(
			"search customers",
			"v2/customers/search",
			json!({ "limit": 100, "query": { "filter": filter } }),
		)
	}

	/// The keys of the custom attributes the seller has.
	async fn field_keys(&self) -> Result<Vec<SmolStr>> {
		let listing = Listing::get(
			"list custom attributes",
			"v2/customers/custom-attribute-definitions",
		)
		.with("limit", 100);
		self.all::<WireDefinition>(&listing)
			.await?
			.into_iter()
			.map(|field| field.key)
			.collect::<Vec<_>>()
			.xok()
	}

	/// Each of `customers` with its custom attributes, which Square answers of
	/// one at a time, and not at all where the seller has none.
	async fn read_customers(
		&self,
		customers: Vec<WireCustomer>,
	) -> Result<Vec<Contact>> {
		let has_fields =
			!customers.is_empty() && !self.field_keys().await?.is_empty();
		async_ext::try_join_all_bounded(
			3,
			customers.into_iter().map(|customer| async move {
				let fields = match has_fields {
					true => self.fields_of(&customer.id).await?,
					false => default(),
				};
				customer.read(fields)
			}),
		)
		.await
	}

	async fn read_customer(&self, customer: WireCustomer) -> Result<Contact> {
		self.read_customers(vec![customer])
			.await?
			.pop()
			.ok_or_else(|| bevyhow!("a customer was read as none"))
	}

	async fn fields_of(
		&self,
		customer: &str,
	) -> Result<BTreeMap<SmolStr, Value>> {
		const ACTION: &str = "read custom attributes";
		let path = Self::path(ACTION, Self::CUSTOMERS, customer)?;
		let listing = Listing::get(ACTION, format!("{path}/{}", Self::FIELDS))
			.with("limit", 100);
		self.all::<WireAttribute>(&listing)
			.await?
			.into_iter()
			.map(|field| (field.key, field.value))
			.collect::<BTreeMap<_, _>>()
			.xok()
	}

	/// Refuse a field that is none of `keys`, before anything is written.
	fn check_fields<'a>(
		action: &str,
		keys: &[SmolStr],
		mut names: impl Iterator<Item = &'a SmolStr>,
	) -> Result {
		match names.find(|name| !keys.contains(name)) {
			Some(name) => Err(Self::failure(
				action,
				ApiFailureKind::Invalid,
				format!(
					"the seller has no custom attribute `{name}`, so nothing \
					 was sent"
				),
			)),
			None => OK,
		}
	}

	/// Set or clear each of `fields`.
	async fn write_fields(
		&self,
		customer: &str,
		fields: &BTreeMap<SmolStr, FieldUpdate<Value>>,
		token: &CallToken,
	) -> Result {
		const ACTION: &str = "write custom attribute";
		let place = format!(
			"{}/{}",
			Self::path(ACTION, Self::CUSTOMERS, customer)?,
			Self::FIELDS
		);
		for (index, (name, field)) in fields.iter().enumerate() {
			let path = Self::path(ACTION, &place, name)?;
			match field {
				FieldUpdate::Keep => {}
				FieldUpdate::Set(value) => {
					self.write::<IgnoredAny>(
						ACTION,
						Request::post(path),
						json!({ "custom_attribute": { "value": value } }),
						// the customer itself is under the first
						&token.part(index + 1),
					)
					.await?;
				}
				FieldUpdate::Clear => {
					let request = Request::delete(path);
					match self.api.send(ACTION, request, Resend::Safe).await {
						Err(err)
							if Self::refusal(&err)
								!= Some(ApiFailureKind::NotFound) =>
						{
							return Err(err);
						}
						_ => {}
					}
				}
			}
		}
		OK
	}

	/// Make a customer of whatever `details` gives.
	pub(crate) async fn add_customer(
		&self,
		details: Json,
		token: &CallToken,
	) -> Result<WireCustomer> {
		self.write::<WireOne<WireCustomer>>(
			"create customer",
			Request::post(Self::CUSTOMERS),
			Self::given(details),
			token,
		)
		.await?
		.item
		.xok()
	}

	/// Whoever has each of `ids`, one removed since left out. One
	/// [merged](https://developer.squareup.com/docs/customers-api/duplicated-customers)
	/// into another is that other.
	pub(crate) async fn customers(
		&self,
		ids: Vec<SmolStr>,
	) -> Result<HashMap<SmolStr, WireCustomer>> {
		let mut found = HashMap::default();
		for ids in ids.chunks(100) {
			let request = Request::post("v2/customers/bulk-retrieve")
				.with_json_body(&json!({ "customer_ids": ids }))?;
			let answer = self
				.read::<WireCustomers>("read customers", request)
				.await?;
			found.extend(
				answer
					.responses
					.into_iter()
					.filter_map(|(id, answer)| Some((id, answer.customer?))),
			);
		}
		found.xok()
	}

	/// Error for a name Square keeps no place for.
	fn check_stored(is_kept: bool) -> Result {
		match is_kept {
			true => OK,
			false => Err(Unsupported {
				product: Square::ID,
				ability: "display name".into(),
				tried: "a customer has a given and a family name, and beside \
				        them only a nickname",
			}
			.into()),
		}
	}
}

impl ContactProvider for SquareClient {
	fn lacks(&self, _: ContactAbility) -> Option<&'static str> { None }

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			let Paged { items, next } = this
				.page::<WireCustomer>(&Self::every_customer(), page.as_ref())
				.await?;
			Paged {
				items: this.read_customers(items).await?,
				next,
			}
			.xok()
		})
	}

	fn get(&self, id: ContactId) -> Reply<Option<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			let found = this
				.find::<WireOne<WireCustomer>>(
					"get customer",
					Self::CUSTOMERS,
					id.as_str(),
				)
				.await?;
			match found {
				Some(found) => {
					this.read_customer(found.item).await?.xsome().xok()
				}
				None => None.xok(),
			}
		})
	}

	fn find_by_email(&self, email: SmolStr) -> Reply<Vec<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			let sought = email.to_lowercase();
			let listing = Self::search_customers(json!({
				"email_address": { "exact": email },
			}));
			let mut found = this.all::<WireCustomer>(&listing).await?;
			found.retain(|customer| {
				customer
					.email_address
					.as_ref()
					.is_some_and(|held| held.to_lowercase() == sought)
			});
			this.read_customers(found).await
		})
	}

	fn list_updated(
		&self,
		since: Timestamp,
		page: Option<PageCursor>,
	) -> Reply<Paged<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			let listing = Self::search_customers(json!({
				"updated_at": { "start_at": since.format_iso8601() },
			}));
			let Paged { mut items, next } =
				this.page::<WireCustomer>(&listing, page.as_ref()).await?;
			items.retain(|customer| {
				customer.updated_at.is_none_or(|time| time.0 >= since)
			});
			Paged {
				items: this.read_customers(items).await?,
				next,
			}
			.xok()
		})
	}

	fn create(
		&self,
		details: ContactDetails,
		token: CallToken,
	) -> Reply<Contact> {
		let this = self.clone();
		Box::pin(async move {
			// 1. what Square would refuse, or would refuse half way
			Self::check_stored(details.display_name.is_none())?;
			let is_known = [
				&details.given_name,
				&details.family_name,
				&details.company_name,
				&details.email,
				&details.phone,
			]
			.into_iter()
			.flatten()
			.any(|text| !text.trim().is_empty());
			if !is_known {
				return Err(ContactError::Missing {
					field: "email".into(),
				}
				.into());
			}
			if !details.custom_fields.is_empty() {
				Self::check_fields(
					"create customer",
					&this.field_keys().await?,
					details.custom_fields.keys(),
				)?;
			}
			// 2. as one new
			let customer = this
				.add_customer(
					json!({
						"given_name": details.given_name,
						"family_name": details.family_name,
						"company_name": details.company_name,
						"email_address": details.email,
						"phone_number": details.phone,
					}),
					&token,
				)
				.await?;
			// 3. and each field of its own, which is a call of its own
			let fields = details
				.custom_fields
				.iter()
				.map(|(name, value)| {
					(name.clone(), FieldUpdate::Set(value.clone()))
				})
				.collect();
			this.write_fields(&customer.id, &fields, &token)
				.await
				.map_err(|err| {
					// they are there, so it is not that nothing was made
					let made = Self::recorded(err, &customer.id);
					let message = made.to_string();
					match made.downcast_ref::<ApiError>() {
						Some(_) => Self::failure(
							"create customer",
							ApiFailureKind::OutcomeUnknown,
							message,
						),
						None => made,
					}
				})?;
			customer.read(details.custom_fields)
		})
	}

	fn update(&self, id: ContactId, update: ContactUpdate) -> Reply<Contact> {
		let this = self.clone();
		Box::pin(async move {
			let action = "update customer";
			Self::check_stored(update.display_name == FieldUpdate::Keep)?;
			let path = Self::path(action, Self::CUSTOMERS, id.as_str())?;
			// 1. what is of this seller's alone, as it stands
			let keys = this.field_keys().await?;
			let sets = update
				.custom_fields
				.iter()
				.filter(|(_, field)| matches!(field, FieldUpdate::Set(_)))
				.map(|(name, _)| name);
			Self::check_fields(action, &keys, sets)?;
			let mut fields = match keys.is_empty() {
				true => default(),
				false => this.fields_of(id.as_str()).await?,
			};
			// 2. what is said of everybody, `null` clearing it
			let mut body = serde_json::Map::new();
			for (key, field) in [
				("given_name", update.given_name),
				("family_name", update.family_name),
				("company_name", update.company_name),
				("email_address", update.email),
				("phone_number", update.phone),
			] {
				match field {
					FieldUpdate::Keep => {}
					FieldUpdate::Set(text) => {
						body.insert(key.into(), json!(text));
					}
					FieldUpdate::Clear => {
						body.insert(key.into(), Json::Null);
					}
				}
			}
			let customer = match body.is_empty() {
				true => {
					this.read::<WireOne<WireCustomer>>(
						action,
						Request::get(path),
					)
					.await?
				}
				false => {
					this.settle::<WireOne<WireCustomer>>(
						action,
						Request::put(path).with_json_body(&body)?,
					)
					.await?
				}
			}
			.item;
			// 3. and each field of its own
			this.write_fields(
				&customer.id,
				&update.custom_fields,
				&CallToken::mint(),
			)
			.await?;
			for (name, field) in update.custom_fields {
				match field {
					FieldUpdate::Keep => {}
					FieldUpdate::Set(value) => {
						fields.insert(name, value);
					}
					FieldUpdate::Clear => {
						fields.remove(&name);
					}
				}
			}
			customer.read(fields)
		})
	}
}

impl SquareClient {
	/// `err`, and that `customer` was made before it, which stays.
	pub(crate) fn recorded(err: BevyError, customer: &str) -> BevyError {
		let Some(refused) = err.downcast_ref::<ApiError>() else {
			return err;
		};
		let mut refused = refused.clone();
		refused.failure.message.push_str(&format!(
			". A customer was made for them, so go on with the known contact \
			 `{customer}`"
		));
		refused.into()
	}
}
