//! [`DropboxFeed`], what changes in a Dropbox.
use crate::client::*;
use crate::prelude::*;
use crate::types::*;
use beet::exports::futures_lite::future;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

/// The files and folders that change anywhere in a Dropbox, by the cursor of a
/// listing of all there is
/// ([Detecting changes](https://docs.dropboxapi.com/dropbox-api/docs/detecting-changes)).
#[derive(Clone)]
pub(crate) struct DropboxFeed {
	pub client: DropboxClient,
	/// When Dropbox next wants to be waited on.
	rests_until: Arc<Mutex<Timestamp>>,
}

impl DropboxFeed {
	pub const RESOURCE: &'static str = "files";
	/// As much as one wait may take.
	const PATIENCE: Duration = Duration::from_secs(55);

	pub fn new(client: DropboxClient) -> Self {
		Self {
			client,
			rests_until: Arc::new(Mutex::new(Timestamp::UNIX_EPOCH)),
		}
	}

	fn everything() -> Json {
		json!({ "path": "", "recursive": true, "limit": 2000 })
	}

	fn rests_until(&self) -> std::sync::MutexGuard<'_, Timestamp> {
		self.rests_until
			.lock()
			.unwrap_or_else(PoisonError::into_inner)
	}

	/// The id of the file that was at `path`, by its
	/// [revisions](https://docs.dropboxapi.com/dropbox-api/api-reference/user-endpoints/files/list-revisions),
	/// where it is gone and not moved. `None` for a folder, which has none.
	async fn removed(
		&self,
		path: SmolStr,
		present: &[SmolStr],
	) -> Result<Option<SmolStr>> {
		let route = "files/list_revisions";
		let arg = json!({ "path": path, "mode": "path", "limit": 1 });
		let revisions = self
			.client
			.read::<WireRevisions>("read revisions", route, arg)
			.await;
		let id = match revisions {
			Ok(revisions) if revisions.is_deleted => revisions
				.entries
				.into_iter()
				.next()
				.map(|file| file.id)
				.filter(|id| !present.contains(id)),
			// another took its place, which is told of by its own id
			Ok(_) => None,
			Err(err)
				if DropboxClient::is(&err, ApiFailureKind::NotFound)
					|| DropboxClient::is(&err, ApiFailureKind::Invalid) =>
			{
				None
			}
			Err(err) => return Err(err),
		};
		match id {
			Some(id) if self.client.find(&id).await?.is_none() => {
				id.xsome().xok()
			}
			_ => None.xok(),
		}
	}
}

impl ProductProvider for DropboxFeed {
	fn id(&self) -> &'static str { Dropbox::ID }
	fn describe(&self) -> String {
		format!("changes of {}", self.client.describe())
	}
}

impl ChangeFeedProvider for DropboxFeed {
	fn lacks(&self, ability: ChangeAbility) -> Option<&'static str> {
		match ability {
			ChangeAbility::Removals => Some(
				"what is removed is told by its path and by no id: that of a \
				 file is found by its revisions, and a folder has none, nor is \
				 what it held told",
			),
			ChangeAbility::Acknowledges => Some("a cursor is all it keeps"),
			ChangeAbility::Lists
			| ChangeAbility::Waits
			| ChangeAbility::PollsBesideHook => None,
		}
	}
	fn resource(&self) -> SmolStr { Self::RESOURCE.into() }

	fn scope(&self) -> Reply<SmolStr> {
		let client = self.client.clone();
		Box::pin(async move { client.scope().await })
	}
	fn interval(&self) -> Duration { Duration::from_secs(5 * 60) }

	fn start(&self) -> Reply<ChangeCursor> {
		let client = self.client.clone();
		Box::pin(async move {
			let route = "files/list_folder/get_latest_cursor";
			client
				.read::<WireCursor>("start changes", route, Self::everything())
				.await?
				.cursor
				.xmap(ChangeCursor::new)
				.xok()
		})
	}

	fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
		let this = self.clone();
		Box::pin(async move {
			let page = this
				.client
				.read::<WireList<Json>>(
					"list changes",
					"files/list_folder/continue",
					json!({ "cursor": cursor.as_str() }),
				)
				.await?;
			// a file renamed keeps its version and one may be told of more than
			// once, so a change is told from the last by where it was read
			let step = digest_ext::stable_id(cursor.as_str().as_bytes());
			// 1. what is there, each as it is now
			let (mut changes, mut gone) = (Vec::new(), Vec::new());
			for entry in page.entries {
				let id = entry.get("id").and_then(Json::as_str);
				let id = SmolStr::new(id.unwrap_or(&step));
				match serde_json::from_value::<WireItem>(entry) {
					Ok(WireItem::Deleted { path_lower }) => {
						gone.extend(path_lower)
					}
					Ok(item) => changes.extend(item.id().map(|id| {
						Change::changed(Self::RESOURCE, id.clone(), &step)
					})),
					Err(err) => changes.push(Change::unread(
						Self::RESOURCE,
						id,
						format!("a {:?} error in a change", err.classify()),
					)),
				}
			}
			// 2. what is not
			let present = changes
				.iter()
				.filter_map(|change| change.event.item().cloned())
				.collect::<Vec<_>>();
			let removed =
				gone.into_iter().map(|path| this.removed(path, &present));
			let removed = async_ext::try_join_all_bounded(
				DropboxClient::AT_ONCE,
				removed,
			)
			.await?;
			changes.extend(removed.into_iter().flatten().map(|item| Change {
				id: format!("{item}@{step}/removed").into(),
				resource: Self::RESOURCE.into(),
				event: ChangeEvent::Removed { item },
				body: None,
			}));
			ChangePoll::Changes {
				changes,
				cursor: ChangeCursor::new(page.cursor),
				more: page.has_more,
			}
			.xok()
		})
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<SmolStr>> {
		let client = self.client.clone();
		Box::pin(async move {
			let (route, arg) = match page {
				Some(page) => (
					"files/list_folder/continue",
					json!({ "cursor": page.as_str() }),
				),
				None => ("files/list_folder", Self::everything()),
			};
			let page = client
				.read::<WireList<WireItem>>("list files", route, arg)
				.await?;
			Paged {
				items: page
					.entries
					.iter()
					.filter_map(WireItem::id)
					.cloned()
					.collect(),
				next: page.has_more.then(|| PageCursor::new(page.cursor)),
			}
			.xok()
		})
	}

	/// By [longpoll](https://docs.dropboxapi.com/dropbox-api/api-reference/user-endpoints/files/list-folder-longpoll),
	/// left early where it holds on for longer than a feed waits.
	fn wait(&self, cursor: ChangeCursor) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let waited = async {
				// 1. as long as it last said to leave it alone
				let now = Timestamp::now().millis();
				let rest = this.rests_until().millis() - now;
				if let Ok(rest @ 1..) = u64::try_from(rest) {
					DropboxClient::sleep(Duration::from_millis(rest)).await;
				}
				// 2. then until something changed
				let waited = match this.client.wait(cursor.as_str()).await {
					Ok(waited) => waited,
					// for the next poll to say
					Err(err)
						if DropboxClient::is(
							&err,
							ApiFailureKind::CursorExpired,
						) =>
					{
						return OK;
					}
					Err(err) => return Err(err),
				};
				if let Some(backoff) = waited.backoff {
					*this.rests_until() =
						Timestamp::now() + Duration::from_secs(backoff);
				}
				OK
			};
			let patience = async {
				DropboxClient::sleep(Self::PATIENCE).await;
				OK
			};
			future::or(waited, patience).await
		})
	}
}
