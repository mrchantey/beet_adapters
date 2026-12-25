//! [`GoogleContactsApi`], the requests more than one part of the adapter makes.
use super::person::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

/// One person's contacts, by the
/// [People api](https://developers.google.com/people/api/rest).
#[derive(Clone)]
pub(super) struct GoogleContactsApi {
	pub reads: ApiClient,
	/// Which go one at a time.
	pub writes: ApiClient,
}

/// What `people:batchGet` answers.
#[derive(Deserialize)]
struct PeopleBatch {
	#[serde(default)]
	responses: Vec<PersonResponse>,
}

#[derive(Deserialize)]
struct PersonResponse {
	person: Option<Json>,
}

/// A page of `people/me/connections`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PeoplePage {
	#[serde(default)]
	pub connections: Vec<Json>,
	next_page_token: Option<SmolStr>,
	/// On the last page alone, where one was asked for.
	pub next_sync_token: Option<SmolStr>,
}

impl PeoplePage {
	pub fn next(&self) -> Option<PageCursor> {
		self.next_page_token
			.clone()
			.filter(|token| !token.is_empty())
			.map(PageCursor::new)
	}
}

impl GoogleContactsApi {
	pub const BASE: &'static str = "https://people.googleapis.com/";
	pub const SYNC: &'static str = "sync contacts";
	pub const UPDATE: &'static str = "update contact";
	/// What a contact is read by.
	const FIELDS: &'static str =
		"metadata,names,emailAddresses,phoneNumbers,organizations,userDefined";

	/// The path of a contact, or of a method on it as `verb`.
	pub fn contact(id: &str, verb: &str) -> Url {
		Url::coerce("v1/people").push(format!("{id}{verb}"))
	}

	/// `request` asking for `fields` of the contact alone, none of what a
	/// profile adds to it.
	pub fn asking(request: Request, fields: &str) -> Request {
		request
			.with_param("personFields", fields)
			.with_param("sources", "READ_SOURCE_TYPE_CONTACT")
	}

	/// As [`asking`](Self::asking), for all that is read of one.
	pub fn asking_all(request: Request) -> Request {
		Self::asking(request, Self::FIELDS)
	}

	/// One page of the contacts in the order Google calls `sort`.
	pub async fn page(
		&self,
		action: &'static str,
		sort: &str,
		size: usize,
		page: Option<&PageCursor>,
	) -> Result<PeoplePage> {
		let mut request =
			Self::asking_all(Request::get("v1/people/me/connections"))
				.with_param("sortOrder", sort)
				.with_param("pageSize", &size.to_string());
		if let Some(page) = page {
			request = request.with_param("pageToken", page.as_str());
		}
		self.reads
			.send(action, request, Resend::Safe)
			.await?
			.json::<PeoplePage>()
	}

	/// The contact of this id, `None` where there is none or it is a profile's.
	pub async fn find(
		&self,
		action: &'static str,
		id: &ContactId,
	) -> Result<Option<Person>> {
		let request =
			Self::asking_all(Request::get(Self::contact(id.as_str(), "")));
		match self.reads.send(action, request, Resend::Safe).await {
			Ok(found) => Person::new(found.json::<Json>()?)
				.xsome()
				.filter(Person::is_contact)
				.xok(),
			Err(err) if Self::is(&err, ApiFailureKind::NotFound) => None.xok(),
			Err(err) => Err(err),
		}
	}

	/// The contact of this id with every address and number, which this method
	/// alone is said to give past [`Person::LISTED`].
	///
	/// # Errors
	/// Errors where Google answers no person for it.
	pub async fn whole(
		&self,
		action: &'static str,
		id: &ContactId,
	) -> Result<Person> {
		let request = Self::asking_all(Request::get("v1/people:batchGet"))
			.with_param("resourceNames", &format!("people/{id}"));
		self.reads
			.send(action, request, Resend::Safe)
			.await?
			.json::<PeopleBatch>()?
			.responses
			.into_iter()
			.find_map(|response| response.person)
			.map(Person::new)
			.ok_or_else(|| {
				bevyhow!("Google answered nothing of contact `{id}`")
			})
	}

	pub fn is(err: &BevyError, kind: ApiFailureKind) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.kind == kind)
	}
}
