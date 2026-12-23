//! [`DropboxUpload`], how a file's bytes are put in a Dropbox.
use crate::client::*;
use crate::content_hash::*;
use crate::types::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// Bytes, and where they are to be.
pub(crate) struct DropboxUpload {
	/// A path, or the id of the file they are put over.
	pub path: String,
	pub body: MediaBytes,
	pub over: UploadOver,
}

/// What a file is put over
/// ([`WriteMode`](https://github.com/dropbox/dropbox-api-spec/blob/main/files.stone)).
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum UploadOver {
	/// Nothing: refused where there is something of its name.
	Nothing,
	/// The file there, whatever it holds.
	File,
	/// The file there while it is at this version.
	Version(FileVersion),
}

impl DropboxUpload {
	/// The size past which a file is uploaded in parts, so a connection lost
	/// costs one of them, and the size of each: under the 150 MiB one request
	/// takes, and a multiple of the 4 MiB a
	/// [`ContentHash`] is made of.
	pub const PART: usize = 16 * 1024 * 1024;
	pub const LOOK: &'static str = "look in the folder it was put in";

	/// Put them there, once.
	pub async fn send(&self, client: &DropboxClient) -> Result<WireFile> {
		match self.body.len() <= Self::PART {
			true => self.whole(client).await,
			false => self.parts(client).await,
		}
	}

	/// Where they are to be, and what it is refused over: never renamed, and
	/// for the same bytes too, which would else pass as written.
	fn commit(&self) -> Json {
		let (mode, is_strict) = match &self.over {
			UploadOver::Nothing => (json!("add"), true),
			UploadOver::File => (json!("overwrite"), false),
			UploadOver::Version(version) => (
				json!({ ".tag": "update", "update": version.as_str() }),
				true,
			),
		};
		json!({
			"path": self.path,
			"mode": mode,
			"autorename": false,
			"strict_conflict": is_strict,
		})
	}

	/// ([upload](https://docs.dropboxapi.com/dropbox-api/api-reference/user-endpoints/files/upload)).
	async fn whole(&self, client: &DropboxClient) -> Result<WireFile> {
		let mut arg = self.commit();
		let hash = ContentHash::new(self.body.bytes())?;
		arg["content_hash"] = hash.as_str().into();
		client
			.content(
				"upload file",
				"files/upload",
				&arg,
				Some(self.body.bytes().clone()),
				Resend::Once { look: Self::LOOK },
			)
			.await?
			.json()
	}

	/// By a [session](https://docs.dropboxapi.com/dropbox-api/api-reference/user-endpoints/files/upload-session-start),
	/// which keeps nothing until it is finished.
	async fn parts(&self, client: &DropboxClient) -> Result<WireFile> {
		let (action, bytes) = ("upload file", self.body.bytes());
		let mut session = None::<SmolStr>;
		for start in (0..bytes.len()).step_by(Self::PART) {
			let end = (start + Self::PART).min(bytes.len());
			let part = bytes.slice(start..end);
			let hash = ContentHash::new(&part)?;
			let mut arg = json!({ "content_hash": hash.as_str() });
			let Some(session_id) = &session else {
				// 1. the first part opens one
				let route = "files/upload_session/start";
				session = client
					.content(action, route, &arg, Some(part), Resend::Safe)
					.await?
					.json::<WireSession>()?
					.session_id
					.xsome();
				continue;
			};
			arg["cursor"] =
				json!({ "session_id": session_id, "offset": start });
			// 2. each after it goes on from where it left off
			let route = "files/upload_session/append_v2";
			let sent = client
				.content(action, route, &arg, Some(part), Resend::Safe)
				.await;
			match sent {
				Ok(_) => {}
				// it has this part, its first answer lost. Had it less, the
				// next would be refused too
				Err(err)
					if DropboxClient::code(&err)
						.starts_with("incorrect_offset") => {}
				Err(err) => return Err(err),
			}
		}
		// 3. and a finish holding none of them makes the file: one refused
		// keeps what it was sent, so only an empty one can be asked again
		let Some(session_id) = session else {
			bevybail!("a file uploaded in parts has a session");
		};
		let arg = json!({
			"cursor": { "session_id": session_id, "offset": bytes.len() },
			"commit": self.commit(),
		});
		let route = "files/upload_session/finish";
		let resend = Resend::Once { look: Self::LOOK };
		client
			.content(action, route, &arg, Some(Bytes::new()), resend)
			.await?
			.json()
	}
}
