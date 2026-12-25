//! [`GoogleContactsFeed`], what changes among the contacts.
use super::api::*;
use super::person::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The contacts added, changed and deleted, by a
/// [sync token](https://developers.google.com/people/api/rest/v1/people.connections/list).
#[derive(Clone)]
pub(super) struct GoogleContactsFeed {
	pub api: GoogleContactsApi,
	pub scope: FeedScope,
}

impl GoogleContactsFeed {
	pub const RESOURCE: &'static str = "contacts";
	/// The most a page may hold.
	const PAGE: &'static str = "1000";

	/// One page of everything, asked alike for each.
	fn listing() -> Request {
		GoogleContactsApi::asking(
			Request::get("v1/people/me/connections"),
			"metadata",
		)
		.with_param("pageSize", Self::PAGE)
	}

	/// The page of `request` that `page` names.
	async fn page(
		&self,
		mut request: Request,
		page: Option<&str>,
	) -> Result<PeoplePage> {
		if let Some(page) = page {
			request = request.with_param("pageToken", page);
		}
		self.api
			.reads
			.send(GoogleContactsApi::SYNC, request, Resend::Safe)
			.await?
			.json::<PeoplePage>()
	}

	/// Every page, and the token of what comes after the last.
	async fn pages(
		&self,
		since: Option<&str>,
	) -> Result<(Vec<Person>, ChangeCursor)> {
		let mut people = Vec::new();
		let mut page = None::<PageCursor>;
		loop {
			let mut request =
				Self::listing().with_param("requestSyncToken", "true");
			if let Some(since) = since {
				request = request.with_param("syncToken", since);
			}
			let found = self
				.page(request, page.as_ref().map(PageCursor::as_str))
				.await?;
			let next = found.next();
			people.extend(found.connections.into_iter().map(Person::new));
			match (next, found.next_sync_token) {
				(Some(next), _) => page = Some(next),
				(None, Some(token)) => {
					return (people, ChangeCursor::new(token)).xok();
				}
				(None, None) => bevybail!(
					"the last page of the contacts says nothing to read on from"
				),
			}
		}
	}

	/// What happened to one person, and to each id it had before.
	fn changes(person: Person) -> Vec<Change> {
		let resource = Self::RESOURCE;
		let id = match person.id() {
			Ok(id) => id,
			Err(err) => {
				return vec![Change::unread(
					resource,
					"contact",
					err.to_string(),
				)];
			}
		};
		let version = person.version();
		let removed = |item: SmolStr, about: &str| Change {
			id: format!("{item}@{about}/removed").into(),
			resource: resource.into(),
			event: ChangeEvent::Removed { item },
			body: None,
		};
		let mut changes = person
			.former_ids()
			.into_iter()
			.map(|former| removed(former, id.as_str()))
			.collect::<Vec<_>>();
		if person.is_deleted() {
			changes.push(removed(id.as_str().into(), &version));
		} else if person.is_contact() {
			changes.push(Change::changed(resource, id.as_str(), version));
		}
		changes
	}
}

impl ProductProvider for GoogleContactsFeed {
	fn id(&self) -> &'static str { "google_contacts" }
	fn describe(&self) -> String { "google contacts' changes".into() }
}

impl ChangeFeedProvider for GoogleContactsFeed {
	fn lacks(&self, ability: ChangeAbility) -> Option<&'static str> {
		match ability {
			ChangeAbility::Acknowledges => Some("a cursor is all it keeps"),
			ChangeAbility::Waits => Some("no push is documented"),
			ChangeAbility::PollsBesideHook => Some("it has no hook"),
			ChangeAbility::Removals | ChangeAbility::Lists => None,
		}
	}
	fn resource(&self) -> SmolStr { Self::RESOURCE.into() }
	fn scope(&self) -> Reply<SmolStr> { self.scope.get() }
	/// A write itself taking "several minutes" to show.
	fn interval(&self) -> Duration { Duration::from_secs(5 * 60) }

	/// Google has no word for now, so every contact is passed over to reach it.
	fn start(&self) -> Reply<ChangeCursor> {
		let this = self.clone();
		Box::pin(async move { this.pages(None).await?.1.xok() })
	}

	fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
		let this = self.clone();
		Box::pin(async move {
			match this.pages(Some(cursor.as_str())).await {
				Ok((people, cursor)) => ChangePoll::last(
					people.into_iter().flat_map(Self::changes).collect(),
					cursor,
				)
				.xok(),
				Err(err)
					if GoogleContactsApi::is(
						&err,
						ApiFailureKind::CursorExpired,
					) =>
				{
					ChangePoll::Expired.xok()
				}
				Err(err) => Err(err),
			}
		})
	}

	/// Asking for no token, since the first page of a full sync has a quota of
	/// its own.
	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<SmolStr>> {
		let this = self.clone();
		Box::pin(async move {
			let page = page.as_ref().map(PageCursor::as_str);
			let found = this.page(Self::listing(), page).await?;
			Paged {
				next: found.next(),
				items: found
					.connections
					.into_iter()
					.map(Person::new)
					.filter(Person::is_contact)
					.map(|person| {
						person.id()?.as_str().xmap(SmolStr::from).xok()
					})
					.collect::<Result<_>>()?,
			}
			.xok()
		})
	}
}
