//! [`TrelloActions`], what happened to the cards of one board.
use crate::client::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

/// The actions of a board that change its tasks, by
/// [its actions](https://developer.atlassian.com/cloud/trello/rest/api-group-boards/#api-boards-boardid-actions-get).
///
/// The cursor is the id of the last one read.
#[derive(Debug, Clone)]
pub(crate) struct TrelloActions {
	pub client: TrelloClient,
	/// The board's id.
	pub board: SmolStr,
}

/// What an action does to the tasks of its board.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ActionEffect {
	/// Nothing, or nothing a task says.
	None,
	Change(Change),
	/// To many cards at once, naming none: a list archived, or moved to or
	/// from the board.
	Many,
}

impl TrelloActions {
	/// The word `watch` has for them.
	pub const RESOURCE: &'static str = "tasks";

	/// The types that change one card, and those that take it from its board.
	const CHANGED: [&'static str; 8] = [
		"createCard",
		"copyCard",
		"convertToCardFromCheckItem",
		"emailCard",
		"moveCardToBoard",
		"updateCard",
		"addMemberToCard",
		"removeMemberFromCard",
	];
	const REMOVED: [&'static str; 2] = ["deleteCard", "moveCardFromBoard"];
	/// The types that change every card of a list, `updateList` only where it
	/// is archived or brought back.
	const MANY: [&'static str; 3] =
		["updateList", "moveListFromBoard", "moveListToBoard"];

	/// What `action` does to the tasks of `board`.
	pub fn effect(board: &str, action: &WireAction) -> Result<ActionEffect> {
		let kind = action.kind.as_str();
		let old_closed = action.data.old.as_ref().and_then(|old| old.closed);
		if Self::MANY.contains(&kind) {
			return match kind == "updateList" && old_closed.is_none() {
				true => ActionEffect::None,
				false => ActionEffect::Many,
			}
			.xok();
		}
		let is_removed = Self::REMOVED.contains(&kind);
		if !is_removed && !Self::CHANGED.contains(&kind) {
			return ActionEffect::None.xok();
		}
		let card = action.data.card.as_ref().ok_or_else(|| {
			bevyhow!("an action `{kind}` of Trello's names no card")
		})?;
		let item = SmolStr::from(
			TaskRef::new(TaskBoardId::parse(board)?, TaskId::parse(&card.id)?)?
				.to_string(),
		);
		// archived, which the board shows no more
		let is_archived = old_closed.is_some() && card.closed == Some(true);
		Change {
			id: action.id.clone(),
			resource: Self::RESOURCE.into(),
			event: match is_removed || is_archived {
				true => ChangeEvent::Removed { item },
				false => ChangeEvent::Changed { item },
			},
			body: None,
		}
		.xmap(ActionEffect::Change)
		.xok()
	}

	/// The actions made since `cursor`, the oldest first, in as many pages as
	/// they are.
	///
	/// Trello goes by the time in an id, so those of the cursor's own second
	/// are read again, and land once. `None` where one second had more than a
	/// page of them, past which it lists no further.
	async fn since(
		&self,
		cursor: &str,
	) -> Result<Option<BTreeMap<SmolStr, Json>>> {
		let since = TrelloId::made(cursor)? - Duration::from_secs(1);
		let mut actions = BTreeMap::<SmolStr, Json>::new();
		loop {
			// 1. the newest not read yet
			let mut request = Request::get(TrelloClient::path(&[
				"boards",
				&self.board,
				"actions",
			])?)
			.with_param("since", &since.format_iso8601_secs())
			.with_param("limit", &TrelloClient::PAGE.to_string())
			.with_param("filter", &Self::filter())
			.with_param("fields", "id,type,data")
			.with_param("member", "false")
			.with_param("memberCreator", "false");
			if let Some((oldest, _)) = actions.first_key_value() {
				request = request
					.with_param("before", &TrelloClient::before(oldest)?);
			}
			let page = self
				.client
				.api
				.send("list actions", request, Resend::Safe)
				.await?
				.json::<Vec<Json>>()?;
			// 2. each by its id
			let is_full = page.len() >= TrelloClient::PAGE;
			let had = actions.len();
			for action in page {
				let id = action["id"].as_str().map(SmolStr::new);
				let id = id.ok_or_else(|| {
					bevyhow!(
						"an action of the board `{}` has no id, so there is no \
						 reading on from it",
						self.board
					)
				})?;
				actions.insert(id, action);
			}
			// 3. until one is not full, or goes back to the cursor
			let is_back = actions
				.first_key_value()
				.is_some_and(|(oldest, _)| oldest.as_str() <= cursor);
			match (is_full && !is_back, actions.len() > had) {
				(false, _) => break,
				(true, true) => {}
				(true, false) => return None.xok(),
			}
		}
		actions.remove(cursor);
		actions.xsome().xok()
	}

	/// The types asked for.
	fn filter() -> String {
		Self::CHANGED
			.into_iter()
			.chain(Self::REMOVED)
			.chain(Self::MANY)
			.map(|kind| match kind {
				"updateList" => "updateList:closed",
				kind => kind,
			})
			.collect::<Vec<_>>()
			.join(",")
	}
}

impl ProductProvider for TrelloActions {
	fn id(&self) -> &'static str { self.client.id() }
	fn describe(&self) -> String {
		format!("the board `{}` of {}", self.board, self.client.describe())
	}
}

impl ChangeFeedProvider for TrelloActions {
	fn lacks(&self, ability: ChangeAbility) -> Option<&'static str> {
		match ability {
			ChangeAbility::Removals
			| ChangeAbility::Lists
			| ChangeAbility::PollsBesideHook => None,
			ChangeAbility::Acknowledges => Some("actions are read, not taken"),
			ChangeAbility::Waits => Some("no request waits for an action"),
		}
	}
	fn resource(&self) -> SmolStr { Self::RESOURCE.into() }
	fn scope(&self) -> Reply<SmolStr> {
		let board = self.board.clone();
		Box::pin(async move { board.xok() })
	}
	fn interval(&self) -> Duration { Duration::from_secs(60) }

	/// The last action of any type.
	fn start(&self) -> Reply<ChangeCursor> {
		let this = self.clone();
		Box::pin(async move {
			let request = Request::get(TrelloClient::path(&[
				"boards",
				&this.board,
				"actions",
			])?)
			// left out, only comments and moves between lists are listed
			.with_param("filter", "all")
			.with_param("limit", "1")
			.with_param("fields", "id,type,data")
			.with_param("member", "false")
			.with_param("memberCreator", "false");
			this.client
				.api
				.send("read last action", request, Resend::Safe)
				.await?
				.json::<Vec<WireAction>>()?
				.first()
				.map(|action| action.id.clone())
				.unwrap_or(TrelloId::FIRST.into())
				.xmap(ChangeCursor::new)
				.xok()
		})
	}

	fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
		let this = self.clone();
		Box::pin(async move {
			let Some(actions) = this.since(cursor.as_str()).await? else {
				return ChangePoll::Expired.xok();
			};
			let next = match actions.last_key_value() {
				Some((last, _)) if last.as_str() > cursor.as_str() => {
					ChangeCursor::new(last.clone())
				}
				_ => cursor.clone(),
			};
			let mut changes = Vec::new();
			for (id, action) in actions {
				let effect = serde_json::from_value::<WireAction>(action)
					.map_err(BevyError::from)
					.and_then(|action| Self::effect(&this.board, &action));
				match effect {
					Ok(ActionEffect::None) => {}
					Ok(ActionEffect::Change(change)) => changes.push(change),
					// which cards is only told by listing them, and one from
					// before the cursor was listed since
					Ok(ActionEffect::Many) if id.as_str() > cursor.as_str() => {
						return ChangePoll::Expired.xok();
					}
					Ok(ActionEffect::Many) => {}
					Err(_) => changes.push(Change::unread(
						Self::RESOURCE,
						id,
						"an action of a shape Trello does not document",
					)),
				}
			}
			ChangePoll::last(changes, next).xok()
		})
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<SmolStr>> {
		let this = self.clone();
		Box::pin(async move {
			let cards = this.client.cards(&this.board, page.as_ref()).await?;
			Paged {
				items: cards
					.items
					.iter()
					.map(|card| SmolStr::from(card.task()?.to_string()).xok())
					.collect::<Result<_>>()?,
				next: cards.next,
			}
			.xok()
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::json;

	const BOARD: &str = "54a17d76d4a5072e3931736b";
	const CARD: &str = "54a1844d304d9736e54d2546";

	fn effect(kind: &str, data: Json) -> Result<ActionEffect> {
		let action = json!({
			"id": "592f11060f95a3d3d46a987a", "type": kind, "data": data,
		});
		TrelloActions::effect(BOARD, &serde_json::from_value(action).unwrap())
	}

	fn event(kind: &str, data: Json) -> ChangeEvent {
		match effect(kind, data).unwrap() {
			ActionEffect::Change(change) => change.event,
			other => panic!("no change: {other:?}"),
		}
	}

	#[beet::test]
	fn tells_a_removal() {
		let item = SmolStr::from(format!("{BOARD}:{CARD}"));
		let changed = ChangeEvent::Changed { item: item.clone() };
		let removed = ChangeEvent::Removed { item };
		let archived = |closed: bool| {
			json!({
				"card": { "id": CARD, "closed": closed },
				"old": { "closed": !closed },
			})
		};
		let card = || json!({ "card": { "id": CARD }, "old": { "due": null } });
		event("updateCard", card()).xpect_eq(changed.clone());
		event("deleteCard", card()).xpect_eq(removed.clone());
		event("moveCardFromBoard", card()).xpect_eq(removed.clone());
		event("updateCard", archived(true)).xpect_eq(removed);
		event("updateCard", archived(false)).xpect_eq(changed);
	}

	/// A list renamed changes no card, and one archived every card in it.
	#[beet::test]
	fn tells_what_changes_many() {
		let list = |old: Json| json!({ "list": { "id": CARD }, "old": old });
		effect("updateList", list(json!({ "name": "Doing" })))
			.unwrap()
			.xpect_eq(ActionEffect::None);
		effect("updateList", list(json!({ "closed": false })))
			.unwrap()
			.xpect_eq(ActionEffect::Many);
		effect("moveListFromBoard", list(Json::Null))
			.unwrap()
			.xpect_eq(ActionEffect::Many);
		effect("commentCard", json!({}))
			.unwrap()
			.xpect_eq(ActionEffect::None);
		effect("createCard", json!({})).xpect_err();
	}
}
