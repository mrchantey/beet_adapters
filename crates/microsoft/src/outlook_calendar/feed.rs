//! [`OutlookCalendarFeed`], what changes in one calendar.
use super::calendars::*;
use super::product::*;
use crate::graph::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

/// The events that change in one calendar, a series being one however many of
/// its occurrences do, by a delta query of the days around now
/// ([Get incremental changes to events](https://learn.microsoft.com/en-us/graph/delta-query-events)).
///
/// A query is of fixed days, so one is begun anew each month. What changes
/// outside them it tells as removed
/// ([event: delta](https://learn.microsoft.com/en-us/graph/api/event-delta)),
/// so whatever it says was removed is looked for.
#[derive(Clone)]
pub(super) struct OutlookCalendarFeed {
	pub api: GraphApi,
	/// The person's default one where `None`.
	pub calendar: Option<CalendarId>,
}

/// Where the query has got to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct OutlookCalendarCursor {
	/// The whole url to ask next.
	link: SmolStr,
	/// When the days it is of were chosen, in epoch milliseconds.
	begun: i64,
}

/// What a query tells of an event.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OutlookEventChange {
	id: SmolStr,
	series_master_id: Option<SmolStr>,
	change_key: Option<SmolStr>,
	#[serde(rename = "@removed")]
	removed: Option<Json>,
}

impl OutlookEventChange {
	const FIELDS: &'static str = "id,seriesMasterId,changeKey";

	/// The series an occurrence is of, else the event itself.
	fn subject(&self) -> &SmolStr {
		self.series_master_id.as_ref().unwrap_or(&self.id)
	}
}

impl OutlookCalendarFeed {
	pub const RESOURCE: &'static str = "calendar-events";
	/// The most a page may hold.
	const PAGE: usize = 1_000;
	/// The days a query is of, before and after it is begun.
	const BEFORE: Duration = Duration::from_secs(30 * 24 * 60 * 60);
	const AFTER: Duration = Duration::from_secs(180 * 24 * 60 * 60);
	/// How long a query is gone on with.
	const FRESH: Duration = Duration::from_secs(30 * 24 * 60 * 60);

	/// The id of the calendar, asking where it is the default one.
	async fn id(&self) -> Result<SmolStr> {
		match &self.calendar {
			Some(calendar) => calendar.as_str().into(),
			None => {
				let request = Request::get(GraphApi::me(["calendar"]))
					.with_param("$select", "id");
				self.api.read::<GraphId>("get calendar", request).await?.id
			}
		}
		.xok()
	}

	/// Every page from `request`, and where to go on from after the last.
	async fn pages(&self, request: Request) -> Result<(Vec<Json>, SmolStr)> {
		let mut entries = Vec::new();
		let mut request = request;
		loop {
			let page = self
				.api
				.read::<GraphPage<Json>>(
					"list changes",
					GraphApi::with_page_size(request, Self::PAGE),
				)
				.await?;
			entries.extend(page.value);
			match (page.next, page.delta) {
				(Some(next), _) => request = GraphApi::follow(&next)?,
				(None, Some(link)) => return (entries, link).xok(),
				(None, None) => bevybail!(
					"the last page of a calendar's changes does not say where \
					 to go on from"
				),
			}
		}
	}

	/// A query begun now, read to its end, which is of every event of its days.
	async fn begin(&self) -> Result<OutlookCalendarCursor> {
		let path = match &self.calendar {
			Some(calendar) => {
				OutlookCalendars::path(calendar, ["calendarView", "delta"])
			}
			None => GraphApi::me(["calendarView", "delta"]),
		};
		let now = Timestamp::now();
		let request = Request::get(path)
			.with_param(
				"startDateTime",
				&(now - Self::BEFORE).format_iso8601_secs(),
			)
			.with_param(
				"endDateTime",
				&(now + Self::AFTER).format_iso8601_secs(),
			);
		OutlookCalendarCursor {
			link: self.pages(request).await?.1,
			begun: now.millis(),
		}
		.xok()
	}

