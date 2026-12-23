//! [`AsanaEvents`], what happened to the tasks of one project.
use crate::client::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

/// The [events](https://developers.asana.com/reference/getevents) of a project,
/// each telling of a task and none of what it became.
///
/// The cursor is Asana's sync token, which lapses in a day.
#[derive(Debug, Clone)]
pub(crate) struct AsanaEvents {
	pub client: AsanaClient,
	/// The project's id.
	pub board: SmolStr,
}

/// What a page of events comes to for one task.
struct TaskEffect {
	task: SmolStr,
	is_removed: bool,
	/// Of its last event.
	created: SmolStr,
}

impl AsanaEvents {
	/// The word `watch` has for them.
	pub const RESOURCE: &'static str = "tasks";

	/// Whether an event is of a task, as `resource_type` has it.
	pub fn is_of_task(event: &Json) -> bool {
		event["resource"]["resource_type"] == "task"
	}

	async fn events(&self, sync: Option<&str>) -> Result<WireEvents> {
		let mut request =
			Request::get("events").with_param("resource", &self.board);
		if let Some(sync) = sync {
			request = request.with_param("sync", sync);
		}
		self.client
			.api
			.send("list events", request, Resend::Safe)
			.await?
			.json()
	}

	/// The changes `events` come to, one for each task, since making or moving
	/// one is several events and a change says no more than which task it was.
	///
	/// The events of a task within a task are among them and not told apart,
	/// so a change may name one its board does not have.
	fn changes(&self, events: Vec<Json>) -> Result<Vec<Change>> {
		let mut effects = Vec::<TaskEffect>::new();
		let mut changes = Vec::new();
		for event in events {
			// 1. those of comments, likes and the project itself
			if !Self::is_of_task(&event) {
				continue;
			}
			let text = event.to_string();
			let Ok(event) = serde_json::from_value::<WireEvent>(event) else {
				changes.push(Change::unread(
					Self::RESOURCE,
					format!("{:x}", digest_ext::stable_u64(text.as_bytes())),
					"an event of a shape Asana does not document",
				));
				continue;
			};
			// 2. those of a task within a task
			let is_parent = |kind: &str| {
				event
					.parent
					.as_ref()
					.is_some_and(|parent| parent.resource_type == kind)
			};
			if is_parent("task") {
				continue;
			}
			// 3. where it leaves the task, after what came before
			let is_of_board = event
				.parent
				.as_ref()
				.is_some_and(|parent| parent.gid == self.board);
			let before = effects
				.iter()
				.position(|effect| effect.task == event.resource.gid)
				.map(|index| effects.remove(index).is_removed)
				.unwrap_or_default();
			effects.push(TaskEffect {
				is_removed: match event.action.as_str() {
					"deleted" => true,
					"undeleted" => false,
					"removed" if is_of_board => true,
					"added" if is_of_board => false,
					_ => before,
				},
				task: event.resource.gid,
				created: event.created_at,
			});
		}
		for effect in effects {
			let item = TaskRef::new(
				TaskBoardId::parse(&self.board)?,
				TaskId::parse(&effect.task)?,
			)?
			.to_string();
			changes.push(match effect.is_removed {
				false => Change::changed(Self::RESOURCE, item, effect.created),
				true => Change {
					id: format!("{item}@{}-removed", effect.created).into(),
					resource: Self::RESOURCE.into(),
					event: ChangeEvent::Removed { item: item.into() },
					body: None,
				},
			});
		}
		changes.xok()
	}
}

impl ProductProvider for AsanaEvents {
	fn id(&self) -> &'static str { self.client.id() }
	fn describe(&self) -> String {
		format!("the project `{}` of {}", self.board, self.client.describe())
	}
}

