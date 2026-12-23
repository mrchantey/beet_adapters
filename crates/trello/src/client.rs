//! [`TrelloClient`], the REST API as one account asks it.
use crate::due::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// What [`Trello`] asks through, shared by its contract, its feeds and its
/// hook.
#[derive(Debug, Clone)]
pub(crate) struct TrelloClient {
	pub api: ApiClient,
	/// The account's name, for describing it.
	pub account: SmolStr,
	/// How a day is kept.
	pub days: DueDay,
}

impl ProductProvider for TrelloClient {
	fn id(&self) -> &'static str { Trello::ID }
	fn describe(&self) -> String { format!("trello as `{}`", self.account) }
}

impl TrelloClient {
	/// The most of anything a page holds, by
	/// [paging](https://developer.atlassian.com/cloud/trello/guides/rest-api/api-introduction/#paging).
	pub const PAGE: usize = 1_000;

	/// An address, each segment escaped.
	pub fn path(segments: &[&str]) -> Result<Url> {
		let mut segments = segments.iter();
		let first = segments.next().copied().unwrap_or_default();
		segments
			.fold(Url::parse(first)?, |url, segment| url.push(*segment))
			.xok()
	}

	/// A `before` that leaves out nothing made in the second `id` was: Trello
	/// goes by the time in an id, and what copying a board makes shares one.
	/// Whoever asks drops what it has had.
	pub fn before(id: &str) -> Result<String> {
		(TrelloId::made(id)? + Duration::from_secs(1))
			.format_iso8601_secs()
			.xok()
	}

	/// `None` for what is not there.
	pub fn found<T>(answer: Result<T>) -> Result<Option<T>> {
		match answer {
			Err(err)
				if err.downcast_ref::<ApiError>().is_some_and(|err| {
					err.failure.kind == ApiFailureKind::NotFound
				}) =>
			{
				None.xok()
			}
			answer => answer.map(Some),
		}
	}

	/// The lists of a board in its order, those archived among them where
	/// `filter` is `all`.
	pub async fn lists(
		&self,
		board: &str,
		filter: &str,
	) -> Result<Vec<WireList>> {
		let request = Request::get(Self::path(&["boards", board, "lists"])?)
			.with_param("filter", filter)
			.with_param("fields", WireList::FIELDS);
		let mut lists = self
			.api
			.send("list lists", request, Resend::Safe)
			.await?
			.json::<Vec<WireList>>()?;
		lists.sort_by(|a, b| a.pos.total_cmp(&b.pos));
		lists.xok()
	}

	pub async fn members(&self, board: &str) -> Result<Vec<WireMember>> {
		let request = Request::get(Self::path(&["boards", board, "members"])?)
			.with_param("fields", WireMember::FIELDS);
		self.api
			.send("list members", request, Resend::Safe)
			.await?
			.json()
	}

	/// A page of the cards seen on a board, the last made first, those that
	/// are no tasks left out.
	///
	/// A card on an archived list is seen no more, though it is not archived
	/// itself.
	pub async fn cards(
		&self,
		board: &str,
		page: Option<&PageCursor>,
	) -> Result<Paged<WireCard>> {
		let mut request =
			Request::get(Self::path(&["boards", board, "cards", "visible"])?)
				.with_param("limit", &Self::PAGE.to_string())
				.with_param("sort", "-id")
				.with_param("fields", WireCard::FIELDS)
				.with_param("members", "true")
				.with_param("member_fields", WireMember::FIELDS);
		if let Some(last) = page {
			request =
				request.with_param("before", &Self::before(last.as_str())?);
		}
		let mut cards = self
			.api
			.send("list cards", request, Resend::Safe)
			.await?
			.json::<Vec<WireCard>>()?;
		let is_full = cards.len() >= Self::PAGE;
		cards.retain(|card| {
			page.is_none_or(|last| card.id.as_str() < last.as_str())
		});
		let next = match is_full {
			false => None,
			true => {
				let last = cards.iter().map(|card| &card.id).min();
				let last = last.ok_or_else(|| {
					bevyhow!(
						"over {} cards of the board `{board}` were made in one \
						 second, and Trello lists no further than that",
						Self::PAGE
					)
				})?;
				PageCursor::new(last.clone()).xsome()
			}
		};
		Paged {
			items: cards.into_iter().filter(WireCard::is_task).collect(),
			next,
		}
		.xok()
	}

	/// A card with its list and its members, wherever it is.
	pub async fn card(&self, id: &str) -> Result<Option<WireCard>> {
		let request = Request::get(Self::path(&["cards", id])?)
			.with_param("fields", WireCard::WHOLE_FIELDS)
			.with_param("members", "true")
			.with_param("member_fields", WireMember::FIELDS)
			.with_param("list", "true");
		let answer = self.api.send("read card", request, Resend::Safe).await;
		match Self::found(answer)? {
			Some(response) => response.json::<WireCard>()?.xsome().xok(),
			None => None.xok(),
		}
	}

	/// The card of a task a board shows, `None` for one archived, moved to
	/// another board or no task at all.
	pub async fn shown(&self, task: &TaskRef) -> Result<Option<WireCard>> {
		let is_shown = |card: &WireCard| {
			card.is_task()
				&& !card.closed
				&& !card.list.as_ref().is_some_and(|list| list.closed)
				&& card.id_board == task.board().as_str()
		};
		self.card(task.id().as_str()).await?.filter(is_shown).xok()
	}

	/// Set `fields` of a card, which lands on the same card however often it
	/// is asked.
	pub async fn set(
		&self,
		action: &str,
		card: &str,
		fields: &serde_json::Value,
	) -> Result {
		let request = Request::put(Self::path(&["cards", card])?)
			.with_json_body(fields)?;
		self.api.send(action, request, Resend::Safe).await?;
		OK
	}

	/// `card` as a task, `lists` and `members` holding those it names.
	pub fn task(
		&self,
		card: &WireCard,
		lists: &[WireList],
		members: &[WireMember],
	) -> Result<TrackedTask> {
		let assignees = card
			.id_members
			.iter()
			.map(|id| match members.iter().find(|member| member.id == *id) {
				Some(member) => member.assignee(),
				// one who has left is still theirs
				None => TaskAssignee {
					id: AssigneeId::parse(id)?,
					name: id.clone(),
					kind: AssigneeKind::Person,
				}
				.xok(),
			})
			.collect::<Result<Vec<_>>>()?;
		let due = match &card.due {
			Some(due) => self.days.read(WireTime::read(due)?)?.xsome(),
			None => None,
		};
		TrackedTask {
			task: card.task()?,
			title: card.name.clone(),
			status: lists
				.iter()
				.find(|list| list.id == card.id_list)
				.map(WireList::status)
				.transpose()?,
			done: card.due_complete,
			due,
			assignees,
			modified: card.modified()?,
			url: card.url.clone(),
		}
		.xok()
	}

	/// A card that came with its list and its members, as a task.
	pub fn whole_task(&self, card: &WireCard) -> Result<TrackedTask> {
		self.task(card, card.list.as_slice(), &card.members)
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn goes_on_from_the_same_second() {
		// made at 2026-01-01T00:00:00Z
		TrelloClient::before("6955b9009f1c2a0011223344")
			.unwrap()
			.xpect_eq("2026-01-01T00:00:01Z");
		TrelloClient::before("nqPiDKmw").xpect_err();
	}

	#[beet::test]
	fn escapes_a_segment() {
		TrelloClient::path(&["cards", "../members/me"])
			.unwrap()
			.to_string()
			.xnot()
			.xpect_contains("/members/me");
	}
}
