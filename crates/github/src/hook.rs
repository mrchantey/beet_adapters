//! [`GithubHook`], what GitHub posts as something happens in a repository.
use crate::client::*;
use crate::feed::*;
use crate::types::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// A [webhook](https://docs.github.com/en/webhooks/about-webhooks) on each
/// repository watched, all signed with the one secret.
#[derive(Clone)]
pub(crate) struct GithubHook {
	pub client: GithubClient,
	/// The repositories watched.
	pub repositories: Vec<RepositoryName>,
}

/// An `issues` delivery, by
/// [events and payloads](https://docs.github.com/en/webhooks/webhook-events-and-payloads#issues).
#[derive(Deserialize)]
struct IssueDelivery {
	action: SmolStr,
	issue: DeliveredIssue,
}

/// What is read of an issue in a delivery, few of whose fields every action
/// is shown with.
#[derive(Deserialize)]
struct DeliveredIssue {
	number: u64,
	updated_at: SmolStr,
}

/// What every delivery of a repository's says.
#[derive(Deserialize)]
struct Delivery {
	repository: DeliveredRepository,
}

#[derive(Deserialize)]
struct DeliveredRepository {
	full_name: String,
}

/// A webhook as it is listed.
#[derive(Deserialize)]
struct WireHook {
	id: u64,
	config: WireHookConfig,
}

#[derive(Deserialize)]
struct WireHookConfig {
	/// Not marked as always there.
	#[serde(default)]
	url: Option<String>,
}

impl GithubHook {
	pub const EVENT: &'static str = "x-github-event";
	pub const SIGNATURE: &'static str = "x-hub-signature-256";
	/// What moves the time an issue was updated: a pull request being one, and
	/// a comment being on one.
	pub const EVENTS: [&'static str; 3] =
		["issues", "issue_comment", "pull_request"];

	/// The webhooks of `repository` that post to `url`, by
	/// [list repository webhooks](https://docs.github.com/en/rest/repos/webhooks#list-repository-webhooks).
	async fn held(
		&self,
		repository: &RepositoryName,
		url: &Url,
	) -> Result<Vec<u64>> {
		let url = url.to_string();
		self.client
			.all::<WireHook>("list webhooks", || {
				Request::get(repository.path("/hooks"))
			})
			.await?
			.into_iter()
			.filter(|hook| hook.config.url.as_deref() == Some(url.as_str()))
			.map(|hook| hook.id)
			.collect::<Vec<_>>()
			.xok()
	}

	/// Remove those and no other.
	async fn remove(
		&self,
		repository: &RepositoryName,
		hooks: Vec<u64>,
	) -> Result {
		for hook in hooks {
			let path = repository.path(&format!("/hooks/{hook}"));
			self.client
				.api
				.send("remove webhook", Request::delete(path), Resend::Safe)
				.await?;
		}
		OK
	}

	/// Make one, by
	/// [create a repository webhook](https://docs.github.com/en/rest/repos/webhooks#create-a-repository-webhook).
	async fn add(
		&self,
		repository: &RepositoryName,
		url: &Url,
		secret: &str,
	) -> Result {
		let body = json!({
			"name": "web",
			"active": true,
			"events": Self::EVENTS,
			"config": {
				"url": url.to_string(),
				"content_type": "json",
				"insecure_ssl": "0",
				"secret": secret,
			},
		});
		let request =
			Request::post(repository.path("/hooks")).with_json_body(&body)?;
		self.client
			.api
			.send("add webhook", request, Resend::Once {
				look: "register it again, which replaces it",
			})
			.await?;
		OK
	}
}

impl ProductProvider for GithubHook {
	fn id(&self) -> &'static str { self.client.id() }
	fn describe(&self) -> String { self.client.describe() }
}

impl ChangeHook for GithubHook {
	fn resources(&self) -> Vec<SmolStr> { vec![GithubFeed::TASKS.into()] }

	/// By [validating deliveries](https://docs.github.com/en/webhooks/using-webhooks/validating-webhook-deliveries),
	/// which sign the body and no time.
	fn proof(&self, minted: StoredSecret) -> HookProof {
		HookProof::Signed(HookSignature {
			secret: minted,
			algorithm: HookAlgorithm::HmacSha256,
			encoding: HookEncoding::Hex,
			signature: HookField::part(Self::SIGNATURE, "sha256"),
			timestamp: None,
			covers: vec![HookPiece::Body],
		})
	}

	fn read(&self, parts: RequestParts, body: Bytes) -> Reply<HookDelivery> {
		let this = self.clone();
		Box::pin(async move {
			let nothing = || HookDelivery::Changes(Vec::new());
			// 1. whether it is of a repository watched
			let event = parts.headers.first_raw(Self::EVENT);
			if !event.is_some_and(|event| Self::EVENTS.contains(&event)) {
				// a `ping`, as each is made
				return nothing().xok();
			}
			let named = serde_json::from_slice::<Delivery>(&body)?;
			let Some(repository) =
				this.repositories.iter().find(|repository| {
					repository.is_named(&named.repository.full_name)
				})
			else {
				return nothing().xok();
			};
			// 2. of the others no page says that their time is the one a
			// listing would give
			if event != Some("issues") {
				return HookDelivery::Wake.xok();
			}
			// 3. the change a feed would find, or a removal that it cannot
			let IssueDelivery { action, issue } =
				serde_json::from_slice(&body)?;
			let item = TaskRef::new(
				repository.board()?,
				TaskId::parse(&issue.number.to_string())?,
			)?
			.to_string();
			let version = Timestamp::parse_rfc3339(&issue.updated_at)
				.ok_or_else(|| bevyhow!("a delivery whose issue has no time"))?
				.millis();
			let tasks = GithubFeed::TASKS;
			HookDelivery::Within {
				scope: repository.board()?.as_str().into(),
				changes: vec![match action.as_str() {
					"deleted" | "transferred" => {
						Change::removed(tasks, item, version)
					}
					_ => Change::changed(tasks, item, version),
				}],
			}
			.xok()
		})
	}

	/// One on each repository, in place of any that posted here, whose secret
	/// may be another.
	fn register(
		&self,
		url: Url,
		minted: StoredSecret,
	) -> Reply<Option<Timestamp>> {
		let this = self.clone();
		Box::pin(async move {
			let secret = minted
				.get()
				.await?
				.ok_or_else(|| bevyhow!("the hook has no secret yet"))?;
			for repository in &this.repositories {
				let held = this.held(repository, &url).await?;
				this.remove(repository, held).await?;
				this.add(repository, &url, secret.expose()).await?;
			}
			None.xok()
		})
	}

	fn unregister(&self, url: Url) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			for repository in &this.repositories {
				let held = this.held(repository, &url).await?;
				this.remove(repository, held).await?;
			}
			OK
		})
	}
}
