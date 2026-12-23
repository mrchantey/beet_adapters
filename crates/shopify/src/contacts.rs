//! The customers of a [`ShopifyClient`], by
//! [`customers`](https://shopify.dev/docs/api/admin-graphql/2026-10/queries/customers),
//! each metafield a field of its own, ie `custom.birthday`.
use crate::documents;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::collections::BTreeMap;

#[derive(Deserialize)]
struct WireCustomers {
	customers: Connection<WireCustomer>,
}

#[derive(Deserialize)]
struct WireOneCustomer {
	customer: Option<WireCustomer>,
}

/// Whoever holds an address, asked for in two ways.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", bound = "T: DeserializeOwned")]
pub(crate) struct WireFound<T> {
	customer_by_identifier: Option<T>,
	customers: Connection<T>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireCustomer {
	id: SmolStr,
	first_name: Option<SmolStr>,
	last_name: Option<SmolStr>,
	#[serde(with = "beet::prelude::timestamp_iso8601")]
	updated_at: Timestamp,
	default_email_address: Option<WireEmail>,
	default_phone_number: Option<WirePhone>,
	metafields: Connection<WireMetafield>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireEmail {
	email_address: SmolStr,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WirePhone {
	phone_number: SmolStr,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireMetafield {
	namespace: SmolStr,
	key: SmolStr,
	r#type: SmolStr,
	/// Its value as its type has it, `null` where it no longer reads as one.
	json_value: Value,
}

#[derive(Deserialize)]
struct WireMetafields {
	customer: Option<WireCustomerMetafields>,
}

#[derive(Deserialize)]
struct WireCustomerMetafields {
	metafields: Connection<WireMetafield>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireDefinitions {
	metafield_definitions: Connection<WireDefinition>,
}

#[derive(Deserialize)]
struct WireDefinition {
	namespace: SmolStr,
	key: SmolStr,
	r#type: WireDefinitionType,
}

#[derive(Deserialize)]
struct WireDefinitionType {
	name: SmolStr,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireCustomerCreate {
	customer_create: WireCustomerWritten,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireCustomerUpdate {
	customer_update: WireCustomerWritten,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireCustomerWritten {
	customer: Option<WireCustomer>,
	user_errors: Vec<WireUserError>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireMetafieldsDelete {
	metafields_delete: WireErrors,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireErrors {
	user_errors: Vec<WireUserError>,
}

impl<T> WireFound<T> {
	/// Both answers, each customer once by the id `id` tells of it.
	pub fn each(self, id: impl Fn(&T) -> &SmolStr) -> Vec<T> {
		let mut found = Vec::<T>::new();
		for customer in self
			.customer_by_identifier
			.into_iter()
			.chain(self.customers.nodes)
		{
			if found.iter().all(|other| id(other) != id(&customer)) {
				found.push(customer);
			}
		}
		found
	}
}

impl WireMetafield {
	fn name(&self) -> SmolStr {
		format!("{}.{}", self.namespace, self.key).into()
	}
}

/// How a metafield is written, by the
/// [types](https://shopify.dev/docs/apps/build/metafields/list-of-data-types)
/// there are.
struct Metafield;

impl Metafield {
	/// The namespace and key `name` is of.
	fn split(name: &str) -> Result<(&str, &str)> {
		match name.split_once('.') {
			Some((namespace, key))
				if !namespace.is_empty()
					&& !key.is_empty()
					&& !key.contains('.') =>
			{
				(namespace, key).xok()
			}
			_ => bevybail!(
				"`{name}` names no metafield, which is a namespace and a key, \
				 ie `custom.birthday`"
			),
		}
	}

	/// The type of a field nothing defines, by what it is given.
	fn kind(value: &Value) -> &'static str {
		match value {
			Value::Str(text) if text.contains('\n') => "multi_line_text_field",
			Value::Str(_) => "single_line_text_field",
			Value::Bool(_) => "boolean",
			Value::Int(_) | Value::Uint(_) => "number_integer",
			Value::Float(_) => "number_decimal",
			_ => "json",
		}
	}

	/// `value` as the text every type is written as.
	fn text(kind: &str, value: &Value) -> String {
		match value {
			Value::Str(text) if kind != "json" => text.to_string(),
			value => value.to_json_string(),
		}
	}
}

impl ShopifyClient {
	const TAKEN: &'static str = "already been taken";
	pub(crate) const CUSTOMER: &'static str = "Customer";

	/// `customer` with every metafield it has.
	async fn read_customer(&self, customer: WireCustomer) -> Result<Contact> {
		let Connection {
			nodes: mut fields,
			page_info,
		} = customer.metafields;
		let mut page = page_info.next();
		while let Some(after) = page {
			let answer = self
				.graph
				.read::<WireMetafields>(
					documents::LIST_METAFIELDS,
					value!({
						"id": customer.id.as_str(),
						"after": after.as_str(),
					}),
				)
				.await?;
			// removed since its page was read
			let Some(more) = answer.customer else {
				break;
			};
			fields.extend(more.metafields.nodes);
			page = more.metafields.page_info.next();
		}
		let text =
			|field: Option<SmolStr>| field.filter(|text| !text.is_empty());
		Contact {
			id: ContactId::parse(&Gid::read(&customer.id)?)?,
			details: ContactDetails {
				given_name: text(customer.first_name),
				family_name: text(customer.last_name),
				display_name: None,
				email: customer
					.default_email_address
					.map(|email| email.email_address),
				phone: customer
					.default_phone_number
					.map(|phone| phone.phone_number),
				company_name: None,
				custom_fields: fields
					.into_iter()
					.map(|field| (field.name(), field.json_value))
					.collect(),
			},
			archived: false,
			updated: Some(customer.updated_at),
		}
		.xok()
	}

	async fn read_customers(
		&self,
		customers: impl IntoIterator<Item = WireCustomer>,
	) -> Result<Vec<Contact>> {
		async_ext::try_join_all_bounded(
			3,
			customers
				.into_iter()
				.map(|customer| self.read_customer(customer)),
		)
		.await
	}

	/// What finds whoever holds `email`: the address itself, and a search,
	/// which knows either case and not who was made a moment ago.
	pub(crate) fn by_email(email: &str) -> Value {
		value!({
			"email": email,
			"query": format!("email:{}", ShopifyQuery::quoted(email)),
		})
	}

	/// The type of every metafield defined for a customer.
	async fn field_types(&self) -> Result<BTreeMap<SmolStr, SmolStr>> {
		let mut types = BTreeMap::new();
		let mut page = None;
		loop {
			let answer = self
				.graph
				.read::<WireDefinitions>(
					documents::READ_FIELD_TYPES,
					value!({ "after": PageInfo::after(page.as_ref()) }),
				)
				.await?
				.metafield_definitions;
			types.extend(answer.nodes.into_iter().map(|field| {
				(
					format!("{}.{}", field.namespace, field.key).into(),
					field.r#type.name,
				)
			}));
			page = answer.page_info.next();
			if page.is_none() {
				return types.xok();
			}
		}
	}

	/// `fields` as a customer's metafields, each of the type `held` or its
	/// definition says.
	async fn write_fields(
		&self,
		fields: Vec<(SmolStr, Value)>,
		held: Vec<WireMetafield>,
	) -> Result<Value> {
		if fields.is_empty() {
			return Value::list().xok();
		}
		let mut types = self.field_types().await?;
		types
			.extend(held.into_iter().map(|field| (field.name(), field.r#type)));
		fields
			.into_iter()
			.map(|(name, value)| {
				let (namespace, key) = Metafield::split(&name)?;
				let kind = types
					.get(&name)
					.map_or(Metafield::kind(&value), SmolStr::as_str);
				value!({
					"namespace": namespace,
					"key": key,
					"type": kind,
					"value": Metafield::text(kind, &value),
				})
				.xok()
			})
			.collect::<Result<Vec<Value>>>()?
			.xmap(Value::List)
			.xok()
	}

	/// The metafields `id` holds, as they are.
	async fn held_fields(&self, id: &str) -> Result<Vec<WireMetafield>> {
		let mut held = Vec::new();
		let mut page = None;
		loop {
			let answer = self
				.graph
				.read::<WireMetafields>(
					documents::LIST_METAFIELDS,
					value!({
						"id": id,
						"after": PageInfo::after(page.as_ref()),
					}),
				)
				.await?;
			let Some(answer) = answer.customer else {
				return Err(self.no_customer(documents::LIST_METAFIELDS));
			};
			held.extend(answer.metafields.nodes);
			page = answer.metafields.page_info.next();
			if page.is_none() {
				return held.xok();
			}
		}
	}

	fn no_customer(&self, document: &'static str) -> BevyError {
		self.graph.error(
			document,
			ApiFailure::new(ApiFailureKind::NotFound, "there is no customer"),
		)
	}

	/// The error the first of `errors` is, one for a value another customer
	/// holds told as that.
	pub(crate) fn check_customer(
		&self,
		document: &'static str,
		errors: Vec<WireUserError>,
	) -> Result {
		let taken = errors
			.iter()
			.find(|error| error.message.contains(Self::TAKEN))
			.map(|error| ContactError::Taken {
				field: error.blamed().into(),
			});
		if let Some(taken) = taken {
			return Err(taken.into());
		}
		match WireUserError::failure(errors) {
			Some(failure) => Err(self.graph.error(document, failure)),
			None => OK,
		}
	}

	/// Error for a name Shopify keeps no place for.
	fn check_stored(is_kept: [(bool, &'static str); 2]) -> Result {
		for (is_kept, ability) in is_kept {
			if !is_kept {
				return Err(Unsupported {
					product: Shopify::ID,
					ability: ability.into(),
					tried: "a customer has a first and a last name, and a \
					        company is a line of an address",
				}
				.into());
			}
		}
		OK
	}

	/// What a customer is called, and reached by.
	fn write_customer(update: &ContactUpdate) -> Map {
		let mut input = Map::default();
		for (key, field) in [
			("firstName", &update.given_name),
			("lastName", &update.family_name),
			("email", &update.email),
			("phone", &update.phone),
		] {
			let value = match field {
				FieldUpdate::Keep => continue,
				FieldUpdate::Set(text) => Value::str(text.clone()),
				FieldUpdate::Clear => Value::null(),
			};
			input.insert(key, value);
		}
		input
	}

	/// A page of the customers changed at or after `since`, the last to change
	/// first, so nothing after the first that is older.
	pub(crate) fn changed_since<T>(
		since: Option<Timestamp>,
		page: Connection<T>,
		updated: impl Fn(&T) -> Timestamp,
	) -> Paged<T> {
		let next = page.page_info.next();
		let count = page.nodes.len();
		let items = page
			.nodes
			.into_iter()
			.filter(|item| since.is_none_or(|since| updated(item) >= since))
			.collect::<Vec<_>>();
		Paged {
			next: next.filter(|_| items.len() == count),
			items,
		}
	}
}

impl ContactProvider for ShopifyClient {
	fn lacks(&self, ability: ContactAbility) -> Option<&'static str> {
		match ability {
			ContactAbility::Keyed => Some(
				"a customer is made under no key: of two with one email the \
				 second is refused, and one with none is made twice",
			),
			ContactAbility::ListUpdated | ContactAbility::CustomFields => None,
		}
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			let customers = this
				.graph
				.read::<WireCustomers>(
					documents::LIST_CUSTOMERS,
					value!({ "after": PageInfo::after(page.as_ref()) }),
				)
				.await?
				.customers;
			Paged {
				next: customers.page_info.next(),
				items: this.read_customers(customers.nodes).await?,
			}
			.xok()
		})
	}

	fn get(&self, id: ContactId) -> Reply<Option<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			let answer = this
				.graph
				.read::<WireOneCustomer>(
					documents::GET_CUSTOMER,
					value!({ "id": Gid::write(Self::CUSTOMER, id) }),
				)
				.await?;
			match answer.customer {
				Some(customer) => {
					this.read_customer(customer).await?.xsome().xok()
				}
				None => None.xok(),
			}
		})
	}

	fn find_by_email(&self, email: SmolStr) -> Reply<Vec<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			let sought = email.to_lowercase();
			// no address, which Shopify refuses rather than finds nobody by
			if !sought.contains('@') {
				return Vec::new().xok();
			}
			let found = this
				.graph
				.read::<WireFound<WireCustomer>>(
					documents::FIND_CUSTOMERS,
					Self::by_email(&email),
				)
				.await?
				.each(|customer| &customer.id)
				.into_iter()
				// a search finds an address that is only like it
				.filter(|customer| {
					customer.default_email_address.as_ref().is_some_and(
						|held| held.email_address.to_lowercase() == sought,
					)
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
			let customers = this
				.graph
				.read::<WireCustomers>(
					documents::LIST_UPDATED_CUSTOMERS,
					value!({ "after": PageInfo::after(page.as_ref()) }),
				)
				.await?
				.customers;
			let Paged { items, next } =
				Self::changed_since(Some(since), customers, |customer| {
					customer.updated_at
				});
			Paged {
				items: this.read_customers(items).await?,
				next,
			}
			.xok()
		})
	}

	fn create(&self, details: ContactDetails, _: CallToken) -> Reply<Contact> {
		let this = self.clone();
		Box::pin(async move {
			// 1. what Shopify would refuse, or not say it left out
			Self::check_stored([
				(details.display_name.is_none(), "display name"),
				(details.company_name.is_none(), "company name"),
			])?;
			let is_known = [
				&details.given_name,
				&details.family_name,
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
			// 2. as one new
			let set = |field: Option<SmolStr>| match field {
				Some(text) => FieldUpdate::Set(text),
				None => FieldUpdate::Keep,
			};
			let mut input = Self::write_customer(&ContactUpdate {
				given_name: set(details.given_name),
				family_name: set(details.family_name),
				email: set(details.email),
				phone: set(details.phone),
				..default()
			});
			let fields = this
				.write_fields(
					details.custom_fields.into_iter().collect(),
					Vec::new(),
				)
				.await?;
			input.insert("metafields", fields);
			let answer = this
				.graph
				.write::<WireCustomerCreate>(
					documents::CREATE_CUSTOMER,
					value!({ "input": input }),
					Resend::Once {
						look: "find the customer by its email before adding \
						       it again",
					},
				)
				.await?
				.customer_create;
			this.check_customer(
				documents::CREATE_CUSTOMER,
				answer.user_errors,
			)?;
			match answer.customer {
				Some(customer) => this.read_customer(customer).await,
				None => Err(this.no_customer(documents::CREATE_CUSTOMER)),
			}
		})
	}

	fn update(&self, id: ContactId, update: ContactUpdate) -> Reply<Contact> {
		let this = self.clone();
		Box::pin(async move {
			Self::check_stored([
				(update.display_name == FieldUpdate::Keep, "display name"),
				(update.company_name == FieldUpdate::Keep, "company name"),
			])?;
			let customer = Gid::write(Self::CUSTOMER, &id);
			let mut input = Self::write_customer(&update);
			let is_named = !input.is_empty();
			// 1. the fields set, each as the type it already is
			let mut sets = Vec::new();
			let mut clears = Vec::new();
			for (name, field) in update.custom_fields {
				match field {
					FieldUpdate::Keep => {}
					FieldUpdate::Set(value) => sets.push((name, value)),
					FieldUpdate::Clear => {
						let (namespace, key) = Metafield::split(&name)?;
						clears.push(value!({
							"ownerId": customer.as_str(),
							"namespace": namespace,
							"key": key,
						}));
					}
				}
			}
			if is_named || !sets.is_empty() {
				let held = match sets.is_empty() {
					true => Vec::new(),
					false => this.held_fields(&customer).await?,
				};
				let fields = this.write_fields(sets, held).await?;
				input.insert("id", Value::str(customer.as_str()));
				input.insert("metafields", fields);
				let answer = this
					.graph
					.write::<WireCustomerUpdate>(
						documents::UPDATE_CUSTOMER,
						value!({ "input": input }),
						// each field is said whole, so twice is as once
						Resend::Safe,
					)
					.await?
					.customer_update;
				this.check_customer(
					documents::UPDATE_CUSTOMER,
					answer.user_errors,
				)?;
				if clears.is_empty()
					&& let Some(customer) = answer.customer
				{
					return this.read_customer(customer).await;
				}
			}
			// 2. the fields cleared, which is a call of its own
			if !clears.is_empty() {
				let answer = this
					.graph
					.write::<WireMetafieldsDelete>(
						documents::DELETE_METAFIELDS,
						value!({ "metafields": clears }),
						Resend::Safe,
					)
					.await?
					.metafields_delete;
				this.check_customer(
					documents::DELETE_METAFIELDS,
					answer.user_errors,
				)?;
			}
			ContactProvider::get(&this, id)
				.await?
				.ok_or_else(|| this.no_customer(documents::GET_CUSTOMER))
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn names_a_metafield_by_its_two_parts() {
		Metafield::split("custom.birthday")
			.unwrap()
			.xpect_eq(("custom", "birthday"));
		for name in ["birthday", ".birthday", "custom.", "a.b.c"] {
			Metafield::split(name).xpect_err();
		}
	}

	/// Shopify takes every value as text, a list among them as json.
	#[beet::test]
	fn writes_each_type_as_text() {
		for (value, kind, text) in [
			(Value::str("ada"), "single_line_text_field", "ada"),
			(Value::str("a\nb"), "multi_line_text_field", "a\nb"),
			(Value::Bool(true), "boolean", "true"),
			(Value::Int(3), "number_integer", "3"),
			(value!(["a"]), "json", r#"["a"]"#),
		] {
			Metafield::kind(&value).xpect_eq(kind);
			Metafield::text(kind, &value).xpect_eq(text);
		}
		// text that is to be json is a string of it
		Metafield::text("json", &Value::str("ada")).xpect_eq(r#""ada""#);
	}
}
