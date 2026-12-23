//! [`OutlookFeed`], what arrives in one folder.
use super::folder::*;
use super::types::*;
use crate::graph::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The mail that arrives in one folder or leaves it, by two delta queries, one
/// of what was created there and one of what was deleted
/// ([Get incremental changes to messages](https://learn.microsoft.com/en-us/graph/delta-query-messages)).
///
/// One query of both would not say which of its mails arrived and which were
/// only marked, and a mark is no arrival. Asked for what was created, Graph
/// tells of marks too, and may answer one with every property there is
/// ([its delta queries](https://learn.microsoft.com/en-us/graph/delta-query-overview#resource-representation-in-the-delta-query-response)),
/// so a mail is told as arrived under one id however often it is answered, a
/// repeat being dropped by it.
#[derive(Clone)]
pub(super) struct OutlookFeed {
	pub api: GraphApi,
	pub folder: OutlookFolder,
}

/// Where each query has got to: the whole url of its next page, or of what
/// comes after its last.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct OutlookCursor {
	created: SmolStr,
	deleted: SmolStr,
	/// The mail that left last, which arrives anew where it comes back.
	#[serde(default)]
	left: Vec<SmolStr>,
}

/// A page of one query.
struct OutlookPage {
	entries: Vec<serde_json::Value>,
	/// What to ask next.
	link: SmolStr,
	/// Whether that is another page of what already happened.
	more: bool,
}

impl OutlookFeed {
	pub const RESOURCE: &'static str = "mail";
	const CREATED: &'static str = "created";
	const DELETED: &'static str = "deleted";
	/// The version of a mail's first arrival.
	const ARRIVED: &'static str = "arrived";
	/// The most mail that left a cursor remembers.
	const LEFT: usize = 50;
	/// The most a page may hold.
	const PAGE: usize = 1_000;

	async fn page(&self, request: Request) -> Result<OutlookPage> {
		let page = self
			.api
			.read::<GraphPage<serde_json::Value>>(
				"list changes",
				GraphApi::with_page_size(request, Self::PAGE),
			)
			.await?;
		let more = page.next.is_some();
		let link = page.next.or(page.delta).ok_or_else(|| {
			bevyhow!(
				"a page of a folder's changes names neither its next nor \
				 where to go on from, so there is no reading on"
			)
		})?;
		OutlookPage {
			entries: page.value,
			link,
			more,
		}
		.xok()
	}

	/// Where the query of `change_type` goes on from now. Graph has no way to
	/// ask but to read its first round to the end, which is of everything in
	/// the folder.
	async fn latest(&self, change_type: &'static str) -> Result<SmolStr> {
		let mut request = Request::get(self.folder.path(["messages", "delta"]))
			.with_param("changeType", change_type)
			.with_param("$select", "receivedDateTime");
		loop {
			let page = self.page(request).await?;
			match page.more {
				true => request = GraphApi::follow(&page.link)?,
				false => return page.link.xok(),
			}
		}
	}

	/// What a page of each query comes to, `step` naming the pair of them and
	/// `gone` the mail that left before. An entry that will not read is told as
	/// that, under what id it has.
	///
	/// A query is told of marks and removals whichever it asks for, so an entry
	/// of the other kind is passed over.
	async fn changes(
		&self,
		created: Vec<serde_json::Value>,
		deleted: Vec<serde_json::Value>,
		step: &str,
		gone: &mut Vec<SmolStr>,
	) -> Result<Vec<Change>> {
		// 1. each query's own
		let mut changes = Vec::new();
		let mut read = |entries: Vec<serde_json::Value>| {
			let mut found = Vec::new();
			for entry in entries {
				let id = entry.get("id").and_then(|id| id.as_str());
				let id = SmolStr::new(id.unwrap_or(step));
				match serde_json::from_value::<OutlookChange>(entry) {
					Ok(entry) => found.push(entry),
					Err(err) => changes.push(Change::unread(
						Self::RESOURCE,
						id,
						format!(
							"a {:?} error in an entry of the folder's changes",
							err.classify()
						),
					)),
				}
			}
			found
		};
		let mut arrived = read(created)
			.into_iter()
			.filter(|entry| {
				entry.removed.is_none() && entry.received_date_time.is_some()
			})
			.map(|entry| entry.id)
			.collect::<Vec<_>>();
		let mut left = read(deleted)
			.into_iter()
			.filter(|entry| entry.removed.is_some())
			.map(|entry| entry.id)
			.collect::<Vec<_>>();
		gone.extend(left.iter().cloned());
		// 2. one in both came and went, in an order neither says
		for id in arrived.clone() {
			if left.contains(&id) {
				match self.is_here(&id).await? {
					true => left.retain(|other| *other != id),
					false => arrived.retain(|other| *other != id),
				}
			}
		}
		// 3. as changes, the same however often this step is read again
		changes.extend(arrived.into_iter().map(|id| {
			let is_back = gone.contains(&id);
			gone.retain(|other| *other != id);
			let version = if is_back { step } else { Self::ARRIVED };
			Change::changed(Self::RESOURCE, id, version)
		}));
		gone.drain(..gone.len().saturating_sub(Self::LEFT));
		changes.extend(left.into_iter().map(|id| Change {
			id: format!("{id}@{step}/removed").into(),
			resource: Self::RESOURCE.into(),
			event: ChangeEvent::Removed { item: id },
			body: None,
		}));
		changes.xok()
	}

