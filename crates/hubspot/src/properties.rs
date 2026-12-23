//! [`CustomProperties`], what an account keeps of a contact beside what every
//! account does.
use crate::client::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::PoisonError;

/// The type of each of an account's own contact properties, by name.
///
/// HubSpot sends every value as text and only those asked for by name, so both
/// come from the
/// [definitions](https://developers.hubspot.com/docs/api-reference/latest/crm/properties/guide).
#[derive(Debug, Default)]
pub(crate) struct CustomProperties(BTreeMap<SmolStr, SmolStr>);

impl CustomProperties {
	/// Those the contract has a field for.
	pub const NAMED: [&'static str; 5] =
		["email", "firstname", "lastname", "phone", "company"];

	pub fn new(properties: Vec<WireProperty>) -> Self {
		properties
			.into_iter()
			.filter(|property| !property.hubspot_defined)
			.map(|property| (property.name, property.kind))
			.collect::<BTreeMap<_, _>>()
			.xmap(Self)
	}

	/// Every property to ask for.
	pub fn names(&self) -> Vec<&str> {
		Self::NAMED
			.into_iter()
			.chain(self.0.keys().map(SmolStr::as_str))
			.collect()
	}

	/// The value of a property of the account's own, by its type, `None` for
	/// any other. Text that is not of its type stays text.
	fn read(&self, name: &str, text: SmolStr) -> Option<Value> {
		match self.0.get(name)?.as_str() {
			"bool" => match text.as_str() {
				"true" => Value::Bool(true),
				"false" => Value::Bool(false),
				_ => Value::Str(text),
			},
			"number" => Value::parse_json(&text)
				.ok()
				.filter(|value| {
					matches!(
						value,
						Value::Int(_) | Value::Uint(_) | Value::Float(_)
					)
				})
				.unwrap_or(Value::Str(text)),
			_ => Value::Str(text),
		}
		.xsome()
	}

	/// `contact` in the contract's words, whatever is empty left out.
	pub fn contact(&self, contact: WireContact) -> Result<Contact> {
		let mut held = contact
			.properties
			.into_iter()
			.filter_map(|(name, text)| Some((name, text?)))
			.filter(|(_, text)| !text.is_empty())
			.collect::<BTreeMap<_, _>>();
		Contact {
			id: ContactId::parse(&contact.id)?,
			archived: contact.archived,
			updated: contact.updated_at,
			details: ContactDetails {
				given_name: held.remove("firstname"),
				family_name: held.remove("lastname"),
				display_name: None,
				email: held.remove("email"),
				phone: held.remove("phone"),
				company_name: held.remove("company"),
				custom_fields: held
					.into_iter()
					.filter_map(|(name, text)| {
						let value = self.read(&name, text)?;
						Some((name, value))
					})
					.collect(),
			},
		}
		.xok()
	}

	/// The properties writing what `update` changes, an emptied one as an
	/// [empty string](https://developers.hubspot.com/docs/api-reference/latest/crm/properties/guide#clear-a-property-value).
	///
	/// # Errors
	/// Errors for what a contact has no property for, and for what is no single
	/// value.
	pub fn write(&self, action: &str, update: ContactUpdate) -> Result<Json> {
		if update.display_name != FieldUpdate::Keep {
			return Err(Unsupported {
				product: crate::prelude::HubSpot::ID,
				ability: "display name".into(),
				tried: "a contact has a first and a last name",
			}
			.into());
		}
		let mut properties = serde_json::Map::new();
		// 1. those every account has
		for (name, value) in Self::NAMED.into_iter().zip([
			update.email,
			update.given_name,
			update.family_name,
			update.phone,
			update.company_name,
		]) {
			let text = match value {
				FieldUpdate::Keep => continue,
				FieldUpdate::Set(text) => text.trim().to_string(),
				FieldUpdate::Clear => String::new(),
			};
			properties.insert(name.into(), text.into());
		}
		// 2. its own
		for (name, value) in update.custom_fields {
			if !self.0.contains_key(&name) {
				let message = format!(
					"the account has no contact property `{name}` of its own"
				);
				return Err(HubSpotClient::invalid(
					action,
					Some(name),
					message,
				));
			}
			let text = match value {
				FieldUpdate::Keep => continue,
				FieldUpdate::Clear | FieldUpdate::Set(Value::Null) => {
					String::new()
				}
				FieldUpdate::Set(
					value @ (Value::Bytes(_) | Value::Map(_) | Value::List(_)),
				) => {
					let message = format!(
						"`{name}` holds one value, several options being \
						 written `one;two`, and not a {}",
						value.kind()
					);
					return Err(HubSpotClient::invalid(
						action,
						Some(name),
						message,
					));
				}
				FieldUpdate::Set(value) => value.to_string(),
			};
			properties.insert(name.to_string(), text.into());
		}
		Json::Object(properties).xok()
	}
}

impl HubSpotClient {
	/// How long the account's properties are read by as they were.
	const HOLD: Duration = Duration::from_secs(5 * 60);

	/// The account's own properties, as they are or lately were.
	pub async fn custom(&self) -> Result<Arc<CustomProperties>> {
		let held = self
			.held
			.lock()
			.unwrap_or_else(PoisonError::into_inner)
			.clone()
			.filter(|(read, _)| *read + Self::HOLD > Timestamp::now());
		match held {
			Some((_, custom)) => custom.xok(),
			None => self.read_custom().await,
		}
	}

	/// Those that know every property `update` names, where there are any.
	pub async fn custom_for(
		&self,
		update: &ContactUpdate,
	) -> Result<Arc<CustomProperties>> {
		let custom = self.custom().await?;
		match update
			.custom_fields
			.keys()
			.all(|name| custom.0.contains_key(name))
		{
			true => custom.xok(),
			// one may have been made since
			false => self.read_custom().await,
		}
	}

	async fn read_custom(&self) -> Result<Arc<CustomProperties>> {
		let url = Self::path("crm/properties", &["contacts"])?;
		let custom = self
			.api
			.send("read properties", Request::get(url), Resend::Safe)
			.await?
			.json::<WirePage<WireProperty>>()?
			.results
			.xmap(CustomProperties::new)
			.xmap(Arc::new);
		*self.held.lock().unwrap_or_else(PoisonError::into_inner) =
			Some((Timestamp::now(), custom.clone()));
		custom.xok()
	}
}
