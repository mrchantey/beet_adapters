//! [`GithubRelease`], what a repository has released.
use crate::client::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct GithubRelease {
	pub id: SmolStr,
	/// Its tag, ie `v1.0.0`, which for a draft may not be made yet.
	pub tag: SmolStr,
	pub name: Option<String>,
	/// In markdown.
	pub body: Option<String>,
	/// Seen by nobody who cannot push.
	pub is_draft: bool,
	pub is_prerelease: bool,
	/// `None` for a draft.
	pub published: Option<Timestamp>,
	/// What can be downloaded with it.
	pub files: Vec<GithubReleaseFile>,
	pub url: Url,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct GithubReleaseFile {
	pub name: String,
	/// In bytes.
	pub size: u64,
	pub url: Url,
}

/// A release to make.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct NewGithubRelease {
	/// The repository, as `tasks/boards` lists it.
	pub board: TaskBoardId,
	/// Its tag, made where there is none.
	pub tag: SmolStr,
	/// The branch or commit to tag, the default branch where left out. Unused
	/// where the tag is there already.
	#[serde(default)]
	pub target: Option<SmolStr>,
	#[serde(default)]
	pub name: Option<String>,
	/// In markdown.
	#[serde(default)]
	pub body: Option<String>,
	/// Have GitHub write what changed since the last, beneath `body`.
	#[serde(default)]
	pub is_noted: bool,
	#[serde(default)]
	pub is_prerelease: bool,
	/// Publish it, rather than leave a draft for somebody to.
	#[serde(default)]
	pub is_published: bool,
}

/// By [releases](https://docs.github.com/en/rest/releases/releases).
#[derive(Deserialize)]
struct WireRelease {
	id: u64,
	tag_name: SmolStr,
	name: Option<String>,
	#[serde(default)]
	body: Option<String>,
	draft: bool,
	prerelease: bool,
	published_at: Option<SmolStr>,
	html_url: String,
	assets: Vec<WireAsset>,
}

#[derive(Deserialize)]
struct WireAsset {
	name: String,
	size: u64,
	browser_download_url: String,
}

impl WireRelease {
	fn read(self) -> Result<GithubRelease> {
		GithubRelease {
			id: self.id.to_string().into(),
			tag: self.tag_name,
			name: self.name,
			body: self.body,
			is_draft: self.draft,
			is_prerelease: self.prerelease,
			published: self
				.published_at
				.map(|published| {
					Timestamp::parse_rfc3339(&published)
						.ok_or_else(|| bevyhow!("`{published}` is no time"))
				})
				.transpose()?,
			files: self
				.assets
				.into_iter()
				.map(|asset| {
					GithubReleaseFile {
						url: Url::parse(&asset.browser_download_url)?,
						name: asset.name,
						size: asset.size,
					}
					.xok()
				})
				.collect::<Result<_>>()?,
			url: Url::parse(&self.html_url)?,
		}
		.xok()
	}
}

impl GithubClient {
	/// By [list releases](https://docs.github.com/en/rest/releases/releases#list-releases).
	pub async fn releases(
		&self,
		board: &TaskBoardId,
		page: Option<PageCursor>,
	) -> Result<Paged<GithubRelease>> {
		let path = RepositoryName::of(board)?.path("/releases");
		let page = self
			.page::<WireRelease>(
				"list releases",
				Request::get(path),
				page.as_ref(),
			)
			.await?;
		Paged {
			items: page
				.items
				.into_iter()
				.map(WireRelease::read)
				.collect::<Result<_>>()?,
			next: page.next,
		}
		.xok()
	}

	/// By [create a release](https://docs.github.com/en/rest/releases/releases#create-a-release).
	pub fn create_release(
		&self,
		receipts: &CallReceipts,
		release: NewGithubRelease,
		token: CallToken,
	) -> Reply<GithubRelease> {
		const ACTION: &str = "create release";
		let (this, again) = (self.clone(), self.clone());
		let repository = RepositoryName::of(&release.board);
		CallReceipts::once(
			Some(receipts),
			"github/create-release",
			token,
			release.clone(),
			move |_| {
				Box::pin(async move {
					let path =
						RepositoryName::of(&release.board)?.path("/releases");
					let mut body = json!({
						"tag_name": release.tag,
						"draft": !release.is_published,
						"prerelease": release.is_prerelease,
						"generate_release_notes": release.is_noted,
					});
					// neither of the others can be the latest
					if release.is_published && !release.is_prerelease {
						body["make_latest"] = json!("true");
					}
					for (key, value) in [
						("target_commitish", release.target.map(String::from)),
						("name", release.name),
						("body", release.body),
					] {
						if let Some(value) = value {
							body[key] = json!(value);
						}
					}
					let request = Request::post(path).with_json_body(&body)?;
					this.api
						.send(ACTION, request, Resend::Once {
							look: "look among the repository's releases, a \
							       draft among them",
						})
						.await?
						.json::<WireRelease>()?
						.read()
				})
			},
			|made| vec![made.id.clone()],
			move |ids| {
				Box::pin(async move {
					let id = ids.first().ok_or_else(|| {
						bevyhow!("the receipt names no release")
					})?;
					// asked for by its id only one published is said to be
					// answered
					let path = repository?.path("/releases");
					again
						.all::<WireRelease>("list releases", || {
							Request::get(path.clone())
						})
						.await?
						.into_iter()
						.find(|release| release.id.to_string() == id.as_str())
						.ok_or_else(|| {
							again.error(
								"read release",
								ApiFailureKind::NotFound,
								format!("release {id} is no longer there"),
							)
						})?
						.read()
				})
			},
		)
	}
}