	/// What `entries` come to, `step` naming the read they are of. An entry
	/// that will not read is told as that, under what id it has.
	async fn changes(
		&self,
		entries: Vec<Json>,
		step: &str,
	) -> Result<Vec<Change>> {
		if entries.is_empty() {
			return Vec::new().xok();
		}
		let calendar = self.id().await?;
		let item = |id: &str| SmolStr::from(format!("{calendar}:{id}"));
		// 1. what there is, and what is said to be gone
		let mut changes = Vec::new();
		let (mut told, mut gone) = (Vec::new(), Vec::new());
		for entry in entries {
			let id = entry.get("id").and_then(Json::as_str);
			let id = item(id.unwrap_or(step));
			match serde_json::from_value::<OutlookEventChange>(entry) {
				Ok(entry) if entry.removed.is_some() => gone.push(entry.id),
				Ok(entry) => told.push(entry),
				Err(err) => changes.push(Change::unread(
					Self::RESOURCE,
					id,
					format!(
						"a {:?} error in an entry of the calendar's changes",
						err.classify()
					),
				)),
			}
		}
		// 2. what is only outside the days asked of
		let found = gone.iter().map(async |id| {
			let request = Request::get(GraphApi::me(["events", id]))
				.with_param("$select", OutlookEventChange::FIELDS);
			self.api
				.find::<OutlookEventChange>("get event", request)
				.await
		});
		let found =
			async_ext::try_join_all_bounded(GraphApi::AT_ONCE, found).await?;
		for (id, found) in gone.into_iter().zip(found) {
			match found {
				Some(found) => told.push(found),
				None => {
					let item = item(&id);
					changes.push(Change {
						id: format!("{item}@{step}/removed").into(),
						resource: Self::RESOURCE.into(),
						event: ChangeEvent::Removed { item },
						body: None,
					});
				}
			}
		}
		// 3. each once, a series as it is itself said to be
		let mut versions = BTreeMap::<SmolStr, SmolStr>::new();
		for entry in &told {
			let version = entry.change_key.clone();
			let version = version.unwrap_or_else(|| step.into());
			let subject = entry.subject().clone();
			match *entry.subject() == entry.id {
				true => {
					versions.insert(subject, version);
				}
				false => {
					versions.entry(subject).or_insert(version);
				}
			}
		}
		changes.extend(versions.into_iter().map(|(id, version)| {
			Change::changed(Self::RESOURCE, item(&id), version)
		}));
		changes.xok()
	}
}

impl OutlookCalendarCursor {
	fn parse(cursor: &ChangeCursor) -> Result<Self> {
		serde_json::from_str::<Self>(cursor.as_str())?.xok()
	}
	fn cursor(&self) -> Result<ChangeCursor> {
		ChangeCursor::new(serde_json::to_string(self)?).xok()
	}
	fn is_fresh(&self) -> bool {
		Timestamp::now().millis() - self.begun
			< OutlookCalendarFeed::FRESH.as_millis() as i64
	}
}

impl ProductProvider for OutlookCalendarFeed {
	fn id(&self) -> &'static str { OutlookCalendar::ID }
	fn describe(&self) -> String {
		match &self.calendar {
			Some(calendar) => format!("outlook calendar events in {calendar}"),
			None => "outlook calendar events".into(),
		}
	}
}

impl ChangeFeedProvider for OutlookCalendarFeed {
	fn lacks(&self, ability: ChangeAbility) -> Option<&'static str> {
		match ability {
			ChangeAbility::Acknowledges => Some("a cursor is all it keeps"),
			ChangeAbility::Waits => {
				Some("it pushes to a public address alone, which its hook is")
			}
			ChangeAbility::Removals
			| ChangeAbility::Lists
			| ChangeAbility::PollsBesideHook => None,
		}
	}
	fn resource(&self) -> SmolStr { Self::RESOURCE.into() }
	/// The calendar's own id, which is of no other mailbox.
	fn scope(&self) -> Reply<SmolStr> {
		let this = self.clone();
		Box::pin(async move { OutlookCalendarFeed::id(&this).await })
	}
	fn interval(&self) -> Duration { Duration::from_secs(5 * 60) }

	fn start(&self) -> Reply<ChangeCursor> {
		let this = self.clone();
		Box::pin(async move { this.begin().await?.cursor() })
	}

	/// All its pages at once, so a series on several is told once. A query
	/// grown old is read to its end after the next is begun, so nothing falls
	/// between them.
	fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
		let this = self.clone();
		Box::pin(async move {
			let from = OutlookCalendarCursor::parse(&cursor)?;
			let next = match from.is_fresh() {
				true => None,
				false => Some(this.begin().await?),
			};
			let (entries, link) =
				this.pages(GraphApi::follow(&from.link)?).await?;
			let step = digest_ext::stable_id(cursor.as_str().as_bytes());
			let next = next.unwrap_or(OutlookCalendarCursor {
				link,
				begun: from.begun,
			});
			ChangePoll::last(
				this.changes(entries, &step).await?,
				next.cursor()?,
			)
			.xok()
		})
	}

	/// Each single event and each series
	/// ([List events](https://learn.microsoft.com/en-us/graph/api/user-list-events)).
	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<SmolStr>> {
		let this = self.clone();
		Box::pin(async move {
			let calendar = OutlookCalendarFeed::id(&this).await?;
			let request = match page {
				Some(page) => GraphApi::follow(page.as_str())?,
				None => Request::get(OutlookCalendars::path(
					&CalendarId::parse(&calendar)?,
					["events"],
				))
				.with_param("$select", "id")
				.with_param("$top", &Self::PAGE.to_string()),
			};
			let found = this
				.api
				.read::<GraphPage<GraphId>>("list events", request)
				.await?;
			Paged {
				items: found
					.value
					.into_iter()
					.map(|event| format!("{calendar}:{}", event.id).into())
					.collect(),
				next: found.next.map(PageCursor::new),
			}
			.xok()
		})
	}
}
