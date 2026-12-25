//! [`MastodonApi`], the calls of a server's
//! [API](https://docs.joinmastodon.org/client/intro/) made here.
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The API as the account signed in.
#[derive(Debug, Clone)]
pub(crate) struct MastodonApi {
	pub api: ApiClient,
}

impl MastodonApi {
	/// Where a post shows whose answer was lost.
	const LOOK: &'static str = "look among the account's posts";
	/// The most posts of a page.
	const PAGE: usize = 40;
	/// How often a removal is tried.
	const ATTEMPTS: u32 = 3;
	/// How long a server is given to process a file.
	const PATIENCE: Duration = Duration::from_secs(10 * 60);
	/// How long a post's key is relied on. A server keeps one "for up to 1
	/// hour", and the reference names no least time.
	const KEY_LIFE: Duration = Duration::from_secs(30 * 60);
	/// What is answered to a file that is yet to be processed, `202 Accepted`,
	/// and until it is, `206 Partial content`.
	const ACCEPTED: u16 = 202;
	const PROCESSING: u16 = 206;

	/// The type a file is sent as, by its name, `video/quicktime`, `image/heic`
	/// and `image/heif` being ones a server lists and [`MediaType`] has no
	/// word for.
	pub fn media_type(path: &str) -> MediaType {
		let extension = path
			.rsplit_once('.')
			.map(|(_, extension)| extension.to_ascii_lowercase());
		match extension.as_deref() {
			Some("mov") => MediaType::other("video/quicktime"),
			Some("heic") => MediaType::other("image/heic"),
			Some("heif") => MediaType::other("image/heif"),
			_ => MediaType::from_path(path),
		}
	}

	/// Who is signed in.
	pub async fn user(&self) -> Result<User> {
		self.api
			.send(
				"read account",
				Request::get("api/v1/accounts/verify_credentials"),
				Resend::Safe,
			)
			.await?
			.json()
	}

	/// Upload a file and wait until a post may hold it, answering its id
	/// ([Upload media](https://docs.joinmastodon.org/methods/media/#v2)).
	pub async fn upload(
		&self,
		blob: &Blob,
		description: Option<&str>,
	) -> Result<SmolStr> {
		let filename = blob.path().file_name().unwrap_or("file").to_string();
		let media = MediaBytes::new(
			Self::media_type(blob.path().as_str()),
			blob.get().await?,
		);
		let mut form = Multipart::default().with_part(
			MultipartPart::new(media)
				.with_name("file")
				.with_filename(filename),
		);
		if let Some(description) = description {
			form.push(MultipartPart::field("description", description));
		}
		let (content_type, body) = form.encode_form();
		let request = Request::post("api/v2/media")
			.with_header_raw("content-type", &content_type)
			.with_body(body);
		// one whose answer was lost is a file no post holds
		let answer =
			self.api.send("upload media", request, Resend::Safe).await?;
		let Attachment { id } = answer.json()?;
		if answer.parts.status.as_u16() == Self::ACCEPTED {
			self.processed(&id).await?;
		}
		id.xok()
	}

	/// Wait until a file is processed, by
	/// [Get media attachment](https://docs.joinmastodon.org/methods/media/#get).
	async fn processed(&self, id: &str) -> Result {
		const LONGEST_PAUSE: Duration = Duration::from_secs(30);
		let mut waited = Duration::ZERO;
		let mut pause = Duration::from_secs(1);
		loop {
			let request = Request::get(Self::path("api/v1/media", id));
			let answer =
				self.api.send("get media", request, Resend::Safe).await?;
			if answer.parts.status.as_u16() != Self::PROCESSING {
				return OK;
			}
			if waited >= Self::PATIENCE {
				bevybail!(
					"the server is still processing a file after {:?}",
					Self::PATIENCE
				);
			}
			time_ext::sleep(pause).await;
			waited += pause;
			pause = (pause * 2).min(LONGEST_PAUSE);
		}
	}

	/// Drop a file no post holds, which a server before 4.4 does not offer and
	/// one that has none answers as it does.
	pub async fn drop_media(&self, id: &str) -> Result {
		let request = Request::delete(Self::path("api/v1/media", id));
		match self.api.send("delete media", request, Resend::Safe).await {
			Err(err) if !Self::is(&err, ApiFailureKind::NotFound) => Err(err),
			_ => OK,
		}
	}

	/// Make a post, once for each `key`.
	pub async fn publish(&self, new: &NewStatus, key: Uuid) -> Result<Made> {
		let request = Request::post("api/v1/statuses")
			.with_header_raw("idempotency-key", &key.to_string())
			.with_json_body(new)?;
		let until = Timestamp::now() + Self::KEY_LIFE;
		self.api
			.send("publish post", request, Resend::Keyed { until })
			.await?
			.json()
	}

