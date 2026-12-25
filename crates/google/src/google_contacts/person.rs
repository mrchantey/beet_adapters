//! [`Person`], a contact as Google keeps it.
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// A [person](https://developers.google.com/people/api/rest/v1/people), kept as
/// it was answered, since an update replaces each field it names whole and
/// takes back whatever of it is not to be lost.
#[derive(Debug, Clone)]
pub(super) struct Person(Json);

impl Person {
	pub const NAMES: &'static str = "names";
	pub const EMAILS: &'static str = "emailAddresses";
	pub const PHONES: &'static str = "phoneNumbers";
	pub const COMPANIES: &'static str = "organizations";
	pub const CUSTOM: &'static str = "userDefined";
	/// The most addresses, or numbers, of one contact a listing holds.
	pub const LISTED: usize = 100;

	pub fn new(person: Json) -> Self { Self(person) }

	/// Whether it is one the user keeps, and no profile alone.
	pub fn is_contact(&self) -> bool { self.source().is_some() }

	/// What the contact is, as its metadata has it.
	fn source(&self) -> Option<&Json> {
		self.0["metadata"]["sources"]
			.as_array()?
			.iter()
			.find(|source| source["type"] == "CONTACT")
	}

	/// # Errors
	/// Errors where it has no name to read it again by.
	pub fn id(&self) -> Result<ContactId> {
		Self::id_of(&self.0["resourceName"])
			.ok_or_else(|| bevyhow!("a contact of Google's has no id"))?
			.xmap(ContactId::parse)
	}

	/// The id in a `people/{id}`.
	fn id_of(name: &Json) -> Option<&str> {
		name.as_str()?
			.strip_prefix("people/")
			.filter(|id| !id.is_empty())
	}

	pub fn updated(&self) -> Option<Timestamp> {
		self.source()?["updateTime"]
			.as_str()
			.and_then(Timestamp::parse_iso8601)
	}

	/// What tells this state of it from the last.
	pub fn version(&self) -> SmolStr {
		self.source()
			.and_then(|source| {
				source["updateTime"]
					.as_str()
					.or_else(|| source["etag"].as_str())
			})
			.or_else(|| self.0["etag"].as_str())
			.unwrap_or_default()
			.into()
	}

	pub fn is_deleted(&self) -> bool { self.0["metadata"]["deleted"] == true }

	/// Ids it had and has no more, one changing as it is tied to a profile.
	pub fn former_ids(&self) -> Vec<SmolStr> {
		let current = Self::id_of(&self.0["resourceName"]);
		self.0["metadata"]["previousResourceNames"]
			.as_array()
			.into_iter()
			.flatten()
			.filter_map(Self::id_of)
			.filter(|id| Some(*id) != current)
			.map(SmolStr::from)
			.collect()
	}

	fn items(&self, field: &str) -> Vec<Json> {
		self.0[field].as_array().cloned().unwrap_or_default()
	}

	/// Which of `items` Google shows first: the primary, their order being no
	/// guarantee.
	fn first(items: &[Json]) -> Option<usize> {
		["primary", "sourcePrimary"]
			.into_iter()
			.find_map(|mark| {
				items.iter().position(|item| item["metadata"][mark] == true)
			})
			.or((!items.is_empty()).then_some(0))
	}

	/// The text at `key` of the first of a field, `None` for one that is blank.
	fn text(&self, field: &str, key: &str) -> Option<SmolStr> {
		let items = self.0[field].as_array()?;
		items[Self::first(items)?][key]
			.as_str()
			.filter(|text| !text.trim().is_empty())
			.map(SmolStr::from)
	}

	fn whole_name(&self) -> Option<SmolStr> {
		self.text(Self::NAMES, "displayName")
			.or_else(|| self.text(Self::NAMES, "unstructuredName"))
	}

	/// The whole name is given only where there are no parts to read it from,
	/// since Google makes one of them.
	pub fn read(&self) -> Result<Contact> {
		let given_name = self.text(Self::NAMES, "givenName");
		let family_name = self.text(Self::NAMES, "familyName");
		let display_name = match (&given_name, &family_name) {
			(None, None) => self.whole_name(),
			_ => None,
		};
		let mut custom_fields = std::collections::BTreeMap::new();
		for item in self.items(Self::CUSTOM) {
			let text = |key: &str| item[key].as_str().map(SmolStr::from);
			if let (Some(key), Some(value)) = (text("key"), text("value")) {
				// the first of a key that comes twice
				custom_fields.entry(key).or_insert(Value::Str(value));
			}
		}
		Contact {
			id: self.id()?,
			details: ContactDetails {
				given_name,
				family_name,
				display_name,
				email: self.text(Self::EMAILS, "value"),
				phone: self.text(Self::PHONES, "value"),
				company_name: self.text(Self::COMPANIES, "name"),
				custom_fields,
			},
			archived: false,
			updated: self.updated(),
		}
		.xok()
	}

	/// Whether some of its addresses or numbers may have been left out.
	pub fn is_cut_short(&self) -> bool {
		[Self::EMAILS, Self::PHONES]
			.iter()
			.any(|field| self.items(field).len() >= Self::LISTED)
	}

