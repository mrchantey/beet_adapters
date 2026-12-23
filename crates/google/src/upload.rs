//! [`GoogleUpload`], a file and what is said of it in one request.
use beet::prelude::*;

/// A file sent to an `upload/` path beside the JSON its method takes
/// ([Uploads](https://developers.google.com/workspace/drive/api/guides/manage-uploads)).
pub(crate) struct GoogleUpload;

impl GoogleUpload {
	/// A request to `path` of `about` and the `bytes`, a file of `media_type`,
	/// as `multipart/related`.
	#[cfg(any(
		feature = "gmail",
		feature = "google_chat",
		feature = "google_drive"
	))]
	pub fn whole(
		method: HttpMethod,
		path: Url,
		about: &impl Serialize,
		media_type: &str,
		bytes: &[u8],
	) -> Result<Request> {
		let about = serde_json::to_vec(about)?;
		// a digest of both, which neither can hold
		let digest =
			Cid::new(Cid::RAW, &[about.as_slice(), bytes].concat()).to_string();
		let boundary = format!("beet-{digest}");
		let body = [
			format!("--{boundary}\r\n").as_bytes(),
			b"content-type: application/json; charset=UTF-8\r\n\r\n",
			&about,
			format!("\r\n--{boundary}\r\n").as_bytes(),
			format!("content-type: {media_type}\r\n").as_bytes(),
			b"content-transfer-encoding: binary\r\n\r\n",
			bytes,
			format!("\r\n--{boundary}--\r\n").as_bytes(),
		]
		.concat();
		Request::new(method, path.with_param("uploadType", "multipart"))
			.with_header_raw(
				"content-type",
				&format!("multipart/related; boundary=\"{boundary}\""),
			)
			.with_body(body)
			.xok()
	}

	/// A request to `path` of `about`, for the address to send a file of this
	/// `length` to, which its `location` header answers.
	#[cfg(any(feature = "google_drive", feature = "youtube"))]
	pub fn session(
		method: HttpMethod,
		path: Url,
		about: &impl Serialize,
		media_type: &str,
		length: usize,
	) -> Result<Request> {
		Request::new(method, path.with_param("uploadType", "resumable"))
			.with_header_raw("x-upload-content-type", media_type)
			.with_header_raw("x-upload-content-length", &length.to_string())
			.with_json_body(about)
	}
}