	/// Whether the mail is in the folder now.
	async fn is_here(&self, id: &str) -> Result<bool> {
		let request = Request::get(GraphApi::me(["messages", id]))
			.with_param("$select", "id,parentFolderId");
		let mail = self.api.find::<OutlookMessage>("get mail", request).await?;
		match mail.and_then(|mail| mail.parent_folder_id) {
			Some(place) => (place == self.folder.id(&self.api).await?).xok(),
			None => false.xok(),
		}
	}
}

impl OutlookCursor {
	fn parse(cursor: &ChangeCursor) -> Result<Self> {
		serde_json::from_str::<Self>(cursor.as_str())?.xok()
	}
	fn cursor(&self) -> Result<ChangeCursor> {
		ChangeCursor::new(serde_json::to_string(self)?).xok()
	}
}

impl ProductProvider for OutlookFeed {
	fn id(&self) -> &'static str { "outlook" }
	fn describe(&self) -> String {
		format!("outlook mail in {}", self.folder.name())
	}
}

impl ChangeFeedProvider for OutlookFeed {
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
	/// The folder's own id, which is of no other mailbox.
	fn scope(&self) -> Reply<SmolStr> {
		let this = self.clone();
		Box::pin(async move { this.folder.id(&this.api).await })
	}
	fn interval(&self) -> Duration { Duration::from_secs(60) }

	fn start(&self) -> Reply<ChangeCursor> {
		let this = self.clone();
		Box::pin(async move {
			OutlookCursor {
				created: this.latest(Self::CREATED).await?,
				deleted: this.latest(Self::DELETED).await?,
				left: default(),
			}
			.cursor()
		})
	}

	/// A page of each query. One whose token lapsed is refused as
	/// [`CursorExpired`](ApiFailureKind::CursorExpired)
	/// ([Delta query](https://learn.microsoft.com/en-us/graph/delta-query-overview#synchronization-reset)).
	fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
		let this = self.clone();
		Box::pin(async move {
			let from = OutlookCursor::parse(&cursor)?;
			let created = this.page(GraphApi::follow(&from.created)?).await?;
			let deleted = this.page(GraphApi::follow(&from.deleted)?).await?;
			let step = digest_ext::stable_id(cursor.as_str().as_bytes());
			let mut left = from.left;
			ChangePoll::Changes {
				changes: this
					.changes(created.entries, deleted.entries, &step, &mut left)
					.await?,
				more: created.more || deleted.more,
				cursor: OutlookCursor {
					created: created.link,
					deleted: deleted.link,
					left,
				}
				.cursor()?,
			}
			.xok()
		})
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<SmolStr>> {
		let this = self.clone();
		Box::pin(async move {
			let request = match page {
				Some(page) => GraphApi::follow(page.as_str())?,
				None => Request::get(this.folder.path(["messages"]))
					.with_param("$select", "id")
					.with_param("$top", &Self::PAGE.to_string()),
			};
			let found = this
				.api
				.read::<GraphPage<GraphId>>("list mail", request)
				.await?;
			Paged {
				items: found.value.into_iter().map(|mail| mail.id).collect(),
				next: found.next.map(PageCursor::new),
			}
			.xok()
		})
	}
}
