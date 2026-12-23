//! [`GmailFeed`], what arrives in one folder.
use super::api::*;
use super::folder::*;
use super::search::*;
use super::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The mail that arrives in one folder or leaves it, by the mailbox's history
/// ([Synchronize](https://developers.google.com/workspace/gmail/api/guides/sync)).
/// A mark set or taken off is no arrival, so is not told, nor is what comes and
/// goes between two polls.
#[derive(Clone)]
pub(super) struct GmailFeed {
	pub api: GmailApi,
	pub folder: GmailFolder,
}

impl GmailFeed {
	const RESOURCE: &'static str = "mail";
	/// The most a page of ids may hold.
	const PAGE: usize = 500;
	/// The records on a page of history. Each mail one names may have to be
	/// read, at 20 of the 6,000 quota units a minute holds, so a page of the
	/// 500 there may be could never be read whole
	/// ([Quotas](https://developers.google.com/workspace/gmail/api/reference/quota)).
	const RECORDS: usize = 100;

	async fn profile(&self) -> Result<GmailProfile> {
		self.api
			.read("get profile", Request::get(GmailApi::path(["profile"])))
			.await
	}

	/// What `history` comes to for the folder: each mail that is in it now and
	/// was not, or was and is not. A record that will not read is told as that,
	/// under what id it has.
	///
	/// A record's mail typically holds its id and thread alone
	/// ([history.list](https://developers.google.com/workspace/gmail/api/reference/rest/v1/users.history/list)),
	/// so where it has no labels they are read as they now stand, and what was
	/// before is worked back from there.
	async fn changes(
		&self,
		history: Vec<serde_json::Value>,
	) -> Result<Vec<Change>> {
		// 1. each mail named, and what was done to it
		let mut changes = Vec::new();
		let mut mails = Vec::<GmailChanged>::new();
		for record in history {
			let id = record.get("id").and_then(|id| id.as_str());
			let id = SmolStr::new(id.unwrap_or("history"));
			match serde_json::from_value::<GmailHistory>(record) {
				Ok(record) => GmailChanged::add(&mut mails, record),
				Err(err) => changes.push(Change::unread(
					Self::RESOURCE,
					id,
					format!(
						"a {:?} error in a record of the mailbox's history",
						err.classify()
					),
				)),
			}
		}
		// 2. where that leaves it
		let reads = mails.into_iter().map(|mail| self.change(mail));
		let told =
			async_ext::try_join_all_bounded(GmailApi::AT_ONCE, reads).await?;
		changes.extend(told.into_iter().flatten());
		changes.xok()
	}

	/// What was done to `mail` comes to, `None` for nothing.
	async fn change(&self, mail: GmailChanged) -> Result<Option<Change>> {
		let is_deleted = matches!(mail.steps.last(), Some(GmailStep::Deleted));
		let labels = match mail.labels {
			Some(labels) => labels.xsome(),
			None if is_deleted => None,
			None => {
				let path = GmailApi::path(["messages", mail.id.as_str()]);
				let request =
					Request::get(path).with_param("format", "minimal");
				self.api
					.find::<GmailMessage>("get mail", request)
					.await?
					.map(|mail| mail.label_ids.unwrap_or_default())
			}
		};
		let is_in = !is_deleted
			&& labels
				.as_ref()
				.is_some_and(|labels| self.folder.holds(labels));
		let was_in = !matches!(mail.steps.first(), Some(GmailStep::Arrived))
			&& match labels {
				Some(labels) => {
					self.folder.holds(&GmailStep::undo(labels, &mail.steps))
				}
				// deleted with nothing said of where from, so perhaps here. One
				// deleted since is told by a later record
				None => is_deleted,
			};
		let GmailChanged { id, record, .. } = mail;
		match (was_in, is_in) {
			(false, true) => {
				Change::changed(Self::RESOURCE, id, record).xsome()
			}
			(true, false) => Change {
				id: format!("{id}@{record}/removed").into(),
				resource: Self::RESOURCE.into(),
				event: ChangeEvent::Removed { item: id },
				body: None,
			}
			.xsome(),
			_ => None,
		}
		.xok()
	}
}