	pub async fn status(&self, id: &SocialPostId) -> Result<MastodonStatus> {
		let request = Request::get(Self::path("api/v1/statuses", id.as_str()));
		self.api
			.send("get post", request, Resend::Safe)
			.await?
			.json()
	}

	/// A post that waits for its time, `None` once it does not: it is then a
	/// post of another id, which no call of the API tells.
	pub async fn scheduled(
		&self,
		id: &ScheduledId,
	) -> Result<Option<ScheduledStatus>> {
		let request =
			Request::get(Self::path("api/v1/scheduled_statuses", &id.0));
		match self
			.api
			.send("get scheduled post", request, Resend::Safe)
			.await
		{
			Err(err) if Self::is(&err, ApiFailureKind::NotFound) => None.xok(),
			answer => answer?.json::<ScheduledStatus>()?.xsome().xok(),
		}
	}

	/// A page of the account's own posts, the newest first, `before` being the
	/// id the last page ended at, and where the next begins
	/// ([Get account's statuses](https://docs.joinmastodon.org/methods/accounts/#statuses)).
	pub async fn statuses(
		&self,
		before: Option<&str>,
	) -> Result<(Vec<MastodonStatus>, Option<SmolStr>)> {
		let user = self.user().await?;
		let path = Self::path("api/v1/accounts", &user.id).push("statuses");
		let mut request = Request::get(path)
			.with_param("limit", &Self::PAGE.to_string())
			.with_param("exclude_reblogs", "true")
			.with_param("exclude_replies", "true");
		if let Some(before) = before {
			request = request.with_param("max_id", before);
		}
		let answer = self.api.send("list posts", request, Resend::Safe).await?;
		let next = answer.headers.first_raw("link").map(Self::next);
		let statuses = answer.json::<Vec<MastodonStatus>>()?;
		// one that links to no page may have another while it has posts
		let next = next
			.unwrap_or_else(|| statuses.last().map(|status| status.id.clone()));
		(statuses, next).xok()
	}

	/// The `max_id` of the page a `Link` header calls the next.
	fn next(links: &str) -> Option<SmolStr> {
		links
			.split('<')
			.filter_map(|link| link.split_once('>'))
			.find(|(_, params)| params.contains("rel=\"next\""))
			.and_then(|(url, _)| {
				Url::coerce(url).get_param("max_id").map(SmolStr::new)
			})
	}

	/// Remove a post for good, its files with it from 4.4: an older server
	/// ignores `delete_media` and may keep them for about a day
	/// ([Delete a status](https://docs.joinmastodon.org/methods/statuses/#delete)).
	pub async fn remove(&self, id: &SocialPostId) -> Result {
		let path = Self::path("api/v1/statuses", id.as_str())
			.with_param("delete_media", "true");
		self.remove_once(path, || async {
			match self.status(id).await {
				Err(err) if Self::is(&err, ApiFailureKind::NotFound) => {
					false.xok()
				}
				status => status.map(|_| true),
			}
		})
		.await
	}

	/// Remove a post that waits for its time.
	pub async fn unschedule(&self, id: &ScheduledId) -> Result {
		let path = Self::path("api/v1/scheduled_statuses", &id.0);
		self.remove_once(path, || async {
			self.scheduled(id).await?.is_some().xok()
		})
		.await
	}

	/// Delete what is at `path`. An answer that was lost is settled by looking
	/// whether it `is_there` still.
	async fn remove_once<Fut>(
		&self,
		path: Url,
		is_there: impl Fn() -> Fut,
	) -> Result
	where
		Fut: Future<Output = Result<bool>>,
	{
		let mut attempts = 0;
		loop {
			attempts += 1;
			let removed = self
				.api
				.send(
					"remove post",
					Request::delete(path.clone()),
					Resend::Once { look: Self::LOOK },
				)
				.await
				.map(drop);
			let Err(err) = removed else { return OK };
			if !Self::is(&err, ApiFailureKind::OutcomeUnknown) {
				return Err(err);
			}
			match is_there().await {
				Ok(false) => return OK,
				Ok(true) if attempts < Self::ATTEMPTS => {}
				_ => return Err(err),
			}
		}
	}

	fn path(collection: &str, id: &str) -> Url {
		Url::coerce(collection).push(id)
	}

	fn is(err: &BevyError, kind: ApiFailureKind) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.kind == kind)
	}
}
