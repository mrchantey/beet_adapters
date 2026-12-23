//! [`ZoomCalendarFeed`], what changes in one calendar.
use crate::client::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

/// The events that change in one calendar, a series being one and an occurrence
/// that differs from it another, by the
/// [`syncToken`](https://developers.zoom.us/docs/api/calendar/#tag/events/GET/calendars/{calId}/events)
/// of its list.
#[derive(Clone)]
pub(crate) struct ZoomCalendarFeed {
	pub client: ZoomClient,
	pub calendar: CalendarId,
}

/// What a sync gives of an event.
#[derive(Deserialize)]
struct SyncedEvent {
	id: SmolStr,
	status: Option<SmolStr>,
	updated: Option<SmolStr>,
}

impl SyncedEvent {
	fn is_canceled(&self) -> bool {
		self.status.as_deref() == Some("cancelled")
	}
}

impl ZoomCalendarFeed {
	pub const RESOURCE: &'static str = "calendar-events";
	const PAGE: &'static str = "250";

	/// One page of what changed since `since`, or of everything, each request
	/// asking for what was deleted so that every one is asked alike.
	async fn page(
		&self,
		since: Option<&str>,
		page: Option<&str>,
	) -> Result<WirePage<Json>> {
		let mut request = Request::get(ZoomClient::events(&self.calendar))
			.with_param("maxResults", Self::PAGE)
			.with_param("showDeleted", "true");
		if let Some(since) = since {
			request = request.with_param("syncToken", since);
		}
		if let Some(page) = page {
			request = request.with_param("pageToken", page);
		}
		self.client.send("sync events", request, Resend::Safe).await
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
			let next = found.next();
			items.extend(found.items);
			match (next, found.next_sync_token) {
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
		let version = event.updated.unwrap_or_default();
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

	/// Whether a poll was refused for its token, which no page of Zoom's names
	/// a refusal for: any that says the request itself is wrong.
	fn is_expired(err: &BevyError) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| [400, 410].contains(&err.failure.status))
	}
}

impl ProductProvider for ZoomCalendarFeed {
	fn id(&self) -> &'static str { Zoom::ID }
	fn describe(&self) -> String {
		format!("zoom calendar events in {}", self.calendar)
	}
}

impl ChangeFeedProvider for ZoomCalendarFeed {
	fn lacks(&self, ability: ChangeAbility) -> Option<&'static str> {
		match ability {
			ChangeAbility::Acknowledges => Some("a cursor is all it keeps"),
			ChangeAbility::Waits => Some(
				"Zoom pushes to a public address registered for the app, or \
				 down a socket opened with the app's client secret, which \
				 this account has none of",
			),
			ChangeAbility::Removals
			| ChangeAbility::Lists
			| ChangeAbility::PollsBesideHook => None,
		}
	}
	fn resource(&self) -> SmolStr { Self::RESOURCE.into() }
	fn scope(&self) -> Reply<SmolStr> {
		FeedScope::Known(self.calendar.as_str().into()).get()
	}
	fn interval(&self) -> Duration { Duration::from_secs(5 * 60) }

	/// Zoom has no word for now, so every event is passed over to reach it.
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
				Err(err) if Self::is_expired(&err) => ChangePoll::Expired.xok(),
				Err(err) => Err(err),
			}
		})
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<SmolStr>> {
		let this = self.clone();
		Box::pin(async move {
			let page = page.as_ref().map(PageCursor::as_str);
			let found = this.page(None, page).await?;
			let next = found.next().map(PageCursor::new);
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
				next,
			}
			.xok()
		})
	}
}
