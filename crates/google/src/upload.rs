//! [`GoogleUpload`], a file and what is said of it in one request.
use beet::prelude::*;

/// A file sent to an `upload/` path beside the JSON its method takes, as
/// `multipart/related`
/// ([Uploads](https://developers.google.com/workspace/gmail/api/guides/uploads)).
pub(crate) struct GoogleUpload;

impl GoogleUpload {
	/// A `POST` to `path` of `about` and the `bytes`, a file of `media_type`.
	pub fn post(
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
		Request::post(path.with_param("uploadType", "multipart"))
			.with_header_raw(
				"content-type",
				&format!("multipart/related; boundary=\"{boundary}\""),
			)
			.with_body(body)
			.xok()
	}
}
