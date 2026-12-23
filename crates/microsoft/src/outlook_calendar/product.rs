//! [`OutlookCalendar`], the tag.
use super::calendars::*;
use super::feed::*;
use crate::graph::*;
use crate::graph_hook::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The Outlook calendars of a [`MicrosoftAccount`], on [`Calendars`].
///
/// ```bsx
/// <OutlookCalendar account=$entity:office
/// 	verbs=["calendars", "calendars/create"] watch=["calendar-events"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<OutlookCalendar>)]
pub struct OutlookCalendar {
	#[entities]
	pub account: Entity,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `calendar-events` for what changes in each of `calendars`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// The calendars watched, each an id as `calendars/list` has it. The
	/// person's default one where empty.
	#[reflect(default)]
	pub calendars: Vec<SmolStr>,
	/// How often to ask what changed, five minutes by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl OutlookCalendar {
	/// Everything of an event but what it is about, its body and its files.
	const BASIC: &'static str = "Calendars.ReadBasic";
	const READ: &'static str = "Calendars.Read";
	const WRITE: &'static str = "Calendars.ReadWrite";
	/// The zone the person's days are in, which no calendar says.
	const ZONE: &'static str = "MailboxSettings.Read";
	/// How long a subscription to events may stand, 10,080 minutes
	/// ([Subscription lifetime](https://learn.microsoft.com/en-us/graph/api/resources/subscription#subscription-lifetime)),
	/// counted short.
	const WATCHED_FOR: Duration = Duration::from_secs(10_000 * 60);
}

impl ProductTag for OutlookCalendar {
	const ID: &'static str = "outlook_calendar";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }

	/// As the page of each method lists them.
	fn scopes() -> Vec<ScopeNeed> {
		let basic: &[&[&str]] = &[
			&[Self::BASIC, Self::ZONE],
			&[Self::READ, Self::ZONE],
			&[Self::WRITE, Self::ZONE],
		];
		let read: &[&[&str]] =
			&[&[Self::READ, Self::ZONE], &[Self::WRITE, Self::ZONE]];
		let change: &[&[&str]] = &[&[Self::WRITE, Self::ZONE]];
		[
			("calendars/list", basic),
			("calendars/events", read),
			("calendars/event", read),
			("calendars/busy", basic),
			("calendars/busy-of", &[&[Self::BASIC], &[Self::READ], &[
				Self::WRITE,
			]]),
			("calendars/create", change),
			("calendars/update", change),
			("calendars/remove", &[&[Self::WRITE]]),
			("calendars/respond", &[&[Self::WRITE]]),
			("watch/calendar-events", &[&[Self::READ], &[Self::WRITE]]),
		]
		.into_iter()
		.map(|(used_by, any_of)| MicrosoftAccount::need(used_by, any_of))
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		mount.vendor::<MicrosoftAccount>()?;
		let api = GraphApi::mailbox(mount)?;
		mount
			.contract(Calendars::new(OutlookCalendars { api: api.clone() }))?;
		let calendars = match self.calendars.is_empty() {
			true => vec![None],
			false => self
				.calendars
				.iter()
				.map(|calendar| CalendarId::parse(calendar).map(Some))
				.collect::<Result<Vec<_>>>()?,
		};
		// one for the whole mailbox, Graph naming none for a single calendar
		mount.hook(GraphHook {
			api: api.clone(),
			product: Self::ID,
			resource: OutlookCalendarFeed::RESOURCE,
			watched: GraphWatched::known(vec!["me/events".into()]),
			change_type: "created,updated,deleted",
			longest: Self::WATCHED_FOR,
		});
		for calendar in calendars {
			mount.feed(OutlookCalendarFeed {
				api: api.clone(),
				calendar,
			});
		}
		OK
	}
}