/// What a page of history did to one mail.
struct GmailChanged {
	id: SmolStr,
	/// The last record naming it.
	record: SmolStr,
	/// Its labels after that, where the record gives them.
	labels: Option<Vec<SmolStr>>,
	/// The oldest first.
	steps: Vec<GmailStep>,
}

enum GmailStep {
	/// New to the mailbox.
	Arrived,
	Labeled(Vec<SmolStr>),
	Unlabeled(Vec<SmolStr>),
	Deleted,
}

impl GmailChanged {
	/// Add what `record` did to the mail it names.
	fn add(mails: &mut Vec<Self>, record: GmailHistory) {
		let steps = record
			.messages_added
			.into_iter()
			.map(|change| (change.message, GmailStep::Arrived))
			.chain(record.labels_added.into_iter().map(|change| {
				(change.message, GmailStep::Labeled(change.label_ids))
			}))
			.chain(record.labels_removed.into_iter().map(|change| {
				(change.message, GmailStep::Unlabeled(change.label_ids))
			}))
			.chain(
				record
					.messages_deleted
					.into_iter()
					.map(|change| (change.message, GmailStep::Deleted)),
			);
		for (message, step) in steps {
			let place = mails.iter().position(|mail| mail.id == message.id);
			let place = place.unwrap_or_else(|| {
				mails.push(Self {
					id: message.id,
					record: default(),
					labels: None,
					steps: Vec::new(),
				});
				mails.len() - 1
			});
			let mail = &mut mails[place];
			mail.record = record.id.clone();
			mail.labels = message.label_ids;
			mail.steps.push(step);
		}
	}
}

impl GmailStep {
	/// The labels there were before `steps` left `labels`.
	fn undo(mut labels: Vec<SmolStr>, steps: &[Self]) -> Vec<SmolStr> {
		for step in steps.iter().rev() {
			match step {
				Self::Labeled(added) => {
					labels.retain(|label| !added.contains(label));
				}
				Self::Unlabeled(removed) => {
					labels.retain(|label| !removed.contains(label));
					labels.extend(removed.iter().cloned());
				}
				Self::Arrived | Self::Deleted => {}
			}
		}
		labels
	}
}

impl ProductProvider for GmailFeed {
	fn id(&self) -> &'static str { "gmail" }
	fn describe(&self) -> String {
		format!(
			"gmail mail in {}",
			self.folder.label().unwrap_or(GmailFolder::ARCHIVE)
		)
	}
}

