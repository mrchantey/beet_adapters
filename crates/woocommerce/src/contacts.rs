//! The [customers](https://developer.woocommerce.com/docs/apis/rest-api/v3/customers)
//! of a [`WooCommerceShop`], each an account at its site, their meta data
//! fields of their own.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::collections::BTreeMap;

#[derive(Deserialize)]
struct WireCustomer {
	id: u64,
	email: SmolStr,
	#[serde(default)]
	first_name: SmolStr,
	#[serde(default)]
	last_name: SmolStr,
	billing: WireBilling,
	date_created_gmt: Option<WireTime>,
	/// Null until they are saved in the shop.
	date_modified_gmt: Option<WireTime>,
	/// Absent for a key whose user is no administrator, by
	/// [`WC_REST_Customers_V2_Controller`](https://woocommerce.github.io/code-reference/classes/WC-REST-Customers-V2-Controller.html).
	meta_data: Option<Vec<WireMeta>>,
}

#[derive(Default, Deserialize)]
struct WireBilling {
	#[serde(default)]
	company: SmolStr,
	#[serde(default)]
	phone: SmolStr,
}

#[derive(Clone, Deserialize)]
struct WireMeta {
	id: u64,
	key: SmolStr,
	#[serde(default)]
	value: Value,
}

/// When a customer last changed, for a feed.
#[derive(Deserialize)]
pub(crate) struct WireChangedCustomer {
	pub id: u64,
	date_created_gmt: Option<WireTime>,
	date_modified_gmt: Option<WireTime>,
}

impl WireChangedCustomer {
	pub const FIELDS: &'static str = "id,date_created_gmt,date_modified_gmt";

	/// The later of its times, zero where it has neither.
	pub fn changed(&self) -> Timestamp {
		self.date_modified_gmt
			.or(self.date_created_gmt)
			.map(|time| time.0)
			.unwrap_or(Timestamp::from_secs(0))
	}
}

impl WireCustomer {
	const FIELDS: &'static str = "id,email,first_name,last_name,billing,\
		date_created_gmt,date_modified_gmt,meta_data";

	fn read(self) -> Result<Contact> {
		let text = |text: SmolStr| (!text.is_empty()).then_some(text);
		Contact {
			id: ContactId::parse(&self.id.to_string())?,
			details: ContactDetails {
				given_name: text(self.first_name),
				family_name: text(self.last_name),
				display_name: None,
				email: text(self.email),
				phone: text(self.billing.phone),
				company_name: text(self.billing.company),
				custom_fields: self
					.meta_data
					.unwrap_or_default()
					.into_iter()
					.filter(|meta| meta.value != Value::Null)
					.map(|meta| (meta.key, meta.value))
					.collect(),
			},
			archived: false,
			updated: self
				.date_modified_gmt
				.or(self.date_created_gmt)
				.map(|time| time.0),
		}
		.xok()
	}
}

