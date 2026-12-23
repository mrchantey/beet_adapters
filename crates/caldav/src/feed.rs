//! [`CalDavFeed`], what changes in one calendar.
use crate::api::*;
use crate::calendars::*;
use crate::dav::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The events that change in one calendar, a series and whatever differs in it
/// being one
/// ([RFC 6578](https://www.rfc-editor.org/rfc/rfc6578)).
#[derive(Clone)]
pub(crate) struct CalDavFeed {
	pub calendars: CalDavCalendars,
	pub calendar: CalendarId,
	/// Whose it is, and where.
	pub scope: SmolStr,
}

impl CalDavFeed {
	pub const RESOURCE: &'static str = "calendar-events";
	const PROPS: [&str; 2] = ["D:getetag", "D:getcontenttype"];

	/// What reading an event of this calendar takes.
	fn item(&self, file: &str) -> SmolStr {
		format!("{}:{file}", self.calendar).into()
	}

	/// Whether it may be an event, a calendar holding a person's tasks too.
	/// Few servers say, and one that does says so in its type.
	fn may_be_event(found: &DavResponse) -> bool {
		found.text("getcontenttype").is_none_or(|media| {
			let media = media.to_ascii_lowercase();
			media
				.split(';')
				.filter_map(|param| param.trim().strip_prefix("component="))
				.all(|component| component.trim_matches('"') == "vevent")
		})
	}
}

impl ProductProvider for CalDavFeed {
	fn id(&self) -> &'static str { CalDav::ID }
	fn describe(&self) -> String {
		format!("caldav events in {}", self.calendar)
	}
}

impl ChangeFeedProvider for CalDavFeed {
	fn lacks(&self, ability: ChangeAbility) -> Option<&'static str> {
		match ability {
			ChangeAbility::Acknowledges => Some("a token is all it keeps"),
			ChangeAbility::Waits => Some("CalDAV has no word for waiting"),
			ChangeAbility::Removals
			| ChangeAbility::Lists
			| ChangeAbility::PollsBesideHook => None,
		}
	}
	fn resource(&self) -> SmolStr { Self::RESOURCE.into() }
	fn scope(&self) -> Reply<SmolStr> {
		let scope = self.scope.clone();
		Box::pin(async move { scope.xok() })
	}
	fn interval(&self) -> Duration { Duration::from_secs(5 * 60) }

	/// ([RFC 6578 §4](https://www.rfc-editor.org/rfc/rfc6578#section-4))
	fn start(&self) -> Reply<ChangeCursor> {
		let this = self.clone();
		Box::pin(async move {
			let path = this.calendars.path(&this.calendar).await?;
			let request = CalDavApi::propfind(path, 0, &["D:sync-token"]);
			this.calendars
				.api
				.ask("read calendar", request)
				.await?
				.responses
				.first()
				.and_then(|found| found.text("sync-token"))
				.map(|token| ChangeCursor::new(token.trim()))
				.ok_or_else(|| {
					bevyhow!(
						"the server of `{}` does not say what changes in it",
						this.calendar
					)
				})
		})
	}

	/// ([RFC 6578 §3](https://www.rfc-editor.org/rfc/rfc6578#section-3))
	fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
		let this = self.clone();
		Box::pin(async move {
			let path = this.calendars.path(&this.calendar).await?;
			let request = CalDavApi::report(
				path.clone(),
				0,
				"D:sync-collection",
				&format!(
					"<D:sync-token>{}</D:sync-token>\
					 <D:sync-level>1</D:sync-level>{}",
					DavXml::escape(cursor.as_str()),
					DavXml::props(&Self::PROPS)
				),
			);
			let api = &this.calendars.api;
			let found = match api.ask("sync events", request).await {
				Err(err)
					if CalDavApi::is(&err, ApiFailureKind::CursorExpired) =>
				{
					return ChangePoll::Expired.xok();
				}
				found => found?,
			};
			let Some(token) = found.sync_token else {
				return Err(api.unread("sync events"));
			};
			let mut changes = Vec::new();
			let mut more = false;
			for found in found.responses {
				// the calendar itself, which has more to say
				if *found.place.path() == path {
					more |= found.status == Some(507);
					continue;
				}
				let file = found.place.last_segment().unwrap_or_default();
				let item = this.item(file);
				match (found.status, found.etag()) {
					(Some(404), _) => changes.push(Change {
						id: format!("{item}@{token}/removed").into(),
						resource: Self::RESOURCE.into(),
						event: ChangeEvent::Removed { item },
						body: None,
					}),
					_ if !Self::may_be_event(&found) => {}
					(_, Some(etag)) => {
						changes.push(Change::changed(
							Self::RESOURCE,
							item,
							etag,
						));
					}
					(_, None) => changes.push(Change::unread(
						Self::RESOURCE,
						item,
						"the server says neither that it changed nor that it \
						 is gone"
							.to_string(),
					)),
				}
			}
			ChangePoll::Changes {
				changes,
				cursor: ChangeCursor::new(token),
				more,
			}
			.xok()
		})
	}

	fn list(&self, _: Option<PageCursor>) -> Reply<Paged<SmolStr>> {
		let this = self.clone();
		Box::pin(async move {
			let path = this.calendars.path(&this.calendar).await?;
			let request = CalDavApi::report(
				path,
				1,
				"C:calendar-query",
				"<D:prop><D:getetag/></D:prop><C:filter>\
				 <C:comp-filter name=\"VCALENDAR\">\
				 <C:comp-filter name=\"VEVENT\"/>\
				 </C:comp-filter></C:filter>",
			);
			let found = this.calendars.api.ask("list events", request).await?;
			if found
				.responses
				.iter()
				.any(|found| found.status == Some(507))
			{
				bevybail!(
					"`{}` holds more events than its server lists at once",
					this.calendar
				);
			}
			Paged {
				items: found
					.responses
					.iter()
					.filter_map(|found| found.place.last_segment())
					.map(|file| this.item(file))
					.collect(),
				next: None,
			}
			.xok()
		})
	}
}
