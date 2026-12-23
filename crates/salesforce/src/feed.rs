//! The feed of contacts, by time what changed and what was deleted, as
//! [replicating data](https://developer.salesforce.com/docs/atlas.en-us.api.meta/api/data_replication_steps.htm)
//! asks for both.
use crate::client::*;
use crate::soql::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

impl SalesforceClient {
	/// "[No more frequently than every five minutes](https://developer.salesforce.com/docs/atlas.en-us.api.meta/api/polling_for_changes.htm)".
	const INTERVAL: Duration = Duration::from_secs(5 * 60);
	/// A change is stamped as it is made and seen once all of what made it is
	/// done, which may take the
	/// [ten minutes](https://developer.salesforce.com/docs/atlas.en-us.salesforce_app_limits_cheatsheet.meta/salesforce_app_limits_cheatsheet/salesforce_app_limits_platform_api.htm)
	/// any request is given.
	const OVERLAP: Duration = Duration::from_secs(10 * 60);
	/// How long [what was deleted](https://developer.salesforce.com/docs/atlas.en-us.api_rest.meta/api_rest/resources_getdeleted.htm)
	/// is told of at most.
	const RETENTION: Duration = Duration::from_secs(15 * 24 * 60 * 60);

	/// Up to when all is known, in milliseconds.
	fn cursor(covered: Timestamp) -> ChangeCursor {
		ChangeCursor::new(covered.millis().to_string())
	}

	fn change_query() -> Soql {
		Soql::new("Id, SystemModstamp", "Contact", Soql::ROWS)
	}

	/// What was deleted since `since`, refused as a lapsed cursor where that is
	/// no longer known.
	async fn deletions(&self, since: Timestamp) -> Result<WireDeletions> {
		let request = Request::get("sobjects/Contact/deleted/")
			.with_param("start", &since.format_iso8601_secs())
			.with_param("end", &Timestamp::now().format_iso8601_secs());
		self.api
			.send("list deleted contacts", request, Resend::Safe)
			.await?
			.json::<WireDeletions>()
	}
}

impl ChangeFeedProvider for SalesforceClient {
	fn lacks(&self, ability: ChangeAbility) -> Option<&'static str> {
		match ability {
			ChangeAbility::Removals
			| ChangeAbility::Lists
			| ChangeAbility::PollsBesideHook => None,
			ChangeAbility::Acknowledges | ChangeAbility::Waits => {
				Some("what changed by time is only asked")
			}
		}
	}
	fn resource(&self) -> SmolStr { "contacts".into() }
	fn scope(&self) -> Reply<SmolStr> {
		FeedScope::Account(self.account.clone()).get()
	}
	fn interval(&self) -> Duration { Self::INTERVAL }
	fn retention(&self) -> Option<Duration> { Some(Self::RETENTION) }

	fn start(&self) -> Reply<ChangeCursor> {
		Box::pin(async { Self::cursor(Timestamp::now()).xok() })
	}

	fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
		let this = self.clone();
		Box::pin(async move {
			let Ok(covered) = cursor.as_str().parse::<i64>() else {
				bevybail!("`{}` is no time", cursor.as_str());
			};
			let since = Timestamp::from_millis(
				covered - Self::OVERLAP.as_millis() as i64,
			);
			let mut changes = Vec::new();
			// 1. what changed, to its last page since they come by id
			let mut page = None;
			loop {
				let query = Self::change_query()
					.changed_since(since)
					.after(page.as_ref())?;
				let (found, next) = Self::query::<WireChanged>(
					&this.api,
					"list changed contacts",
					query,
				)
				.await?;
				changes.extend(found.into_iter().map(|contact| {
					let time = contact.system_modstamp;
					let change =
						Change::changed("contacts", contact.id, time.millis());
					(time, change)
				}));
				match next {
					Some(next) => page = Some(next),
					None => break,
				}
			}
			// 2. what was deleted, a contact merged into another among it
			let deletions = this.deletions(since).await?;
			changes.extend(deletions.deleted_records.into_iter().map(
				|deleted| {
					let time = deleted.deleted_date;
					let change = Change {
						id: format!("{}@{}-removed", deleted.id, time.millis())
							.into(),
						resource: "contacts".into(),
						event: ChangeEvent::Removed { item: deleted.id },
						body: None,
					};
					(time, change)
				},
			));
			// 3. as they happened, since one deleted may be put back
			changes.sort_by_key(|(time, _)| *time);
			let changes = changes.into_iter().map(|(_, change)| change);
			ChangePoll::last(
				changes.collect(),
				Self::cursor(deletions.latest_date_covered),
			)
			.xok()
		})
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<SmolStr>> {
		let this = self.clone();
		Box::pin(async move {
			let query = Self::change_query().after(page.as_ref())?;
			let (found, next) =
				Self::query::<WireChanged>(&this.api, "list contacts", query)
					.await?;
			Paged {
				items: found.into_iter().map(|contact| contact.id).collect(),
				next,
			}
			.xok()
		})
	}
}
