//! What GitHub does beside its contract: a repository, a pull request,
//! comments, labels and releases.
use crate::client::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// What a repository is, and how much is open in it.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GithubReadRepository(
	/// The repository, as `tasks/boards` lists it.
	#[param(path)]
	board: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let repository = ProductMount::own_of::<GithubClient>(&cx.caller)
		.await?
		.repository(&RepositoryName::parse(&board)?)
		.await?
		.read()?;
	MediaBytes::serialize(MediaType::Json, &repository)
}

/// A pull request: its branches, how much it changes, and whether it can be
/// merged.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GithubReadPull(
	/// The pull request, as `<board>:<number>`.
	#[param(path)]
	task: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let pull = ProductMount::own_of::<GithubClient>(&cx.caller)
		.await?
		.pull(&TaskRef::parse(&task)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &pull)
}

/// The comments on an issue or a pull request, the oldest first. Those on the
/// lines of a pull request are not among them.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GithubComments(
	/// The issue or pull request, as `<board>:<number>`.
	#[param(path)]
	task: SmolStr,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let comments = ProductMount::own_of::<GithubClient>(&cx.caller)
		.await?
		.comments(&TaskRef::parse(&task)?, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &comments)
}

/// Comment on an issue or a pull request, of which GitHub notifies whoever
/// follows it.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GithubCreateComment(
	/// The issue or pull request, as `<board>:<number>`.
	#[param(path)]
	task: SmolStr,
	/// What to say, in markdown, where an `@name` notifies them.
	#[param]
	text: String,
	/// Names this act, so asking again comments once. Minted where left out.
	#[param]
	token: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let client = ProductMount::own_of::<GithubClient>(&cx.caller).await?;
	let comment = client
		.comment(
			&client.receipts(&cx.caller),
			TaskRef::parse(&task)?,
			text,
			token.map_or_else(CallToken::mint, CallToken::new),
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &comment)
}

/// The labels a repository has.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GithubLabels(
	/// The repository, as `tasks/boards` lists it.
	#[param(path)]
	board: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let repository = RepositoryName::parse(&board)?;
	let labels = ProductMount::own_of::<GithubClient>(&cx.caller)
		.await?
		.labels(&repository.board()?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &labels)
}

/// Give an issue or a pull request these labels in place of any it has,
/// answered with the names of those it then has.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GithubSetLabels(
	/// The issue or pull request, as `<board>:<number>`.
	#[param(path)]
	task: SmolStr,
	/// The name of a label its repository has, one for each. With none it is
	/// left with none.
	#[param]
	label: Vec<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let labels = ProductMount::own_of::<GithubClient>(&cx.caller)
		.await?
		.set_labels(
			&TaskRef::parse(&task)?,
			label.into_iter().map(String::from).collect(),
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &labels)
}

/// The releases of a repository. A draft is among them only for whoever may
/// push to it.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GithubReleases(
	/// The repository, as `tasks/boards` lists it.
	#[param(path)]
	board: SmolStr,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let repository = RepositoryName::parse(&board)?;
	let releases = ProductMount::own_of::<GithubClient>(&cx.caller)
		.await?
		.releases(&repository.board()?, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &releases)
}

/// What [`GithubCreateRelease`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GithubCreateReleaseInput {
	pub release: NewGithubRelease,
	/// Names this act, so asking again releases once. Minted where left out.
	#[serde(default)]
	pub token: Option<SmolStr>,
}

/// Make a release: a draft, unless it says to publish it, which makes its tag
/// and of which GitHub notifies whoever follows the repository's releases.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GithubCreateRelease(
	cx: ActionContext<GithubCreateReleaseInput>,
) -> Result<MediaBytes> {
	let client = ProductMount::own_of::<GithubClient>(&cx.caller).await?;
	let GithubCreateReleaseInput { release, token } = cx.input;
	let release = client
		.create_release(
			&client.receipts(&cx.caller),
			release,
			token.map_or_else(CallToken::mint, CallToken::new),
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &release)
}

impl GithubClient {
	fn receipts(&self, caller: &AsyncEntity) -> CallReceipts {
		CallReceipts::nearest(caller.clone(), Github::ID, self.account.clone())
	}
}

impl GithubCreateComment {
	/// What would be commented on, for whoever is asked to consent to it.
	pub(crate) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let line = GithubSetLabels::issue_line(&cx).await?;
		format!("comment on {line}").xok()
	}
}

impl GithubSetLabels {
	/// What would be labeled, and with what.
	pub(crate) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let line = Self::issue_line(&cx).await?;
		format!("label {line}").xok()
	}

	/// The issue a call names, by its title.
	async fn issue_line(cx: &ActionContext<Request>) -> Result<String> {
		let task = TaskRef::parse(&Verb::argument(&cx.input, "task")?)?;
		let name = IssueName::of(&task)?;
		let issue = ProductMount::own_of::<GithubClient>(&cx.caller)
			.await?
			.require_issue(&name)
			.await?;
		let kind = if issue.is_pull() {
			"pull request"
		} else {
			"issue"
		};
		format!(
			"{kind} {} of {}, `{}`",
			name.number, name.repository, issue.title
		)
		.xok()
	}
}

impl GithubCreateRelease {
	/// What would be released, and whether to everybody.
	pub(crate) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let client = ProductMount::own_of::<GithubClient>(&cx.caller).await?;
		let GithubCreateReleaseInput { release, .. } =
			cx.input.body.into_json().await?;
		let repository = client
			.repository(&RepositoryName::of(&release.board)?)
			.await?;
		let how = match (release.is_published, repository.private) {
			(false, _) => "as a draft",
			(true, true) => "published to whoever may see the repository",
			(true, false) => "published to everybody",
		};
		format!("`{}` of {}, {how}", release.tag, repository.full_name).xok()
	}
}
