//! [`GoogleFormsApi`], what more than one part of the adapter asks.
use super::question::*;
use super::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

#[derive(Clone)]
pub(super) struct GoogleFormsApi {
	/// `forms.googleapis.com`.
	pub api: ApiClient,
	/// `www.googleapis.com`, whose Drive api alone lists forms.
	pub drive: ApiClient,
}

impl GoogleFormsApi {
	/// The path of a form, or of a part of it.
	fn path<'a>(segments: impl IntoIterator<Item = &'a str>) -> Url {
		segments
			.into_iter()
			.fold(Url::coerce("v1/forms"), Url::push)
	}

	/// What `request` reads, `None` where it is not found.
	async fn find<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<Option<T>> {
		match self.api.send(action, request, Resend::Safe).await {
			Ok(found) => found.json::<T>()?.xsome().xok(),
			Err(err)
				if err.downcast_ref::<ApiError>().is_some_and(|err| {
					err.failure.kind == ApiFailureKind::NotFound
				}) =>
			{
				None.xok()
			}
			Err(err) => Err(err),
		}
	}

	pub async fn form(&self, form: &FormId) -> Result<Option<GoogleForm>> {
		let request = Request::get(Self::path([form.as_str()]));
		self.find("get form", request).await
	}

	/// What a form asks, by id, by which its answers are read.
	pub async fn questions(
		&self,
		form: &FormId,
	) -> Result<HashMap<SmolStr, QuestionKind>> {
		let request = Request::get(Self::path([form.as_str()]));
		let form = self
			.api
			.send("get form", request, Resend::Safe)
			.await?
			.json::<GoogleForm>()?;
		AskedQuestion::all(&form)
			.into_iter()
			.map(|question| (question.id, question.kind))
			.collect::<HashMap<_, _>>()
			.xok()
	}

	/// Those submitted at or after `since`, `fields` being what to answer of
	/// them.
	pub async fn responses(
		&self,
		form: &FormId,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
		fields: Option<&str>,
	) -> Result<ResponsePage> {
		let mut request =
			Request::get(Self::path([form.as_str(), "responses"]))
				// up to 5000 come otherwise
				.with_param("pageSize", "500");
		if let Some(since) = since {
			let since = since.format_iso8601();
			request =
				request.with_param("filter", &format!("timestamp >= {since}"));
		}
		if let Some(page) = &page {
			request = request.with_param("pageToken", page.as_str());
		}
		if let Some(fields) = fields {
			request = request.with_param("fields", fields);
		}
		self.api
			.send("list responses", request, Resend::Safe)
			.await?
			.json()
	}

	pub async fn response(
		&self,
		form: &FormId,
		response: &FormResponseId,
	) -> Result<Option<Submission>> {
		let path = Self::path([form.as_str(), "responses", response.as_str()]);
		self.find("get response", Request::get(path)).await
	}

	/// The forms the account may see, the most recent by any of a file's times
	/// first
	/// ([files.list](https://developers.google.com/workspace/drive/api/reference/rest/v3/files/list)).
	pub async fn forms(&self, page: Option<PageCursor>) -> Result<FormFiles> {
		let mut request = Request::get("drive/v3/files")
			.with_param(
				"q",
				"mimeType = 'application/vnd.google-apps.form' and trashed = \
				 false",
			)
			.with_param("orderBy", "recency desc")
			.with_param("pageSize", "100")
			.with_param("fields", "nextPageToken,files(id,name)")
			.with_param("supportsAllDrives", "true")
			.with_param("includeItemsFromAllDrives", "true");
		if let Some(page) = &page {
			request = request.with_param("pageToken", page.as_str());
		}
		self.drive
			.send("list forms", request, Resend::Safe)
			.await?
			.json()
	}
}
