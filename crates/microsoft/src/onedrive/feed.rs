//! [`OneDriveFeed`], what changes in a drive.
use super::link::*;
use super::product::*;
use super::types::*;
use crate::graph::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

/// The files and folders that change anywhere in the drive, by a delta query of
/// its root
/// ([driveItem: delta](https://learn.microsoft.com/en-us/graph/api/driveitem-delta)).
#[derive(Clone)]
pub(super) struct OneDriveFeed {
	pub link: DriveLink,
}

impl OneDriveFeed {
	pub const RESOURCE: &'static str = "files";

	/// The delta query of the whole drive, which begins with all there is
	/// unless told where to.
	async fn begin(&self) -> Result<Request> {
		let path = self.link.folder(&FileFolder::Root).await?.push("delta");
		Request::get(path)
			.with_param("$select", DriveChange::FIELDS)
			.xok()
	}

	/// A page of what changed, without the folders above it, which are else
	/// told beside it.
	async fn page(&self, request: Request) -> Result<GraphPage<Json>> {
		let request = request.with_header_raw("deltaExcludeParent", "true");
		self.link.api.read("list changes", request).await
	}

	/// None for the root, which is no file of the person's.
	fn change(change: Json, step: &str) -> Option<Change> {
		let id = change.get("id").and_then(Json::as_str).unwrap_or(step);
		let id = SmolStr::new(id);
		let change = match serde_json::from_value::<DriveChange>(change) {
			Ok(change) => change,
			Err(err) => {
				return Change::unread(
					Self::RESOURCE,
					id,
					format!("a {:?} error in a change", err.classify()),
				)
				.xsome();
			}
		};
		if change.root.is_some() {
			return None;
		}
		let version = change.version().map_or(step, SmolStr::as_str);
		match change.deleted.is_some() {
			true => Change {
				id: format!("{id}@{version}/removed").into(),
				resource: Self::RESOURCE.into(),
				event: ChangeEvent::Removed { item: id },
				body: None,
			},
			false => Change::changed(Self::RESOURCE, id, version),
		}
		.xsome()
	}
}

impl ProductProvider for OneDriveFeed {
	fn id(&self) -> &'static str { OneDrive::ID }
	fn describe(&self) -> String {
		format!("changes of {}", self.link.describe())
	}
}

impl ChangeFeedProvider for OneDriveFeed {
	fn lacks(&self, ability: ChangeAbility) -> Option<&'static str> {
		match ability {
			ChangeAbility::Acknowledges => Some("a cursor is all it keeps"),
			ChangeAbility::Waits => Some(
				"a query is answered at once: its socket is what says that \
				 something changed",
			),
			ChangeAbility::Removals
			| ChangeAbility::Lists
			| ChangeAbility::PollsBesideHook => None,
		}
	}
	fn resource(&self) -> SmolStr { Self::RESOURCE.into() }

	/// The drive's own id, the same for whoever asks.
	fn scope(&self) -> Reply<SmolStr> {
		let link = self.link.clone();
		Box::pin(async move {
			let request =
				Request::get(link.drive().await?).with_param("$select", "id");
			link.api
				.read::<GraphId>("get drive", request)
				.await?
				.id
				.xok()
		})
	}
	fn interval(&self) -> Duration { Duration::from_secs(5 * 60) }

	fn start(&self) -> Reply<ChangeCursor> {
		let this = self.clone();
		Box::pin(async move {
			let request = this.begin().await?.with_param("token", "latest");
			let page = this.page(request).await?;
			page.delta
				.or(page.next)
				.map(ChangeCursor::new)
				.ok_or_else(|| {
					bevyhow!("OneDrive does not say where its changes are now")
				})
		})
	}

	fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
		let this = self.clone();
		Box::pin(async move {
			let request = GraphApi::follow(cursor.as_str())?;
			let page = this.page(request).await?;
			let more = page.next.is_some();
			let Some(next) = page.next.or(page.delta) else {
				bevybail!(
					"the last page of changes says nothing to read on from"
				);
			};
			// one may be told more than once, as it is now the last time
			let step = digest_ext::stable_id(cursor.as_str().as_bytes());
			ChangePoll::Changes {
				changes: page
					.value
					.into_iter()
					.filter_map(|change| Self::change(change, &step))
					.collect(),
				cursor: ChangeCursor::new(next),
				more,
			}
			.xok()
		})
	}

	/// By a delta query too, the one way sure to give every item.
	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<SmolStr>> {
		let this = self.clone();
		Box::pin(async move {
			let request = match page {
				Some(page) => GraphApi::follow(page.as_str())?,
				None => this.begin().await?,
			};
			let page = this.page(request).await?;
			Paged {
				items: page
					.value
					.into_iter()
					.map(serde_json::from_value::<DriveChange>)
					.collect::<Result<Vec<_>, _>>()?
					.into_iter()
					.filter(|item| {
						item.root.is_none() && item.deleted.is_none()
					})
					.map(|item| item.id)
					.collect(),
				next: page.next.map(PageCursor::new),
			}
			.xok()
		})
	}
}
