//! [`DriveEditor`], what only the Drive api does of an editor's files.
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// The files of one editor in the Drive one person reaches.
#[derive(Clone)]
pub(crate) struct DriveEditor {
	/// `www.googleapis.com`
	pub api: ApiClient,
	/// The type of file the editor makes, ie `document`
	/// ([Google Workspace & Google Drive supported MIME types](https://developers.google.com/workspace/drive/api/guides/mime-types)).
	pub kind: &'static str,
}

/// A page of Drive's `files.list`, or the one its `files.copy` made
/// ([files](https://developers.google.com/workspace/drive/api/reference/rest/v3/files)).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct WireDriveFiles {
	files: Vec<DriveFile>,
	next_page_token: Option<SmolStr>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DriveFile {
	pub id: SmolStr,
	pub name: String,
	#[serde(default)]
	pub modified_time: Option<SmolStr>,
}

impl DriveEditor {
	/// Those the account may see, those last changed first
	/// ([files.list](https://developers.google.com/workspace/drive/api/reference/rest/v3/files/list)).
	pub async fn list(
		&self,
		title: Option<&str>,
		page: Option<PageCursor>,
	) -> Result<(Vec<DriveFile>, Option<PageCursor>)> {
		let mut query = format!(
			"mimeType = 'application/vnd.google-apps.{}' and trashed = false",
			self.kind
		);
		if let Some(title) = title {
			let title = title.replace('\\', "\\\\").replace('\'', "\\'");
			query.push_str(&format!(" and name contains '{title}'"));
		}
		let mut request = Request::get("drive/v3/files")
			.with_param("q", &query)
			.with_param("orderBy", "modifiedTime desc")
			.with_param("pageSize", "100")
			.with_param("fields", "nextPageToken,files(id,name,modifiedTime)")
			.with_param("supportsAllDrives", "true")
			.with_param("includeItemsFromAllDrives", "true");
		if let Some(page) = &page {
			request = request.with_param("pageToken", page.as_str());
		}
		let found = self
			.api
			.send("list files", request, Resend::Safe)
			.await?
			.json::<WireDriveFiles>()?;
		(found.files, found.next_page_token.map(PageCursor::new)).xok()
	}

	/// Copy a file into the folder it is in, where the account can find that,
	/// and none of its comments. Drive copies whatever `file` is, so what it is is for the caller to know
	/// ([files.copy](https://developers.google.com/workspace/drive/api/reference/rest/v3/files/copy)).
	pub async fn copy(&self, file: &str, title: &str) -> Result<DriveFile> {
		let path = Url::coerce("drive/v3/files")
			.push(file)
			.push("copy")
			.with_param("supportsAllDrives", "true")
			.with_param("copyComments", "false")
			.with_param("fields", "id,name");
		let request =
			Request::post(path).with_json_body(&json!({ "name": title }))?;
		self.api
			.send("copy file", request, Resend::Once {
				look: "look for the copy by its title",
			})
			.await?
			.json()
	}
}

impl DriveFile {
	pub fn modified(&self) -> Option<Timestamp> {
		self.modified_time
			.as_deref()
			.and_then(Timestamp::parse_rfc3339)
	}
}
