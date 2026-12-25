//! A repository beside its issues: what it is, its labels, and a pull request
//! as more than the issue it also is.
use crate::client::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct GithubRepository {
	/// What the `tasks/` verbs know it by.
	pub board: TaskBoardId,
	/// Its owner and name, ie `octocat/Hello-World`.
	pub name: String,
	pub description: Option<String>,
	pub default_branch: SmolStr,
	pub is_private: bool,
	pub is_archived: bool,
	pub has_issues: bool,
	pub stars: u64,
	/// Those of its pull requests that are open among them.
	pub open_issues: u64,
	pub url: Url,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct GithubPull {
	pub task: TaskRef,
	pub title: String,
	/// Who opened it.
	pub author: SmolStr,
	pub is_open: bool,
	pub is_draft: bool,
	pub is_merged: bool,
	/// `None` while GitHub is still working it out.
	pub is_mergeable: Option<bool>,
	/// The branch it is of, its owner before it, ie `octocat:new-topic`.
	pub head: SmolStr,
	/// The branch it is to be merged into.
	pub base: SmolStr,
	pub commits: u64,
	pub changed_files: u64,
	pub additions: u64,
	pub deletions: u64,
	pub url: Url,
}

/// A comment on an issue, or on a pull request as a whole.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct GithubComment {
	pub id: SmolStr,
	/// `None` for one whose account GitHub no longer tells.
	pub author: Option<SmolStr>,
	/// In markdown.
	pub body: String,
	pub created: Timestamp,
	pub url: Url,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct GithubLabel {
	pub name: String,
	pub description: Option<String>,
}

/// By [get a pull request](https://docs.github.com/en/rest/pulls/pulls#get-a-pull-request).
#[derive(Deserialize)]
struct WirePull {
	number: u64,
	title: String,
	html_url: String,
	state: SmolStr,
	user: WireUser,
	#[serde(default)]
	draft: Option<bool>,
	merged: bool,
	mergeable: Option<bool>,
	head: WireBranch,
	base: WireBranch,
	commits: u64,
	changed_files: u64,
	additions: u64,
	deletions: u64,
}

#[derive(Deserialize)]
struct WireBranch {
	label: SmolStr,
	#[serde(rename = "ref")]
	name: SmolStr,
}

/// By [comments](https://docs.github.com/en/rest/issues/comments).
#[derive(Deserialize)]
struct WireComment {
	id: u64,
	#[serde(default)]
	body: Option<String>,
	user: Option<WireUser>,
	created_at: SmolStr,
	html_url: String,
}

impl WireComment {
	fn read(self) -> Result<GithubComment> {
		GithubComment {
			id: self.id.to_string().into(),
			author: self.user.map(|user| user.login),
			body: self.body.unwrap_or_default(),
			created: Timestamp::parse_rfc3339(&self.created_at)
				.ok_or_else(|| bevyhow!("`{}` is no time", self.created_at))?,
			url: Url::parse(&self.html_url)?,
		}
		.xok()
	}
}

impl GithubClient {
	pub async fn pull(&self, task: &TaskRef) -> Result<GithubPull> {
		let name = IssueName::of(task)?;
		let pull = self
			.get::<WirePull>(
				"read pull request",
				Request::get(name.pull_path()),
			)
			.await?;
		GithubPull {
			task: TaskRef::new(
				task.board().clone(),
				TaskId::parse(&pull.number.to_string())?,
			)?,
			title: pull.title,
			author: pull.user.login,
			is_open: pull.state == "open",
			is_draft: pull.draft.unwrap_or_default(),
			is_merged: pull.merged,
			is_mergeable: pull.mergeable,
			head: pull.head.label,
			base: pull.base.name,
			commits: pull.commits,
			changed_files: pull.changed_files,
			additions: pull.additions,
			deletions: pull.deletions,
			url: Url::parse(&pull.html_url)?,
		}
		.xok()
	}

	// ---- comments ----

	/// The oldest first, by
	/// [list issue comments](https://docs.github.com/en/rest/issues/comments#list-issue-comments).
	pub async fn comments(
		&self,
		task: &TaskRef,
		page: Option<PageCursor>,
	) -> Result<Paged<GithubComment>> {
		let path = IssueName::of(task)?.path("/comments");
		let page = self
			.page::<WireComment>(
				"list comments",
				Request::get(path),
				page.as_ref(),
			)
			.await?;
		Paged {
			items: page
				.items
				.into_iter()
				.map(WireComment::read)
				.collect::<Result<_>>()?,
			next: page.next,
		}
		.xok()
	}

	/// By [create an issue comment](https://docs.github.com/en/rest/issues/comments#create-an-issue-comment).
	pub fn comment(
		&self,
		receipts: &CallReceipts,
		task: TaskRef,
		body: String,
		token: CallToken,
	) -> Reply<GithubComment> {
		const ACTION: &str = "create comment";
		let (this, again) = (self.clone(), self.clone());
		let repository = RepositoryName::of(task.board());
		CallReceipts::once(
			Some(receipts),
			"github/comment",
			token,
			(task.clone(), body.clone()),
			move |_| {
				Box::pin(async move {
					let path = IssueName::of(&task)?.path("/comments");
					let request = Request::post(path)
						.with_json_body(&json!({ "body": body }))?;
					this.api
						.send(ACTION, request, Resend::Once {
							look: "look among its comments",
						})
						.await?
						.json::<WireComment>()?
						.read()
				})
			},
			|made| vec![made.id.clone()],
			move |ids| {
				Box::pin(async move {
					let id = ids.first().ok_or_else(|| {
						bevyhow!("the receipt names no comment")
					})?;
					let path =
						repository?.path(&format!("/issues/comments/{id}"));
					again
						.get::<WireComment>("read comment", Request::get(path))
						.await?
						.read()
				})
			},
		)
	}

	// ---- labels ----

	/// Every label of a repository, by
	/// [list labels](https://docs.github.com/en/rest/issues/labels#list-labels-for-a-repository).
	pub async fn labels(
		&self,
		board: &TaskBoardId,
	) -> Result<Vec<GithubLabel>> {
		let path = RepositoryName::of(board)?.path("/labels");
		self.all("list labels", || Request::get(path.clone())).await
	}

	/// The names of the labels it then has, by
	/// [set labels](https://docs.github.com/en/rest/issues/labels#set-labels-for-an-issue).
	pub async fn set_labels(
		&self,
		task: &TaskRef,
		labels: Vec<String>,
	) -> Result<Vec<String>> {
		const ACTION: &str = "set labels";
		let name = IssueName::of(task)?;
		// 1. no page says what becomes of one the repository has not got
		let held = self.labels(task.board()).await?;
		if let Some(unknown) = labels.iter().find(|label| {
			!held
				.iter()
				.any(|held| held.name.eq_ignore_ascii_case(label))
		}) {
			return Err(self.error(
				ACTION,
				ApiFailureKind::Invalid,
				format!(
					"{} has no label `{unknown}`, only: {}",
					name.repository,
					held.iter()
						.map(|label| label.name.as_str())
						.collect::<Vec<_>>()
						.join(", ")
				),
			));
		}
		// 2. all of them at once
		let request = Request::put(name.path("/labels"));
		let body = json!({ "labels": labels });
		self.write::<Vec<GithubLabel>>(ACTION, request, &body)
			.await?;
		// 3. as it then has them, one without push access changing nothing
		let kept = self.require_issue(&name).await?.label_names();
		let named = |names: &[String]| {
			names
				.iter()
				.map(|name| name.to_lowercase())
				.collect::<HashSet<_>>()
		};
		match named(&kept) == named(&labels) {
			true => kept.xok(),
			false => Err(self.error(
				ACTION,
				ApiFailureKind::Forbidden,
				format!(
					"GitHub took the change and has it labeled: {}",
					kept.join(", ")
				),
			)),
		}
	}
}