/// What a write says of a customer.
#[derive(Default)]
struct CustomerWrite {
	/// What they are called and reached by, an empty text clearing it.
	text: Vec<(&'static str, SmolStr)>,
	billing: Vec<(&'static str, SmolStr)>,
	/// `None` for one cleared.
	fields: Vec<(SmolStr, Option<Value>)>,
}

impl CustomerWrite {
	/// # Errors
	/// Errors for what a shop keeps no place for, or would leave out without
	/// saying so.
	fn new(update: ContactUpdate) -> Result<Self> {
		if update.display_name != FieldUpdate::Keep {
			return Err(Self::unsupported(
				"display name",
				"it is made of the names a customer has and never told",
			));
		}
		if let Some(name) = update
			.custom_fields
			.keys()
			.find(|name| name.starts_with('_'))
		{
			return Err(Self::unsupported(
				format!("custom field `{name}`"),
				"one whose name begins with an underscore is the site's own, \
				 neither told nor written",
			));
		}
		let write = |fields: [(&'static str, FieldUpdate<SmolStr>); 3]| {
			fields
				.into_iter()
				.filter_map(|(name, field)| match field {
					FieldUpdate::Keep => None,
					FieldUpdate::Set(text) => Some((name, text)),
					FieldUpdate::Clear => Some((name, "".into())),
				})
				.collect::<Vec<_>>()
		};
		if update.email == FieldUpdate::Clear {
			return Err(ContactError::Missing {
				field: "email".into(),
			}
			.into());
		}
		Self {
			text: write([
				("email", update.email),
				("first_name", update.given_name),
				("last_name", update.family_name),
			]),
			billing: write([
				("company", update.company_name),
				("phone", update.phone),
				("", FieldUpdate::Keep),
			]),
			fields: update
				.custom_fields
				.into_iter()
				.filter_map(|(name, field)| match field {
					FieldUpdate::Keep => None,
					FieldUpdate::Set(value) => Some((name, Some(value))),
					FieldUpdate::Clear => Some((name, None)),
				})
				.collect(),
		}
		.xok()
	}

	fn unsupported(
		ability: impl Into<SmolStr>,
		tried: &'static str,
	) -> BevyError {
		Unsupported {
			product: WooCommerce::ID,
			ability: ability.into(),
			tried,
		}
		.into()
	}

	fn email(&self) -> Option<&SmolStr> {
		self.text
			.iter()
			.find(|(name, _)| *name == "email")
			.map(|(_, email)| email)
	}

	fn is_empty(&self) -> bool {
		self.text.is_empty()
			&& self.billing.is_empty()
			&& self.fields.is_empty()
	}

	/// The body of the write, each field that is `held` by its own id. One
	/// written as null is removed, by
	/// [`WC_Data::save_meta_data`](https://woocommerce.github.io/code-reference/classes/WC-Data.html).
	fn body(&self, held: &[WireMeta]) -> Json {
		let mut body = serde_json::Map::new();
		for (name, text) in &self.text {
			body.insert(name.to_string(), json!(text));
		}
		if !self.billing.is_empty() {
			let billing = self
				.billing
				.iter()
				.map(|(name, text)| (name.to_string(), json!(text)))
				.collect::<serde_json::Map<_, _>>();
			body.insert("billing".into(), billing.into());
		}
		let mut fields = Vec::new();
		for (name, value) in &self.fields {
			let mut ids = held
				.iter()
				.filter(|meta| meta.key == *name)
				.map(|meta| meta.id);
			match (ids.next(), value) {
				(Some(id), _) => fields
					.push(json!({ "id": id, "key": name, "value": value })),
				(None, Some(_)) => {
					fields.push(json!({ "key": name, "value": value }))
				}
				(None, None) => {}
			}
			// a name may be held twice, of which the last would be read
			fields.extend(
				ids.map(|id| json!({ "id": id, "key": name, "value": null })),
			);
		}
		if !fields.is_empty() {
			body.insert("meta_data".into(), fields.into());
		}
		body.into()
	}

	/// Error where `customer`, as the write answered them, does not hold what
	/// was written.
	fn check(&self, action: &str, customer: &WireCustomer) -> Result {
		let held = customer
			.meta_data
			.iter()
			.flatten()
			.filter(|meta| meta.value != Value::Null)
			.map(|meta| (&meta.key, ()))
			.collect::<BTreeMap<_, _>>();
		match self
			.fields
			.iter()
			.find(|(name, value)| held.contains_key(name) != value.is_some())
		{
			None => OK,
			Some((name, _)) => Err(WooCommerceShop::failure(
				action,
				ApiFailureKind::Invalid,
				format!(
					"the shop left the custom field `{name}` as it was, and \
					 wrote the rest"
				),
			)),
		}
	}
}

impl WooCommerceShop {
	async fn customer(&self, id: u64) -> Result<Option<WireCustomer>> {
		let request = Request::get(format!("customers/{id}"))
			.with_param("_fields", WireCustomer::FIELDS);
		self.find("get customer", request).await
	}

	/// Error for a key that is not told of custom fields, which a shop would
	/// write all the same, or leave out, and say nothing of.
	fn check_sees_fields(customer: Option<&WireCustomer>) -> Result {
		match customer.is_some_and(|customer| customer.meta_data.is_some()) {
			true => OK,
			false => Err(Self::failure(
				"write customer",
				ApiFailureKind::Forbidden,
				"nothing was sent: a shop shows custom fields to the key of an \
				 administrator alone",
			)),
		}
	}

	/// The answer of a write, an address somebody has told as that.
	fn written(answer: Result<ApiResponse>) -> Result<WireCustomer> {
		match answer {
			Err(err)
				if Self::refusal(&err)
					.is_some_and(WooCommerceReader::is_taken) =>
			{
				Err(ContactError::Taken {
					field: "email".into(),
				}
				.into())
			}
			answer => answer?.json(),
		}
	}
}

impl ContactProvider for WooCommerceShop {
	fn lacks(&self, ability: ContactAbility) -> Option<&'static str> {
		match ability {
			ContactAbility::ListUpdated => Some(
				"customers are listed by id, name or the day they registered, \
				 and never by when they changed",
			),
			ContactAbility::Keyed => Some(
				"a customer is made under no key: a second of one address is \
				 refused",
			),
			ContactAbility::CustomFields => None,
		}
	}

	/// Those of the role `customer`, so nobody who works at the shop, and none
	/// who bought as a guest.
	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			let page = Self::read_page(page.as_ref())?;
			let request = Request::get("customers")
				.with_param("_fields", WireCustomer::FIELDS);
			let (customers, next) = this
				.by_number::<WireCustomer>("list customers", request, page)
				.await?;
			Paged {
				items: customers
					.into_iter()
					.map(WireCustomer::read)
					.collect::<Result<_>>()?,
				next: next.map(Self::write_page),
			}
			.xok()
		})
	}

	fn get(&self, id: ContactId) -> Reply<Option<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			match WireId::read(id.as_str()) {
				Some(id) => {
					this.customer(id).await?.map(WireCustomer::read).transpose()
				}
				None => None.xok(),
			}
		})
	}

	/// Of any role, since the site has one account for an address.
	fn find_by_email(&self, email: SmolStr) -> Reply<Vec<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			// no address, which is refused rather than found to be nobody's
			if !email.contains('@') {
				return Vec::new().xok();
			}
			let request = Request::get("customers")
				.with_param("_fields", WireCustomer::FIELDS)
				.with_param("email", &email)
				.with_param("role", "all");
			let (customers, _) = this
				.by_number::<WireCustomer>("find customer", request, 1)
				.await?;
			customers
				.into_iter()
				.filter(|customer| {
					customer.email.to_lowercase() == email.to_lowercase()
				})
				.map(WireCustomer::read)
				.collect()
		})
	}

	fn create(&self, details: ContactDetails, _: CallToken) -> Reply<Contact> {
		let this = self.clone();
		Box::pin(async move {
			// 1. what it would refuse, or leave out
			let set = |field: Option<SmolStr>| match field {
				Some(text) => FieldUpdate::Set(text),
				None => FieldUpdate::Keep,
			};
			let write = CustomerWrite::new(ContactUpdate {
				given_name: set(details.given_name),
				family_name: set(details.family_name),
				display_name: set(details.display_name),
				email: set(details.email),
				phone: set(details.phone),
				company_name: set(details.company_name),
				custom_fields: details
					.custom_fields
					.into_iter()
					.map(|(name, value)| (name, FieldUpdate::Set(value)))
					.collect(),
			})?;
			if write.email().is_none_or(|email| email.trim().is_empty()) {
				return Err(ContactError::Missing {
					field: "email".into(),
				}
				.into());
			}
			if !write.fields.is_empty() {
				// the key's own user is one there is
				let request = Request::get("customers")
					.with_param("_fields", WireCustomer::FIELDS)
					.with_param("role", "all");
				let (customers, _) = this
					.by_number::<WireCustomer>("read customers", request, 1)
					.await?;
				Self::check_sees_fields(customers.first())?;
			}
			// 2. as one new, which may mail them
			let action = "create customer";
			let request =
				Request::post("customers").with_json_body(&write.body(&[]))?;
			let answer = this
				.api
				.send(action, request, Resend::Once {
					look: "find the customer by its email before adding it \
					       again",
				})
				.await;
			let customer = Self::written(answer)?;
			write.check(action, &customer)?;
			customer.read()
		})
	}

	fn update(&self, id: ContactId, update: ContactUpdate) -> Reply<Contact> {
		/// Longer than any one call is asked again for.
		const REPEATABLE: Duration = Duration::from_secs(60 * 60);
		let this = self.clone();
		Box::pin(async move {
			let action = "update customer";
			let mut write = CustomerWrite::new(update)?;
			let id = WireId::read(id.as_str()).unwrap_or_default();
			let held = this.customer(id).await?.ok_or_else(|| {
				Self::failure(
					action,
					ApiFailureKind::NotFound,
					"there is no such customer",
				)
			})?;
			// 1. an address in another case is their own, which it would say
			// somebody has
			write.text.retain(|(name, text)| {
				*name != "email"
					|| text.to_lowercase() != held.email.to_lowercase()
			});
			if !write.fields.is_empty() {
				Self::check_sees_fields(Some(&held))?;
			}
			if write.is_empty() {
				return held.read();
			}
			// 2. each field is said whole, so twice is as once, but whether it
			// was done is told by the answer alone
			let fields = held.meta_data.unwrap_or_default();
			let request = Request::put(format!("customers/{id}"))
				.with_json_body(&write.body(&fields))?;
			let answer = this
				.api
				.send(action, request, Resend::Keyed {
					until: Timestamp::now() + REPEATABLE,
				})
				.await;
			let customer = Self::written(answer)?;
			write.check(action, &customer)?;
			customer.read()
		})
	}
}

impl WooCommerceShop {
	/// The number of a page, the first where none is said.
	pub(crate) fn read_page(page: Option<&PageCursor>) -> Result<u32> {
		let Some(page) = page else {
			return 1.xok();
		};
		page.as_str()
			.parse()
			.map_err(|_| bevyhow!("`{}` is no page of a shop's", page.as_str()))
	}

	pub(crate) fn write_page(page: u32) -> PageCursor {
		PageCursor::new(page.to_string())
	}
}
