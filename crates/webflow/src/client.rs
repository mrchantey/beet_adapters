//! [`WebflowClient`], what the articles, the forms, their feeds and their hook
//! share.
use crate::blog::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

#[derive(Clone)]
pub(crate) struct WebflowClient {
	pub api: ApiClient,
	/// Sends a file to where Webflow says, with no token.
	pub files: ApiClient,
	pub account: VendorAccount,
	/// The site.
	pub tenant: TenantRef,
	pub names: BlogNames,
	/// Those watched, all of the site's where there are none.
	pub forms: Vec<FormId>,
	pub blog: HeldBlog,
}

/// The collection as it was read last. Never held across the call that reads
/// it: two first requests at once may both ask, to the same answer.
#[derive(Clone, Default)]
pub(crate) struct HeldBlog(Arc<Mutex<Option<(Timestamp, Arc<Blog>)>>>);

impl HeldBlog {
	/// How long a field added in Webflow may go unseen.
	const LASTS: Duration = Duration::from_secs(5 * 60);

	fn get(&self) -> Option<Arc<Blog>> {
		self.0
			.lock()
			.unwrap_or_else(PoisonError::into_inner)
			.as_ref()
			.filter(|(read, _)| Timestamp::now() < *read + Self::LASTS)
			.map(|(_, blog)| blog.clone())
	}

	fn set(&self, blog: &Arc<Blog>) {
		*self.0.lock().unwrap_or_else(PoisonError::into_inner) =
			Some((Timestamp::now(), blog.clone()));
	}
}

impl ProductProvider for WebflowClient {
	fn id(&self) -> &'static str { Webflow::ID }
	fn describe(&self) -> String { format!("webflow {}", self.account.name()) }
}

impl WebflowClient {
	/// "[Maximum number of records to be returned](https://developers.webflow.com/data/reference/cms/collection-items/staged-items/list-items)
	/// (max limit: 100)".
	pub const PAGE: usize = 100;

	/// What was answered, `None` where it is not found.
	pub fn found<T>(answer: Result<T>) -> Result<Option<T>> {
		match answer {
			Ok(found) => Some(found).xok(),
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

	pub fn failure(
		action: &str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: Webflow::ID.into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}

	/// Ask for the page of a listing that starts at `offset`.
	pub fn paged(request: Request, offset: usize) -> Request {
		request
			.with_param("limit", &Self::PAGE.to_string())
			.with_param("offset", &offset.to_string())
	}

	/// Where a page of a listing starts.
	pub fn offset(page: Option<&PageCursor>) -> Result<usize> {
		match page {
			None => 0.xok(),
			Some(page) => page.as_str().parse::<usize>().map_err(|_| {
				bevyhow!("`{}` is no page of Webflow's", page.as_str())
			}),
		}
	}

	/// The path of the site, or of a part of it.
	pub async fn site_path(&self, segments: &[&str]) -> Result<Url> {
		let site = self.tenant.get().await?;
		segments
			.iter()
			.fold(
				Url::coerce("sites").push(site.id.as_str()),
				|url, segment| url.push(*segment),
			)
			.xok()
	}

	/// The collection of articles: the one named, or the only one there is.
	pub async fn blog(&self) -> Result<Arc<Blog>> {
		if let Some(blog) = self.blog.get() {
			return blog.xok();
		}
		// 1. which it is
		let request = Request::get(self.site_path(&["collections"]).await?);
		let collections = self
			.api
			.send("list collections", request, Resend::Safe)
			.await?
			.json::<WireCollections>()?
			.collections;
		let found = collections
			.iter()
			.filter(|collection| match &self.names.collection {
				None => true,
				Some(named) => {
					collection.id == *named
						|| collection.slug == *named
						|| collection.display_name == *named
				}
			})
			.collect::<Vec<_>>();
		let [collection] = found.as_slice() else {
			let there = collections
				.iter()
				.map(|collection| format!("`{}`", collection.display_name))
				.collect::<Vec<_>>();
			bevybail!(
				"no one collection of the site is {}: name one as \
				 `collection`, of {}",
				match &self.names.collection {
					Some(named) => format!("`{named}`"),
					None => "its articles".into(),
				},
				match there.is_empty() {
					true => "which it has none".into(),
					false => there.join(", "),
				}
			);
		};
		// 2. its fields, and where its readers find it
		let path = Url::coerce("collections").push(collection.id.as_str());
		let collection = self
			.api
			.send("read collection", Request::get(path), Resend::Safe)
			.await?
			.json::<WireCollection>()?;
		let request = Request::get(self.site_path(&[]).await?);
		let site = self
			.api
			.send("read site", request, Resend::Safe)
			.await?
			.json::<WireSite>()?;
		let blog = Arc::new(Blog::new(&site, collection, self.names.clone())?);
		self.blog.set(&blog);
		blog.xok()
	}

	/// The items from `offset` on, the last by `order` first, so one that
	/// comes or changes while they are listed hides no other.
	pub async fn items(
		&self,
		order: &str,
		since: Option<Timestamp>,
		offset: usize,
	) -> Result<WireItems> {
		let request = Request::get(self.blog().await?.path(&[]))
			.with_param("sortBy", order)
			.with_param("sortOrder", "desc");
		let request = match since {
			Some(since) => {
				request.with_param("lastUpdated[gte]", &since.format_iso8601())
			}
			None => request,
		};
		self.api
			.send("list articles", Self::paged(request, offset), Resend::Safe)
			.await?
			.json::<WireItems>()
	}

	/// The submissions to `form`, or to every form of the site, from `offset`
	/// on and in no order that is told.
	pub async fn submissions(
		&self,
		form: Option<&FormId>,
		offset: usize,
	) -> Result<WireSubmissions> {
		let path = match form {
			Some(form) => {
				self.site_path(&["forms", form.as_str(), "submissions"])
					.await?
			}
			None => self.site_path(&["form_submissions"]).await?,
		};
		let request = Self::paged(Request::get(path), offset);
		self.api
			.send("list responses", request, Resend::Safe)
			.await?
			.json::<WireSubmissions>()
	}

	pub fn form_path(form: &FormId) -> Url {
		Url::coerce("forms").push(form.as_str())
	}
}
