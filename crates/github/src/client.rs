//! [`GithubClient`], the REST API as one account asks it.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// What [`Github`] asks through, shared by its contract, its own verbs and its
/// feeds.
#[derive(Debug, Clone, Component)]
pub(crate) struct GithubClient {
	pub api: ApiClient,
	/// The account's name, for describing it.
	pub account: SmolStr,
	/// The date field that is when a task is due.
	pub due: Option<SmolStr>,
}

impl ProductProvider for GithubClient {
	fn id(&self) -> &'static str { Github::ID }
	fn describe(&self) -> String { format!("github as `{}`", self.account) }
}

impl GithubClient {
	/// The most a page holds, more being quietly made this.
	const PAGE: &'static str = "100";

	// ---- asking ----

	/// An error of GitHub's own kind for what it answered with no error.
	pub fn error(
		&self,
		action: &str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: Github::ID.into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}

	fn is_invalid(err: &BevyError) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.kind == ApiFailureKind::Invalid)
	}

	/// `None` for what is not there.
	fn found<T>(answer: Result<T>) -> Result<Option<T>> {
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

	/// Read, following nothing that has moved.
	pub async fn get<T: DeserializeOwned>(
		&self,
		action: &str,
		request: Request,
	) -> Result<T> {
		let request = request.with_redirects(Redirects::None);
		self.api.send(action, request, Resend::Safe).await?.json()
	}

	/// Read what may not be there, beneath a repository that must be.
	///
	/// An issue that was deleted or transferred answers as every issue does of a
	/// repository that was renamed or that the token
	/// [may not see](https://docs.github.com/en/rest/using-the-rest-api/troubleshooting-the-rest-api#404-not-found-for-an-existing-resource),
	/// so the repository is asked which it was.
	pub async fn find<T: DeserializeOwned>(
		&self,
		action: &str,
		repository: &RepositoryName,
		request: Request,
	) -> Result<Option<T>> {
		let found = Self::found(self.get(action, request).await)?;
		if found.is_none() {
			self.repository(repository).await?;
		}
		found.xok()
	}

	/// A page of a listing. A cursor is what the `next` of its
	/// [`link` header](https://docs.github.com/en/rest/using-the-rest-api/using-pagination-in-the-rest-api)
	/// asks beyond `request`, since that address is of the repository's number
	/// and may be of another host.
	pub async fn page<T: DeserializeOwned>(
		&self,
		action: &str,
		request: Request,
		page: Option<&PageCursor>,
	) -> Result<Paged<T>> {
		let request = request
			.with_param("per_page", Self::PAGE)
			.with_redirects(Redirects::None);
		let asked = request.params().clone();
		let more = |url: Url| {
			url.params()
				.iter()
				.filter(|entry| !asked.contains(&entry.key))
				.cloned()
				.collect::<Vec<_>>()
		};
		let mut paged = request;
		if let Some(page) = page {
			let page = Url::parse(format!("page?{}", page.as_str()))?;
			paged.url_mut().params_mut().extend(more(page));
		}
		let answer = self.api.send(action, paged, Resend::Safe).await?;
		let next =
			match answer.headers.first_raw("link").and_then(Self::next_link) {
				None => None,
				Some(link) => {
					let mut next = Url::parse("page")?;
					next.params_mut().extend(more(Url::parse(link)?));
					let next = next.query_string();
					if next.is_empty() {
						return Err(self.error(
							action,
							ApiFailureKind::Invalid,
							"the next page is said to be this one",
						));
					}
					Some(PageCursor::new(next))
				}
			};
		Paged {
			items: answer.json()?,
			next,
		}
		.xok()
	}

	/// The address a `link` header calls `next`.
	fn next_link(header: &str) -> Option<&str> {
		header.split('<').skip(1).find_map(|link| {
			let (url, params) = link.split_once('>')?;
			params.contains(r#"rel="next""#).then_some(url)
		})
	}

	/// Every page of a listing.
	pub async fn all<T: DeserializeOwned>(
		&self,
		action: &str,
		request: impl Fn() -> Request,
	) -> Result<Vec<T>> {
		let mut items = Vec::new();
		let mut page = None;
		loop {
			let answer = self.page(action, request(), page.as_ref()).await?;
			items.extend(answer.items);
			match answer.next {
				Some(next) => page = Some(next),
				None => return items.xok(),
			}
		}
	}

	// ---- repositories ----

	/// By [list repositories for the authenticated user](https://docs.github.com/en/rest/repos/repos#list-repositories-for-the-authenticated-user),
	/// their own, those they work on and their organizations'.
	pub async fn repositories(
		&self,
		page: Option<&PageCursor>,
	) -> Result<Paged<WireRepository>> {
		let request = Request::get("user/repos")
			.with_param("sort", "full_name")
			.with_param("direction", "asc");
		self.page("list repositories", request, page).await
	}

	/// By [get a repository](https://docs.github.com/en/rest/repos/repos#get-a-repository).
	pub async fn repository(
		&self,
		repository: &RepositoryName,
	) -> Result<WireRepository> {
		self.get("read repository", Request::get(repository.path("")))
			.await
	}

	/// By [list assignees](https://docs.github.com/en/rest/issues/assignees#list-assignees).
	pub async fn assignable(
		&self,
		repository: &RepositoryName,
	) -> Result<Vec<WireUser>> {
		let path = repository.path("/assignees");
		self.all("list assignees", || Request::get(path.clone()))
			.await
	}

	// ---- issues ----

	/// A page of the issues and pull requests of a repository, by
	/// [list repository issues](https://docs.github.com/en/rest/issues/issues#list-repository-issues).
	pub async fn issues(
		&self,
		repository: &RepositoryName,
		open_only: bool,
		page: Option<&PageCursor>,
	) -> Result<Paged<WireIssue>> {
		let request = Request::get(repository.path("/issues"))
			.with_param("state", if open_only { "open" } else { "all" })
			// what is made meanwhile joins at the end, moving no other
			.with_param("sort", "created")
			.with_param("direction", "asc");
		self.page("list issues", request, page).await
	}

	/// The same, updated after `since`.
	///
	/// The latest first: one updated while the pages are read leaves its place
	/// for the first page, which moves the others onto pages still to be read
	/// rather than ones that were, and is itself after the next `since`. With
	/// none, the order they were made in, which an update leaves as it is.
	pub async fn changed(
		&self,
		repository: &RepositoryName,
		since: Option<Timestamp>,
		page: Option<&PageCursor>,
	) -> Result<Paged<WireIssue>> {
		let mut request =
			Request::get(repository.path("/issues")).with_param("state", "all");
		request = match since {
			Some(since) => request
				.with_param("sort", "updated")
				.with_param("direction", "desc")
				.with_param("since", &since.format_iso8601_secs()),
			None => request
				.with_param("sort", "created")
				.with_param("direction", "asc"),
		};
		self.page("list issues", request, page).await
	}

	/// By [get an issue](https://docs.github.com/en/rest/issues/issues#get-an-issue).
	pub async fn issue(&self, name: &IssueName) -> Result<Option<WireIssue>> {
		self.find("read issue", &name.repository, Request::get(name.path("")))
			.await
	}

	/// # Errors
	/// Errors where there is none.
	pub async fn require_issue(&self, name: &IssueName) -> Result<WireIssue> {
		self.issue(name).await?.ok_or_else(|| {
			self.error(
				"read issue",
				ApiFailureKind::NotFound,
				format!("{} has no issue {}", name.repository, name.number),
			)
		})
	}

	/// Each as a task of `board`.
	pub async fn tracked(
		&self,
		board: &TaskBoardId,
		issues: &[WireIssue],
	) -> Result<Vec<TrackedTask>> {
		let due = match &self.due {
			None => None,
			Some(_) if issues.iter().any(WireIssue::has_unnamed_date) => {
				match self.due_field(&RepositoryName::of(board)?).await {
					Ok(field) => Some(field),
					// a field that cannot be found is no reason to read nothing
					Err(err) if Self::is_invalid(&err) => None,
					Err(err) => return Err(err),
				}
			}
			Some(name) => Some(DueField {
				name: name.clone(),
				id: None,
			}),
		};
		issues
			.iter()
			.map(|issue| issue.tracked(board, due.as_ref()))
			.collect()
	}

	/// Send a change that lands on the same however often it is sent.
	pub async fn write<T: DeserializeOwned>(
		&self,
		action: &str,
		request: Request,
		body: &Json,
	) -> Result<T> {
		self.api
			.send(action, request.with_json_body(body)?, Resend::Safe)
			.await?
			.json()
	}

	// ---- when one is due ----

	/// The field [`Self::due`] names, as the owner of `repository` has it, by
	/// [an organization's](https://docs.github.com/en/rest/orgs/issue-fields#list-issue-fields-for-an-organization)
	/// or [one's own](https://docs.github.com/en/rest/users/issue-fields#list-issue-fields).
	pub async fn due_field(
		&self,
		repository: &RepositoryName,
	) -> Result<DueField> {
		const ACTION: &str = "list issue fields";
		let refused = |message: String| {
			self.error(ACTION, ApiFailureKind::Invalid, message)
		};
		let name = self.due.clone().ok_or_else(|| {
			refused("the tag names no date field by `due`".into())
		})?;
		// 1. whose they are
		let owner = self.repository(repository).await?.owner;
		let fields = match owner.kind.as_str() {
			"Organization" => {
				let path = format!("orgs/{}/issue-fields", owner.login);
				self.get::<Vec<WireField>>(ACTION, Request::get(path))
					.await?
			}
			_ => {
				// which answers those of whoever asks
				let user = self
					.get::<WireUser>("read user", Request::get("user"))
					.await?;
				if user.id != owner.id {
					return Err(refused(format!(
						"the fields of `{}` are theirs alone to list, so \
						 `{name}` cannot be found",
						owner.login
					)));
				}
				self.get(ACTION, Request::get("user/issue-fields")).await?
			}
		};
		// 2. the one named
		let dates = fields
			.iter()
			.filter(|field| field.data_type == "date")
			.collect::<Vec<_>>();
		match dates.iter().find(|field| field.name == name) {
			Some(field) => DueField {
				name,
				id: Some(field.id),
			}
			.xok(),
			None => Err(refused(format!(
				"`{}` has no date field `{name}`, only: {}",
				owner.login,
				dates
					.iter()
					.map(|field| field.name.as_str())
					.collect::<Vec<_>>()
					.join(", ")
			))),
		}
	}

	/// The value of a date field for `due`.
	///
	/// # Errors
	/// Errors for a month or a year, which no field holds.
	pub fn day(&self, due: PrecisionDate) -> Result<String> {
		match due {
			PrecisionDate::YearMonthDay(day) => day.to_string().xok(),
			due => Err(self.error(
				"set when a task is due",
				ApiFailureKind::Invalid,
				format!("a task is due on a day, not in {due}"),
			)),
		}
	}

	/// By [add](https://docs.github.com/en/rest/issues/issue-field-values#add-issue-field-values-to-an-issue)
	/// and
	/// [delete an issue field value](https://docs.github.com/en/rest/issues/issue-field-values#delete-an-issue-field-value-from-an-issue).
	pub async fn set_due(
		&self,
		name: &IssueName,
		issue: &WireIssue,
		due: Option<PrecisionDate>,
	) -> Result {
		const ACTION: &str = "set when a task is due";
		if issue.is_pull() {
			return Err(self.error(
				ACTION,
				ApiFailureKind::Invalid,
				"it is a pull request, and only an issue has fields",
			));
		}
		let value = due.map(|due| self.day(due)).transpose()?;
		let field = self.due_field(&name.repository).await?;
		let id = field.id.unwrap_or_default();
		match value {
			Some(value) => {
				let body = json!({ "issue_field_values": [
					{ "field_id": id, "value": value },
				] });
				let request = Request::post(name.path("/issue-field-values"));
				// answered with every value it then has
				let kept = self
					.write::<Vec<WireFieldValue>>(ACTION, request, &body)
					.await?
					.iter()
					.any(|held| {
						held.issue_field_id == id
							&& held.value.as_ref()
								== Some(&json!(value.as_str()))
					});
				if !kept {
					return Err(self.error(
						ACTION,
						ApiFailureKind::Unknown,
						format!(
							"GitHub took the change and does not have `{}` as \
							 {value}",
							field.name
						),
					));
				}
			}
			None => {
				let path = name.path(&format!("/issue-field-values/{id}"));
				let answer = self
					.api
					.send(ACTION, Request::delete(path), Resend::Safe)
					.await;
				// refused so for one that has none
				Self::found(answer)?;
			}
		}
		OK
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// By the example of
	/// [using link headers](https://docs.github.com/en/rest/using-the-rest-api/using-pagination-in-the-rest-api#using-link-headers).
	#[beet::test]
	fn finds_the_next_page() {
		let prev = r#"<https://api.github.com/repositories/1300192/issues?page=2>; rel="prev""#;
		let next = r#"<https://api.github.com/repositories/1300192/issues?page=4>; rel="next""#;
		let last = r#"<https://api.github.com/repositories/1300192/issues?page=515>; rel="last""#;
		GithubClient::next_link(&format!("{prev}, {next}, {last}"))
			.unwrap()
			.xpect_ends_with("issues?page=4");
		GithubClient::next_link(prev).xpect_none();
		// a comma within an address parts nothing
		GithubClient::next_link(
			r#"<https://api.github.com/a?b=1,2>; rel="next", <c>; rel="last""#,
		)
		.unwrap()
		.xpect_ends_with("b=1,2");
	}
}
