//! [`DriveApi`], the requests more than one part of the adapter makes.
use super::types::*;
use crate::prelude::*;
use crate::upload::*;
use beet::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// The files one person reaches.
#[derive(Clone)]
pub(super) struct DriveApi {
	pub api: ApiClient,
}

/// What creating a file under an id came to.
pub(super) struct CreatedFile {
	pub file: DriveFile,
	/// False where the id was used already, which this very call may have done
	/// and lost the reply.
	pub is_new: bool,
	/// Drive's clock, where the file was read again.
	pub now: Option<Timestamp>,
}

impl DriveApi {
	/// The largest file sent whole beside what is said of it, any larger
	/// opening a session first
	/// ([Uploads](https://developers.google.com/workspace/drive/api/guides/manage-uploads)).
	const WHOLE: usize = 5 * 1024 * 1024;
	/// How long one call goes on trying under an id, which is used for good.
	const KEPT: Duration = Duration::from_secs(24 * 60 * 60);

	/// The path of a method, each of `segments` encoded as one.
	pub fn path<'a>(segments: impl IntoIterator<Item = &'a str>) -> Url {
		segments
			.into_iter()
			.fold(Url::coerce("drive/v3"), Url::push)
	}

	/// The path of one file, in a shared drive or not.
	fn file(id: &str) -> Url {
		Self::path(["files", id]).with_param("supportsAllDrives", "true")
	}

	/// Ask for a file as [`DriveFile`] reads it.
	fn with_fields(request: Request) -> Request {
		request.with_param("fields", DriveFile::FIELDS)
	}

	/// What `request` answers.
	pub async fn send<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
		resend: Resend,
	) -> Result<T> {
		self.api.send(action, request, resend).await?.json::<T>()
	}

	/// A file as it stands, in the trash or not, and when Drive says that was.
	pub async fn look(
		&self,
		id: &str,
	) -> Result<(DriveFile, Option<Timestamp>)> {
		let request = Self::with_fields(Request::get(Self::file(id)));
		let answer = self.api.send("get file", request, Resend::Safe).await?;
		let now = answer
			.headers
			.first_raw("date")
			.and_then(Timestamp::parse_http_date);
		(answer.json::<DriveFile>()?, now).xok()
	}

	/// A file, one in the trash being none.
	pub async fn find(&self, id: &str) -> Result<Option<DriveFile>> {
		match self.look(id).await {
			Ok((file, _)) => (!file.trashed).then_some(file).xok(),
			Err(err) if Self::is(&err, ApiFailureKind::NotFound) => None.xok(),
			Err(err) => Err(err),
		}
	}

	/// [`find`](Self::find), for what must be there.
	pub async fn get(&self, id: &str) -> Result<DriveFile> {
		self.find(id)
			.await?
			.ok_or_else(|| self.missing("get file", id))
	}

	/// One page of the files `query` finds, or of every one, none of the trash.
	pub async fn list(
		&self,
		query: Option<&str>,
		page: Option<&str>,
	) -> Result<DriveFilePage> {
		let query = query
			.into_iter()
			.chain(["trashed = false"])
			.collect::<Vec<_>>()
			.join(" and ");
		let fields = format!(
			"nextPageToken,incompleteSearch,files({})",
			DriveFile::FIELDS
		);
		let mut request = Request::get(Self::path(["files"]))
			.with_param("q", &query)
			.with_param("fields", &fields)
			.with_param("pageSize", "100")
			// else only what this account has opened of a shared drive
			.with_param("corpora", "allDrives")
			.with_param("supportsAllDrives", "true")
			.with_param("includeItemsFromAllDrives", "true");
		if let Some(page) = page {
			request = request.with_param("pageToken", page);
		}
		let found = self
			.send::<DriveFilePage>("list files", request, Resend::Safe)
			.await?;
		match found.incomplete_search {
			// a file left out would read as one that is not there
			true => Err(self.error(
				"list files",
				ApiFailureKind::Unavailable,
				"Drive could not search every shared drive",
			)),
			false => found.xok(),
		}
	}

	/// The files of a folder by one name, the oldest first and then the lowest
	/// id, so that everybody calls the same one the first.
	pub async fn named(
		&self,
		folder: &str,
		name: &str,
	) -> Result<Vec<DriveFile>> {
		let query = format!(
			"{} in parents and name = {}",
			Self::quote(folder),
			Self::quote(name)
		);
		let mut found = Vec::new();
		let mut page = None::<SmolStr>;
		loop {
			let next = self.list(Some(&query), page.as_deref()).await?;
			found.extend(next.files);
			page = next.next_page_token;
			if page.is_none() {
				break;
			}
		}
		// Drive may match a name in another case
		found.retain(|file| file.name == name);
		found.sort_by(|one, other| {
			(one.created(), &one.id).cmp(&(other.created(), &other.id))
		});
		found.xok()
	}

	/// `text` as a query's value
	/// ([Query terms](https://developers.google.com/workspace/drive/api/guides/ref-search-terms)).
	pub fn quote(text: &str) -> String {
		format!("'{}'", text.replace('\\', "\\\\").replace('\'', "\\'"))
	}

	/// Ids nobody else has, for files to be created under.
	pub async fn reserve<const COUNT: usize>(
		&self,
	) -> Result<[SmolStr; COUNT]> {
		let request = Request::get(Self::path(["files", "generateIds"]))
			.with_param("count", &COUNT.to_string());
		self.send::<DriveIds>("reserve id", request, Resend::Safe)
			.await?
			.ids
			.try_into()
			.map_err(|ids: Vec<SmolStr>| {
				bevyhow!("Drive reserved {} ids of {COUNT}", ids.len())
			})
	}

	/// What `path` answers as it is.
	pub async fn bytes(
		&self,
		action: &'static str,
		path: Url,
	) -> Result<MediaBytes> {
		let answer = self
			.api
			.send(action, Request::get(path), Resend::Safe)
			.await?;
		let media_type = answer
			.headers
			.first_raw("content-type")
			.map(MediaType::from_content_type)
			.unwrap_or(MediaType::Bytes);
		MediaBytes::new(media_type, answer.body).xok()
	}

	/// Create a file under an id of [`reserve`](Self::reserve)'s, so once
	/// however often it is asked for.
	pub async fn create(
		&self,
		id: &str,
		mut about: Json,
		body: Option<&MediaBytes>,
	) -> Result<CreatedFile> {
		about["id"] = id.into();
		let resend = Resend::Keyed {
			until: Timestamp::now() + Self::KEPT,
		};
		let path = Url::coerce("drive/v3/files");
		let created = match body {
			Some(body) => {
				self.upload(HttpMethod::Post, path, &about, body, resend)
					.await
			}
			None => {
				let path = path.with_param("supportsAllDrives", "true");
				let request = Request::post(path).with_json_body(&about)?;
				self.send("create file", Self::with_fields(request), resend)
					.await
			}
		};
		match created {
			Err(err) if Self::is(&err, ApiFailureKind::Conflict) => {
				let (file, now) = self.look(id).await?;
				CreatedFile {
					file,
					is_new: false,
					now,
				}
				.xok()
			}
			created => CreatedFile {
				file: created?,
				is_new: true,
				now: None,
			}
			.xok(),
		}
	}

	/// New bytes for a file.
	pub async fn replace(
		&self,
		id: &str,
		body: &MediaBytes,
	) -> Result<DriveFile> {
		let path = Url::coerce("drive/v3/files").push(id);
		let about = json!({ "mimeType": body.media_type().as_str() });
		let resend = GoogleReader::repeatable();
		self.upload(HttpMethod::Patch, path, &about, body, resend)
			.await
	}

	/// Change what is said of a file and not its bytes, moving it from one
	/// folder to another where `moved` has them.
	pub async fn patch(
		&self,
		action: &'static str,
		id: &str,
		about: &Json,
		moved: Option<(Option<&str>, &str)>,
	) -> Result<DriveFile> {
		let mut request =
			Request::patch(Self::file(id)).with_json_body(about)?;
		if let Some((from, to)) = moved {
			request = request.with_param("addParents", to);
			if let Some(from) = from {
				request = request.with_param("removeParents", from);
			}
		}
		let resend = GoogleReader::repeatable();
		self.send(action, Self::with_fields(request), resend).await
	}

	/// Send bytes to the method at `path`.
	async fn upload(
		&self,
		method: HttpMethod,
		path: Url,
		about: &Json,
		body: &MediaBytes,
		resend: Resend,
	) -> Result<DriveFile> {
		let path = Url::coerce(format!("upload/{path}"))
			.with_param("supportsAllDrives", "true")
			.with_param("fields", DriveFile::FIELDS);
		let media_type = body.media_type().as_str();
		// 1. all in one, where it is small
		if body.bytes().len() <= Self::WHOLE {
			let request = GoogleUpload::whole(
				method,
				path,
				about,
				media_type,
				body.bytes(),
			)?;
			return self.send("upload file", request, resend).await;
		}
		// 2. else to a session, which only takes the bytes
		let request = GoogleUpload::session(
			method,
			path,
			about,
			media_type,
			body.bytes().len(),
		)?;
		let session =
			self.api.send("open upload", request, Resend::Safe).await?;
		let Some(session) = session.headers.first_raw("location") else {
			return Err(self.error(
				"open upload",
				ApiFailureKind::Invalid,
				"Drive names no session to upload to",
			));
		};
		let request = Request::put(Url::parse(session)?)
			.with_header_raw("content-type", media_type)
			.with_body(body.bytes().clone());
		self.send("upload file", request, resend).await
	}

	pub fn is(err: &BevyError, kind: ApiFailureKind) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.kind == kind)
	}

	/// Whether Google refused with this `reason`.
	pub fn is_refused(err: &BevyError, reason: &str) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.code == reason)
	}

	fn missing(&self, action: &'static str, id: &str) -> BevyError {
		let message = format!("there is no file `{id}`");
		self.error(action, ApiFailureKind::NotFound, message)
	}

	/// The error of a call that was answered and not as asked.
	pub fn error(
		&self,
		action: &'static str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: self.api.product().into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}
}
