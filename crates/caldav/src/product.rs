//! [`CalDav`], the tag.
use crate::api::*;
use crate::calendars::*;
use crate::feed::*;
use crate::prelude::*;
use crate::reader::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The calendars of a [`CalDavAccount`], on [`Calendars`].
///
/// ```bsx
/// <CalDav account=$entity:home verbs=["calendars", "calendars/create"]
/// 	calendars=["garden"] watch=["calendar-events"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<CalDav>)]
pub struct CalDav {
	#[entities]
	pub account: Entity,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `calendar-events` for what changes in each of `calendars`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// The calendars watched, each an id as `calendars/list` has it.
	#[reflect(default)]
	pub calendars: Vec<SmolStr>,
	/// How often to ask what changed, five minutes by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl ProductTag for CalDav {
	const ID: &'static str = "caldav";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	/// A password reaches everything.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }

	fn land(&self, mount: &mut ProductMount) -> Result {
		let account = mount.vendor::<CalDavAccount>()?;
		if !self.watch.is_empty() && self.calendars.is_empty() {
			bevybail!(
				"CalDAV has no calendar that is a person's first: name those \
				 to watch in `calendars`, as `calendars/list` has them"
			);
		}
		let origin = CalDavApi::origin(&account.server()?);
		let api = mount.api(origin, Audience::Account, CalDavReader)?;
		let provider = CalDavCalendars {
			api: account.client(api)?,
			schedules: account.schedules,
			user: account.user.clone(),
		};
		mount.contract(Calendars::new(provider.clone()))?;
		for calendar in &self.calendars {
			mount.feed(CalDavFeed {
				calendars: provider.clone(),
				calendar: CalendarId::parse(calendar)?,
				scope: format!("{} {calendar}", account.owner()?).into(),
			});
		}
		OK
	}
}