impl ChangeFeedProvider for AsanaEvents {
	fn lacks(&self, ability: ChangeAbility) -> Option<&'static str> {
		match ability {
			ChangeAbility::Removals
			| ChangeAbility::Lists
			| ChangeAbility::PollsBesideHook => None,
			ChangeAbility::Acknowledges => Some("events are read, not taken"),
			ChangeAbility::Waits => Some("no request waits for an event"),
		}
	}
	fn resource(&self) -> SmolStr { Self::RESOURCE.into() }
	fn scope(&self) -> Reply<SmolStr> {
		let board = self.board.clone();
		Box::pin(async move { board.xok() })
	}
	fn interval(&self) -> Duration { Duration::from_secs(60) }

	/// Asked for with no token, Asana refuses and hands over a new one.
	fn start(&self) -> Reply<ChangeCursor> {
		let this = self.clone();
		Box::pin(async move {
			ChangeCursor::new(this.events(None).await?.sync).xok()
		})
	}

	fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
		let this = self.clone();
		Box::pin(async move {
			let events = this.events(Some(cursor.as_str())).await?;
			let Some(data) = events.data else {
				return ChangePoll::Expired.xok();
			};
			ChangePoll::Changes {
				changes: this.changes(data)?,
				cursor: ChangeCursor::new(events.sync),
				more: events.has_more,
			}
			.xok()
		})
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<SmolStr>> {
		let this = self.clone();
		Box::pin(async move {
			let tasks = this
				.client
				.tasks_of::<WireRef>(
					&this.board,
					"resource_type",
					false,
					page.as_ref(),
				)
				.await?;
			Paged {
				items: tasks
					.items
					.iter()
					.map(|task| {
						SmolStr::from(format!("{}:{}", this.board, task.gid))
					})
					.collect(),
				next: tasks.next,
			}
			.xok()
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use crate::prelude::*;
	use serde_json::json;

	const BOARD: &str = "1331";

	/// What `events` come to, each an action, its parent's type and id.
	fn changes(events: &[(&str, &str, &str)]) -> Vec<ChangeEvent> {
		let events = events
			.iter()
			.map(|(action, kind, gid)| {
				json!({
					"resource": { "gid": "12345", "resource_type": "task" },
					"action": action,
					"parent": match kind.is_empty() {
						true => Json::Null,
						false => json!({ "gid": gid, "resource_type": kind }),
					},
					"created_at": "2012-02-22T02:06:58.147Z",
				})
			})
			.collect();
		feed()
			.changes(events)
			.unwrap()
			.into_iter()
			.map(|change| change.event)
			.collect()
	}

	fn feed() -> AsanaEvents {
		AsanaEvents {
			client: AsanaClient {
				api: ApiClient::new(
					Asana::ID,
					Url::parse(AsanaAccount::BASE).unwrap(),
					std::sync::Arc::new(NoAuth),
					AsanaReader,
				),
				account: "workshop".into(),
			},
			board: BOARD.into(),
		}
	}

	#[beet::test]
	fn tells_a_removal() {
		let item = SmolStr::from("1331:12345");
		let changed = vec![ChangeEvent::Changed { item: item.clone() }];
		let removed = vec![ChangeEvent::Removed { item }];
		changes(&[("changed", "", "")]).xpect_eq(changed.clone());
		changes(&[("deleted", "", "")]).xpect_eq(removed.clone());
		changes(&[("removed", "project", BOARD)]).xpect_eq(removed.clone());
		// it left with its section, whichever is told last
		changes(&[
			("removed", "project", BOARD),
			("removed", "section", "7001"),
		])
		.xpect_eq(removed);
		// from another project, or moved within this one
		changes(&[("removed", "project", "1332")]).xpect_eq(changed.clone());
		changes(&[
			("removed", "section", "7001"),
			("added", "section", "7002"),
		])
		.xpect_eq(changed.clone());
		// and back
		changes(&[("deleted", "", ""), ("undeleted", "", "")])
			.xpect_eq(changed.clone());
		changes(&[("removed", "project", BOARD), ("added", "project", BOARD)])
			.xpect_eq(changed);
		// a part of another task
		changes(&[("added", "task", "12346")]).xpect_empty();
	}

	/// An event that will not read stops no other.
	#[beet::test]
	fn parks_what_will_not_read() {
		let events = vec![
			json!({ "resource": { "resource_type": "task" } }),
			json!({ "resource": { "gid": "1", "resource_type": "story" } }),
		];
		let changes = feed().changes(events).unwrap();
		changes.len().xpect_eq(1);
		matches!(changes[0].event, ChangeEvent::Unread { .. }).xpect_true();
	}
}