	/// Whether any of its addresses is `email`, in either case.
	pub fn has_email(&self, email: &str) -> bool {
		self.items(Self::EMAILS).iter().any(|item| {
			item["value"].as_str().is_some_and(|held| {
				held.trim().to_lowercase() == email.trim().to_lowercase()
			})
		})
	}

	/// What to send for `update`, or `None` where it changes nothing: a person
	/// of the fields it changes, and their names.
	///
	/// Each is sent whole with what else it held, ie another address, a middle
	/// name or a job's title.
	pub fn change(
		&self,
		update: ContactUpdate,
	) -> Result<Option<(Json, String)>> {
		let mut fields = Vec::new();
		// 1. the one name
		if update.given_name != FieldUpdate::Keep
			|| update.family_name != FieldUpdate::Keep
		{
			let mut names = self.items(Self::NAMES);
			let has_parts = ["givenName", "familyName"]
				.iter()
				.any(|part| self.text(Self::NAMES, part).is_some());
			Self::put(&mut names, "givenName", update.given_name);
			Self::put(&mut names, "familyName", update.family_name);
			if has_parts && let Some(name) = names.first_mut() {
				// or it would say the old one beside its new parts
				Self::take(name, "unstructuredName");
			}
			fields.push((Self::NAMES, names));
		}
		// 2. the first of each list, the rest kept
		for (field, key, value) in [
			(Self::EMAILS, "value", update.email),
			(Self::PHONES, "value", update.phone),
			(Self::COMPANIES, "name", update.company_name),
		] {
			if value != FieldUpdate::Keep {
				let mut items = self.items(field);
				Self::put(&mut items, key, value);
				fields.push((field, items));
			}
		}
		// 3. the user's own
		if update
			.custom_fields
			.values()
			.any(|value| *value != FieldUpdate::Keep)
		{
			let mut items = self.items(Self::CUSTOM);
			for (key, value) in update.custom_fields {
				Self::put_custom(&mut items, key, value)?;
			}
			fields.push((Self::CUSTOM, items));
		}
		// a field left as it was is not written
		fields.retain(|(field, items)| *items != self.items(field));
		if fields.is_empty() {
			return None.xok();
		}
		// 4. against what it was read as
		let mask = fields
			.iter()
			.map(|(field, _)| *field)
			.collect::<Vec<_>>()
			.join(",");
		let mut person = json!({});
		for (field, items) in fields {
			person[field] = items.into();
		}
		for key in ["resourceName", "etag"] {
			if !self.0[key].is_null() {
				person[key] = self.0[key].clone();
			}
		}
		if let Some(source) = self.source() {
			person["metadata"] = json!({ "sources": [source] });
		}
		Some((person, mask)).xok()
	}

	/// Set or clear the text at `key` of the first of `items`, a blank one
	/// being none. An item that lost its last word is taken out.
	fn put(items: &mut Vec<Json>, key: &str, value: FieldUpdate<SmolStr>) {
		let text = match value {
			FieldUpdate::Keep => return,
			FieldUpdate::Set(text) if !text.trim().is_empty() => Some(text),
			FieldUpdate::Set(_) | FieldUpdate::Clear => None,
		};
		match (text, Self::first(items)) {
			(Some(text), Some(first)) => items[first][key] = json!(text),
			(Some(text), None) => items.push(json!({ key: text })),
			(None, Some(first)) => {
				let had = Self::take(&mut items[first], key);
				if had && Self::is_spent(&items[first]) {
					items.remove(first);
				}
			}
			(None, None) => {}
		}
	}

	/// Whether nothing is left of an item but what says how to show it.
	fn is_spent(item: &Json) -> bool {
		const ABOUT: [&str; 8] = [
			"metadata",
			"type",
			"formattedType",
			"canonicalForm",
			"displayName",
			"displayNameLastFirst",
			"unstructuredName",
			"current",
		];
		item.as_object().is_none_or(|item| {
			item.keys().all(|key| ABOUT.contains(&key.as_str()))
		})
	}

	/// Take `key` out, if it was there.
	fn take(item: &mut Json, key: &str) -> bool {
		item.as_object_mut()
			.is_some_and(|item| item.remove(key).is_some())
	}

	/// # Errors
	/// Errors for a value that is no text, which is all one may be.
	fn put_custom(
		items: &mut Vec<Json>,
		key: SmolStr,
		value: FieldUpdate<Value>,
	) -> Result {
		let held = items.iter().position(|item| item["key"] == key.as_str());
		match (value, held) {
			(FieldUpdate::Keep, _) | (FieldUpdate::Clear, None) => {}
			(FieldUpdate::Clear, Some(held)) => {
				items.remove(held);
			}
			(FieldUpdate::Set(Value::Str(text)), held)
				if !text.trim().is_empty() && !key.trim().is_empty() =>
			{
				match held {
					Some(held) => items[held]["value"] = json!(text),
					None => items.push(json!({ "key": key, "value": text })),
				}
			}
			(FieldUpdate::Set(_), _) => bevybail!(
				"the custom field `{key}` needs a name and a text, which is \
				 all Google Contacts holds"
			),
		}
		OK
	}
}
