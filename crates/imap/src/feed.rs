//! [`ImapFeed`], what arrives in one folder and what leaves it.
use crate::api::*;
use crate::command::*;
use crate::folder::*;
use crate::ids::*;
use crate::reply::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Every mail of a folder is counted each time and compared with what was
/// there before, which every server can answer in one short line.
#[derive(Clone)]
pub(crate) struct ImapFeed {
	pub api: ImapApi,
	pub folder: FolderRef,
	/// Whose mailbox it is, ie `ann@example.com at imap.example.com`.
	pub mailbox: SmolStr,
	/// How often to ask a server that cannot say when to.
	pub every: Duration,
}

/// What was in the folder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct ImapCursor {
	validity: u32,
	/// As a command names them, ie `1:17,21`.
	uids: String,
}

impl ImapFeed {
	pub const RESOURCE: &'static str = "mail";
	pub const EVERY: Duration = Duration::from_secs(55);

	async fn now(&self) -> Result<(ImapFolder, u32, UidSet)> {
		let folder = self.api.folder(&self.folder).await?;
		let command = ImapCommand::new("UID SEARCH UNDELETED");
		let (validity, uids) = self.api.search(&folder.name, command).await?;
		(folder, validity, UidSet::new(uids)).xok()
	}

	fn cursor(validity: u32, uids: &UidSet) -> Result<ChangeCursor> {
		let cursor = ImapCursor {
			validity,
			uids: uids.to_string(),
		};
		ChangeCursor::new(serde_json::to_string(&cursor)?).xok()
	}

	/// The future `Send` on every target, a js timer being polled only on the
	/// thread that made it.
	async fn sleep(duration: Duration) {
		cfg_if! {
			if #[cfg(target_arch = "wasm32")] {
				beet::exports::SendWrapper::new(time_ext::sleep(duration)).await;
			} else {
				time_ext::sleep(duration).await;
			}
		}
	}
}

impl ProductProvider for ImapFeed {
	fn id(&self) -> &'static str { "imap" }
	fn describe(&self) -> String {
		format!("the mail in `{}` of {}", self.folder, self.mailbox)
	}
}

impl ChangeFeedProvider for ImapFeed {
	fn lacks(&self, ability: ChangeAbility) -> Option<&'static str> {
		match ability {
			ChangeAbility::Acknowledges => Some("a cursor is all it keeps"),
			ChangeAbility::Removals
			| ChangeAbility::Lists
			| ChangeAbility::Waits
			| ChangeAbility::PollsBesideHook => None,
		}
	}
	fn resource(&self) -> SmolStr { Self::RESOURCE.into() }
	/// The mailbox and the folder.
	fn scope(&self) -> Reply<SmolStr> {
		let scope = format!("{}/{}", self.mailbox, self.folder);
		Box::pin(async move { SmolStr::new(scope).xok() })
	}
	fn interval(&self) -> Duration { Duration::from_secs(60) }

	fn start(&self) -> Reply<ChangeCursor> {
		let this = self.clone();
		Box::pin(async move {
			let (_, validity, uids) = this.now().await?;
			Self::cursor(validity, &uids)
		})
	}

	/// A folder numbered anew holds no mail this knows, so only listing it all
	/// again catches up.
	fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
		let this = self.clone();
		Box::pin(async move {
			let from = serde_json::from_str::<ImapCursor>(cursor.as_str())?;
			let before = UidSet::parse(&from.uids).ok_or_else(|| {
				bevyhow!("the cursor of a folder names its mails by number")
			})?;
			let (folder, validity, now) = this.now().await?;
			if validity != from.validity {
				return ChangePoll::Expired.xok();
			}
			// the same however often this step is read again
			let step = digest_ext::stable_id(cursor.as_str().as_bytes());
			let id = |uid| {
				MailPlace {
					folder: folder.name.clone(),
					validity,
					uid,
				}
				.to_string()
			};
			let arrived = now
				.uids()
				.filter(|uid| !before.contains(*uid))
				.map(|uid| Change::changed(Self::RESOURCE, id(uid), &step));
			let left =
				before.uids().filter(|uid| !now.contains(*uid)).map(|uid| {
					let item = SmolStr::new(id(uid));
					Change {
						id: format!("{item}@{step}/removed").into(),
						resource: Self::RESOURCE.into(),
						event: ChangeEvent::Removed { item },
						body: None,
					}
				});
			let changes = arrived.chain(left).collect();
			ChangePoll::last(changes, Self::cursor(validity, &now)?).xok()
		})
	}

	fn list(&self, _page: Option<PageCursor>) -> Reply<Paged<SmolStr>> {
		let this = self.clone();
		Box::pin(async move {
			let (folder, validity, now) = this.now().await?;
			Paged {
				items: now
					.uids()
					.map(|uid| MailPlace {
						folder: folder.name.clone(),
						validity,
						uid,
					})
					.map(|place| place.to_string().into())
					.collect(),
				next: None,
			}
			.xok()
		})
	}

	/// By `IDLE` ([RFC 9051](https://www.rfc-editor.org/rfc/rfc9051.html#section-6.3.13)),
	/// and by the clock where a server has none.
	fn wait(&self, _cursor: ChangeCursor) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			if !this.api.can("IDLE").await? {
				Self::sleep(this.every).await;
				return OK;
			}
			let folder = this.api.folder(&this.folder).await?;
			let job =
				ImapJob::examine(&folder.name).and(ImapCommand::new("IDLE"));
			this.api.read("wait for mail", job).await?;
			OK
		})
	}
}