impl ChangeFeedProvider for GmailFeed {
	fn lacks(&self, ability: ChangeAbility) -> Option<&'static str> {
		match ability {
			ChangeAbility::Acknowledges => Some("a cursor is all it keeps"),
			ChangeAbility::Waits => Some(
				"it pushes to a Cloud Pub/Sub topic of the client's own \
				 project alone, and advises polling for a user's device",
			),
			ChangeAbility::Removals
			| ChangeAbility::Lists
			| ChangeAbility::PollsBesideHook => None,
		}
	}
	fn resource(&self) -> SmolStr { Self::RESOURCE.into() }
	/// The mailbox's address and the folder.
	fn scope(&self) -> Reply<SmolStr> {
		let this = self.clone();
		Box::pin(async move {
			let folder = this.folder.label().unwrap_or(GmailFolder::ARCHIVE);
			let address = this.profile().await?.email_address;
			SmolStr::from(format!("{address}/{folder}")).xok()
		})
	}
	fn interval(&self) -> Duration { Duration::from_secs(60) }
	fn start(&self) -> Reply<ChangeCursor> {
		let this = self.clone();
		Box::pin(async move {
			ChangeCursor::new(this.profile().await?.history_id).xok()
		})
	}

	/// One page of the whole mailbox's, the oldest first
	/// ([history.list](https://developers.google.com/workspace/gmail/api/reference/rest/v1/users.history/list)).
	/// It is not asked for the folder's alone, since a mail that left has the
	/// folder's label no more.
	fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
		let this = self.clone();
		Box::pin(async move {
			// 1. a page with something on it, else the last
			let mut token = None::<SmolStr>;
			let page = loop {
				let mut request = Request::get(GmailApi::path(["history"]))
					.with_param("startHistoryId", cursor.as_str())
					.with_param("maxResults", &Self::RECORDS.to_string());
				if let Some(token) = &token {
					request = request.with_param("pageToken", token);
				}
				let found = this
					.api
					.find::<GmailHistoryPage>("list history", request)
					.await?;
				let Some(page) = found else {
					// it answers so for a cursor out of date
					return ChangePoll::Expired.xok();
				};
				match page.next_page_token.clone() {
					Some(next) if page.history.is_empty() => {
						token = Some(next);
					}
					_ => break page,
				}
			};
			// 2. on from its last record, or from now where it is the last page
			let last = page
				.history
				.last()
				.and_then(|record| record.get("id")?.as_str())
				.map(SmolStr::new);
			let more = page.next_page_token.is_some();
			let cursor = match (more, last) {
				(true, Some(last)) => last,
				(true, None) => bevybail!(
					"a page of the mailbox's history ends in a record with no \
					 id, so there is no reading on from it"
				),
				(false, _) => page.history_id,
			};
			// 3. what it says of the folder
			ChangePoll::Changes {
				changes: this.changes(page.history).await?,
				cursor: ChangeCursor::new(cursor),
				more,
			}
			.xok()
		})
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<SmolStr>> {
		let this = self.clone();
		Box::pin(async move {
			let search = GmailSearch::of(&this.folder);
			let found =
				this.api.list(&search, page.as_ref(), Self::PAGE).await?;
			Paged {
				items: found.messages.into_iter().map(|mail| mail.id).collect(),
				next: found.next_page_token.map(PageCursor::new),
			}
			.xok()
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn feed() -> GmailFeed {
		GmailFeed {
			api: GmailApi::new(ApiClient::new(
				"gmail",
				Url::parse("https://gmail.googleapis.com/").unwrap(),
				std::sync::Arc::new(NoAuth),
				StatusReader,
			)),
			folder: GmailFolder::Label("INBOX".into()),
		}
	}

	/// One record that will not read stops no other, and is not quoted.
	#[beet::test]
	async fn parks_what_will_not_read() {
		let changes = feed()
			.changes(vec![
				serde_json::json!({
					"id": "7", "messagesAdded": [{"message": "Dear Ann"}],
				}),
				serde_json::json!({"id": "9", "messagesAdded": [{"message": {
					"id": "18c0", "threadId": "18c0", "labelIds": ["INBOX"],
				}}]}),
			])
			.await
			.unwrap();
		let ChangeEvent::Unread { item, error } = &changes[0].event else {
			panic!("{changes:?}");
		};
		item.as_str().xpect_eq("7");
		error.contains("Ann").xpect_false();
		changes[1].id.as_str().xpect_eq("18c0@9");
	}

	/// A mail in and out within a page is no news.
	#[beet::test]
	async fn tells_what_a_page_comes_to() {
		let labeled = |kind: &str, id: &str, now: &[&str], by: &[&str]| {
			serde_json::json!({"id": id, kind: [{
				"message": {"id": "18c0", "labelIds": now}, "labelIds": by,
			}]})
		};
		feed()
			.changes(vec![
				labeled("labelsAdded", "3", &["INBOX", "TRASH"], &["TRASH"]),
				labeled("labelsRemoved", "5", &["TRASH"], &["INBOX"]),
			])
			.await
			.unwrap()
			.xpect_eq(vec![Change {
				id: "18c0@5/removed".into(),
				resource: "mail".into(),
				event: ChangeEvent::Removed {
					item: "18c0".into(),
				},
				body: None,
			}]);
		feed()
			.changes(vec![
				labeled("labelsRemoved", "3", &[], &["INBOX"]),
				labeled("labelsAdded", "5", &["INBOX"], &["INBOX"]),
			])
			.await
			.unwrap()
			.is_empty()
			.xpect_true();
	}
}
