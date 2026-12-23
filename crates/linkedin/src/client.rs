//! [`LinkedInClient`], the calls of the API made here.
use crate::prelude::*;
use crate::types::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// LinkedIn as the member signed in, and the addresses it gives for files.
#[derive(Clone)]
pub(crate) struct LinkedInClient {
	api: ApiClient,
	/// Where an image goes, which takes the token.
	images: ApiClient,
	/// Where the parts of a video go, which "doesn't accept an OAuth token"
	/// ([Upload the image](https://learn.microsoft.com/en-us/linkedin/marketing/community-management/shares/vector-asset-api#upload-the-image)).
	parts: ApiClient,
}

impl LinkedInClient {
	/// The host of every address a file is uploaded to.
	const FILES: &'static str = "https://www.linkedin.com/";
	/// How a post is read as its author sees it, ie before it is published.
	const AS_AUTHOR: (&'static str, &'static str) = ("viewContext", "AUTHOR");
	/// Posts on a page of a listing, of the 100 that are allowed.
	const PAGE: &'static str = "50";

	/// Where the API is, every id in a path or a param written with its colons
	/// escaped
	/// ([Protocol versions](https://learn.microsoft.com/en-us/linkedin/shared/api-guide/concepts/protocol-version)).
	pub fn base() -> Result<Url> {
		Url::parse("https://api.linkedin.com/")?
			.with_strict_escapes()
			.xok()
	}

	pub fn new(mount: &ProductMount) -> Result<Self> {
		let account = mount.vendor::<LinkedInAccount>()?;
		let version = account
			.api_version
			.as_deref()
			.unwrap_or(LinkedInAccount::API_VERSION);
		let files = Url::parse(Self::FILES)?;
		Self {
			api: mount
				.api(Self::base()?, Audience::Account, LinkedInReader)?
				.with_header("Linkedin-Version", version)
				.with_header("X-Restli-Protocol-Version", "2.0.0"),
			images: mount.api(
				files.clone(),
				Audience::Account,
				LinkedInReader,
			)?,
			parts: mount.open_api(files, LinkedInReader)?,
		}
		.xok()
	}

	fn path(resource: &str) -> Url { Url::coerce("rest").push(resource) }

	// ---- who is signed in ----

	/// By [OpenID Connect](https://learn.microsoft.com/en-us/linkedin/consumer/integrations/self-serve/sign-in-with-linkedin-v2).
	pub async fn member(api: &ApiClient) -> Result<Member> {
		api.send("get member", Request::get("v2/userinfo"), Resend::Safe)
			.await?
			.json()
	}

	/// The member signed in, as an author.
	pub async fn member_urn(&self) -> Result<SmolStr> {
		let member = Self::member(&self.api).await?;
		format!("urn:li:person:{}", member.sub)
			.xmap(SmolStr::from)
			.xok()
	}

	// ---- posts ----

	/// Make `post`, answering its id, which LinkedIn says in a header alone.
	pub async fn publish(
		&self,
		post: &NewPost,
		look: &'static str,
	) -> Result<SmolStr> {
		const ACTION: &str = "publish post";
		let request =
			Request::post(Self::path("posts")).with_json_body(post)?;
		let answer = self
			.api
			.send(ACTION, request, Resend::Once { look })
			.await?;
		match answer.headers.first_raw("x-restli-id") {
			Some(id) => SmolStr::from(id).xok(),
			None => Err(ApiError {
				product: self.api.product().into(),
				action: ACTION.into(),
				failure: ApiFailure::new(
					ApiFailureKind::OutcomeUnknown,
					format!(
						"it was done, and the answer names no post: {look}"
					),
				),
			}
			.into()),
		}
	}

	pub async fn post(&self, id: &SocialPostId) -> Result<LinkedInPost> {
		let (view, author) = Self::AS_AUTHOR;
		let path = Self::path("posts")
			.push(id.as_str())
			.with_param(view, author);
		self.api
			.send("get post", Request::get(path), Resend::Safe)
			.await?
			.json()
	}

	/// The posts of `author`, the newest first.
	pub async fn posts(
		&self,
		author: &str,
		page: Option<PageCursor>,
	) -> Result<PostPage> {
		let start = page.as_ref().map(|page| page.as_str()).unwrap_or("0");
		let path = Self::path("posts")
			.with_param("q", "author")
			.with_param("author", author)
			.with_param("start", start)
			.with_param("count", Self::PAGE)
			.with_param("sortBy", "CREATED");
		let request =
			Request::get(path).with_header_raw("X-RestLi-Method", "FINDER");
		self.api
			.send("list posts", request, Resend::Safe)
			.await?
			.json()
	}

	/// "Post deletions are idempotent."
	pub async fn remove(&self, id: &SocialPostId) -> Result {
		let path = Self::path("posts").push(id.as_str());
		let request = Request::new(HttpMethod::Delete, path)
			.with_header_raw("X-RestLi-Method", "DELETE");
		self.api
			.send("remove post", request, Resend::Safe)
			.await
			.map(drop)
	}

	// ---- files ----

	/// An action of [`images`](https://learn.microsoft.com/en-us/linkedin/marketing/community-management/shares/images-api)
	/// or [`videos`](https://learn.microsoft.com/en-us/linkedin/marketing/community-management/shares/videos-api).
	/// Nobody sees what one makes before a post holds it.
	pub async fn act(
		&self,
		action: &str,
		resource: &str,
		method: &str,
		body: &impl Serialize,
	) -> Result<ApiResponse> {
		let path = Self::path(resource).with_param("action", method);
		let request = Request::post(path).with_json_body(body)?;
		self.api.send(action, request, Resend::Safe).await
	}

	pub async fn put_image(&self, url: Url, bytes: Bytes) -> Result {
		let request = Self::put(url, bytes);
		self.images
			.send("upload image", request, Resend::Safe)
			.await
			.map(drop)
	}

	/// Send a part of a video, answering the name it is finished by.
	pub async fn put_part(&self, url: Url, bytes: Bytes) -> Result<SmolStr> {
		let request = Self::put(url, bytes);
		let answer = self
			.parts
			.send("upload video", request, Resend::Safe)
			.await?;
		match answer.headers.first_raw("etag") {
			Some(etag) => SmolStr::from(etag.trim_matches('"')).xok(),
			None => bevybail!("LinkedIn names no part for what was uploaded"),
		}
	}

	fn put(url: Url, bytes: Bytes) -> Request {
		Request::put(url)
			.with_content_type(MediaType::Bytes)
			.with_body(bytes)
	}

	pub async fn file(&self, resource: &str, id: &str) -> Result<MediaFile> {
		let path = Self::path(resource).push(id);
		self.api
			.send("get file", Request::get(path), Resend::Safe)
			.await?
			.json()
	}

	/// Whether LinkedIn took the token and would not say.
	pub fn is_withheld(err: &BevyError) -> bool {
		err.downcast_ref::<ApiError>().is_some_and(|err| {
			matches!(
				err.failure.kind,
				ApiFailureKind::Forbidden | ApiFailureKind::MissingScope
			)
		})
	}
}
