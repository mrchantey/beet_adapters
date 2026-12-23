//! [`GoogleCalendarFeed`], what changes in one calendar.
use super::api::*;
use super::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

/// The events that change in one calendar, a series being one and an occurrence
/// that differs from it another
/// ([Synchronize](https://developers.google.com/workspace/calendar/api/guides/sync)).
#[derive(Clone)]
pub(super) struct GoogleCalendarFeed {
	pub api: GoogleCalendarApi,
	pub calendar: CalendarId,
	pub scope: FeedScope,
}

/// What a sync gives of an event.
#[derive(Deserialize)]
struct SyncedEvent {
	id: SmolStr,
	status: Option<SmolStr>,
	/// None for one that was deleted, of which its id alone is promised.
	updated: Option<SmolStr>,
	etag: Option<SmolStr>,
}

impl SyncedEvent {
	fn is_canceled(&self) -> bool {
		self.status.as_deref() == Some("cancelled")
	}
}

impl GoogleCalendarFeed {
	pub const RESOURCE: &'static str = "calendar-events";
	/// The most a page may hold.
	const PAGE: &'static str = "2500";
	/// What each request asks for, a sync token holding only where every one is
	/// asked alike.
	const FIELDS: &'static str =
		"nextPageToken,nextSyncToken,items(id,status,updated,etag)";

	/// One page of what changed since `since`, or of everything.
	async fn page(
		&self,
		since: Option<&str>,
		page: Option<&str>,
	) -> Result<GooglePage<Json>> {
		let path = GoogleCalendarApi::events(self.calendar.as_str());
		let mut request = Request::get(path)
			.with_param("maxResults", Self::PAGE)
			.with_param("fields", Self::FIELDS);
		if let Some(since) = since {
			request = request.with_param("syncToken", since);
		}
		if let Some(page) = page {
			request = request.with_param("pageToken", page);
		}
		self.api.send("sync events", request, Resend::Safe).await
	}

	/// Every page, and the token of what comes after the last.
	async fn pages(
		&self,
		since: Option<&str>,
	) -> Result<(Vec<Json>, ChangeCursor)> {
		let mut items = Vec::new();
		let mut page = None::<SmolStr>;
		loop {
			let found = self.page(since, page.as_deref()).await?;
			items.extend(found.items);
			match (found.next_page_token, found.next_sync_token) {
				(Some(next), _) => page = Some(next),
				(None, Some(token)) => {
					return (items, ChangeCursor::new(token)).xok();
				}
				(None, None) => bevybail!(
					"the last page of the calendar `{}` says nothing to read \
					 on from",
					self.calendar
				),
			}
		}
	}

	/// What reading an event of this calendar takes.
	fn item(&self, event: &str) -> SmolStr {
		format!("{}:{event}", self.calendar).into()
	}

	fn change(&self, event: Json) -> Change {
		let id = event.get("id").and_then(Json::as_str).unwrap_or("event");
		let item = self.item(id);
		let event = match serde_json::from_value::<SyncedEvent>(event) {
			Ok(event) => event,
			Err(err) => {
				return Change::unread(
					Self::RESOURCE,
					item,
					format!("a {:?} error in an event", err.classify()),
				);
			}
		};
		let is_canceled = event.is_canceled();
		let version = event.updated.or(event.etag).unwrap_or_default();
		match is_canceled {
			true => Change {
				id: format!("{item}@{version}/removed").into(),
				resource: Self::RESOURCE.into(),
				event: ChangeEvent::Removed { item },
				body: None,
			},
			false => Change::changed(Self::RESOURCE, item, version),
		}
	}
}

impl ProductProvider for GoogleCalendarFeed {
	fn id(&self) -> &'static str { "google_calendar" }
	fn describe(&self) -> String {
		format!("google calendar events in {}", self.calendar)
	}
}

impl ChangeFeedProvider for GoogleCalendarFeed {
	fn lacks(&self, ability: ChangeAbility) -> Option<&'static str> {
		match ability {
			ChangeAbility::Acknowledges => Some("a cursor is all it keeps"),
			ChangeAbility::Waits => {
				Some("it pushes to a public address, as its hook has it")
			}
			ChangeAbility::Removals
			| ChangeAbility::Lists
			| ChangeAbility::PollsBesideHook => None,
		}
	}
	fn resource(&self) -> SmolStr { Self::RESOURCE.into() }
	fn scope(&self) -> Reply<SmolStr> { self.scope.get() }
	fn interval(&self) -> Duration { Duration::from_secs(5 * 60) }

	/// Google has no word for now, so every event is passed over to reach it.
	fn start(&self) -> Reply<ChangeCursor> {
		let this = self.clone();
		Box::pin(async move { this.pages(None).await?.1.xok() })
	}

	/// All its pages at once, a token holding for those before the last too.
	fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
		let this = self.clone();
		Box::pin(async move {
			match this.pages(Some(cursor.as_str())).await {
				Ok((events, cursor)) => ChangePoll::last(
					events
						.into_iter()
						.map(|event| this.change(event))
						.collect(),
					cursor,
				)
				.xok(),
				Err(err)
					if GoogleCalendarApi::is(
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

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<SmolStr>> {
		let this = self.clone();
		Box::pin(async move {
			let page = page.as_ref().map(PageCursor::as_str);
			let found = this.page(None, page).await?;
			let items = found
				.items
				.into_iter()
				.map(serde_json::from_value::<SyncedEvent>)
				.collect::<Result<Vec<_>, _>>()
				// saying where and never what
				.map_err(|err| {
					bevyhow!("a {:?} error in an event", err.classify())
				})?;
			Paged {
				items: items
					.into_iter()
					.filter(|event| !event.is_canceled())
					.map(|event| this.item(&event.id))
					.collect(),
				next: found.next_page_token.map(PageCursor::new),
			}
			.xok()
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::json;

	/// One event that will not read stops no other, and is not quoted.
	#[beet::test]
	fn parks_what_will_not_read() {
		let feed = GoogleCalendarFeed {
			api: GoogleCalendarApi {
				api: ApiClient::new(
					"google_calendar",
					Url::parse("https://www.googleapis.com/").unwrap(),
					std::sync::Arc::new(NoAuth),
					StatusReader,
				),
			},
			calendar: CalendarId::parse("primary").unwrap(),
			scope: FeedScope::Known("primary".into()),
		};
		let change = feed.change(json!({"id": "7cbh", "status": ["Harvest"]}));
		let ChangeEvent::Unread { item, error } = change.event else {
			panic!("{change:?}");
		};
		item.as_str().xpect_eq("primary:7cbh");
		error.contains("Harvest").xpect_false();
		// one deleted long ago may be its id alone
		feed.change(json!({"id": "7cbh", "status": "cancelled"}))
			.event
			.xpect_eq(ChangeEvent::Removed {
				item: "primary:7cbh".into(),
			});
	}
}
