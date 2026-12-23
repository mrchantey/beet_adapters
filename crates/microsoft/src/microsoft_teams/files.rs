//! [`TeamsFiles`], the files of a message.
use super::ids::*;
use super::link::*;
use super::markup::*;
use super::types::*;
use crate::prelude::*;
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// Puts files where a message can hold them, and reads them there.
///
/// A picture is sent within the message. Any other file is kept in OneDrive or
/// SharePoint and linked, as Teams itself does
/// ([Send chatMessage](https://learn.microsoft.com/en-us/graph/api/chatmessage-post)).
#[derive(Clone)]
pub(super) struct TeamsFiles {
	link: TeamsLink,
	/// The [`scopes`](MicrosoftAccount::scopes) the account names, each by its
	/// name alone.
	scopes: Vec<SmolStr>,
}

/// What a message says of its files.
#[derive(Debug, Default)]
pub(super) struct TeamsAttached {
	/// Where they stand in its body.
	pub html: String,
	pub attachments: Vec<Json>,
	pub hosted: Vec<Json>,
}

impl TeamsFiles {
	/// The most bytes of pictures sent within one message, which with a third
	/// more for base64 is short of the 4 MB one request may be.
	const WITHIN: usize = 2_500_000;
	/// The most one request uploads
	/// ([Upload small files](https://learn.microsoft.com/en-us/graph/api/driveitem-put-content)).
	const LARGEST: usize = 250_000_000;
	/// The most files a message holds
	/// ([Limits](https://learn.microsoft.com/en-us/microsoftteams/limits-specifications-teams)).
	const MOST: usize = 10;
	/// Where Teams itself keeps what is sent in a chat.
	const FOLDER: &'static str = "Microsoft Teams Chat Files";
	const LOOK: &'static str =
		"nothing was said, and the file may be in OneDrive already";
	/// The least that puts a file in a drive or reads one a message links
	/// ([Upload small files](https://learn.microsoft.com/en-us/graph/api/driveitem-put-content),
	/// [Access shared items](https://learn.microsoft.com/en-us/graph/api/shares-get)).
	const SCOPE: &'static str = "Files.ReadWrite";
	/// What reaches further, and so will do as well.
	const BROADER: [&'static str; 2] =
		["Files.ReadWrite.All", "Sites.ReadWrite.All"];

	pub fn new(link: TeamsLink, account: &MicrosoftAccount) -> Self {
		Self {
			link,
			scopes: account
				.scopes
				.iter()
				.map(|scope| scope.rsplit('/').next().unwrap_or(scope).into())
				.collect(),
		}
	}

	/// That the account names a scope reaching the drives `name` would be in,
	/// a whole drive being more than to ask for unasked.
	///
	/// # Errors
	/// Errors where it does not, before anything is sent.
	fn check_reached(&self, name: &str) -> Result {
		match [Self::SCOPE]
			.iter()
			.chain(&Self::BROADER)
			.any(|scope| self.scopes.iter().any(|named| named == scope))
		{
			true => OK,
			false => bevybail!(
				"`{name}` is no picture sent within a message, so Teams keeps \
				 it in OneDrive or SharePoint, which takes `{0}`, the whole of \
				 the person's files: name it in the account's own scopes, \
				 `<MicrosoftAccount scopes=[\"{0}\"]/>`, then sign in again \
				 by `accounts/login`",
				Self::SCOPE
			),
		}
	}

	/// Put `files` where the members of `place` can read them.
	///
	/// # Errors
	/// Errors where one is too large, or is to be kept where the account names
	/// no scope for, before any is put.
	pub async fn attach(
		&self,
		place: &TeamsPlace,
		files: Vec<(String, MediaBytes)>,
	) -> Result<TeamsAttached> {
		if files.len() > Self::MOST {
			bevybail!("Teams takes {} files in a message", Self::MOST);
		}
		if let Some((_, file)) =
			files.iter().find(|(_, file)| file.len() > Self::LARGEST)
		{
			return Err(VendorThreadError::FileTooLarge {
				limit: Self::LARGEST,
				found: file.len(),
			}
			.into());
		}
		// 1. which go within the message, the rest being kept in a drive
		let mut within = 0;
		let files = files
			.into_iter()
			.map(|(name, file)| {
				let is_within = matches!(
					file.media_type(),
					MediaType::Png | MediaType::Jpeg | MediaType::Gif
				) && within + file.len() <= Self::WITHIN;
				match is_within {
					true => within += file.len(),
					false => self.check_reached(&name)?,
				}
				(name, file, is_within).xok()
			})
			.collect::<Result<Vec<_>>>()?;
		// 2. each in its order
		let mut attached = TeamsAttached::default();
		for (name, file, is_within) in files {
			if is_within {
				let id = attached.hosted.len() + 1;
				attached.html.push_str(&TeamsMarkup::picture(&format!(
					"../hostedContents/{id}/$value"
				)));
				attached.hosted.push(json!({
					"@microsoft.graph.temporaryId": id.to_string(),
					"contentBytes": BASE64_STANDARD.encode(file.bytes()),
					"contentType": file.media_type().to_string(),
				}));
				continue;
			}
			let (id, url, name) = self.keep(place, &name, file).await?;
			attached.html.push_str(&TeamsMarkup::attachment(&id));
			attached.attachments.push(json!({
				"id": id,
				"contentType": TeamsAttachment::FILE,
				"contentUrl": url,
				"name": name,
			}));
		}
		attached.xok()
	}

	/// Upload `file` beside whatever others are sent there, answering its GUID,
	/// its address and the name it was kept under.
	async fn keep(
		&self,
		place: &TeamsPlace,
		name: &str,
		file: MediaBytes,
	) -> Result<(String, SmolStr, SmolStr)> {
		let api = &self.link.api;
		let name = Self::file_name(name);
		// 1. the person's own drive, or that of the channel
		let (drive, folder) = match place {
			TeamsPlace::Chat(_) => {
				let drive = Url::coerce("me/drive");
				let folder = drive.clone().push("root:").push(Self::FOLDER);
				(drive, folder)
			}
			TeamsPlace::Channel { .. } => {
				let folder = api
					.read::<TeamsDriveItem>(
						"get files folder",
						Request::get(place.base().push("filesFolder")),
					)
					.await?;
				let Some(drive) =
					folder.parent_reference.and_then(|parent| parent.drive_id)
				else {
					bevybail!("the channel does not say where its files are");
				};
				let drive = Url::coerce("drives").push(drive);
				let folder =
					drive.clone().push("items").push(format!("{}:", folder.id));
				(drive, folder)
			}
		};
		let request = Request::new(
			HttpMethod::Put,
			folder.push(format!("{name}:")).push("content"),
		)
		.with_param("@microsoft.graph.conflictBehavior", "rename")
		.with_content_type(file.media_type().clone())
		.with_body(file.bytes().to_vec());
		let kept = api
			.act::<TeamsDriveItem>("upload file", request, Self::LOOK)
			.await?;
		// 2. what a message names it by, which only this answers
		let item = drive.push("items").push(kept.id);
		let kept = api
			.read::<TeamsDriveItem>(
				"get file",
				Request::get(item.clone())
					.with_param("$select", "id,name,eTag,webDavUrl"),
			)
			.await?;
		let id = kept.e_tag.as_deref().and_then(Self::guid);
		let (Some(id), Some(url)) = (id, kept.web_dav_url) else {
			bevybail!("OneDrive does not say how a message names its file");
		};
		// 3. a team's members can read its files, and a chat's are let
		if let TeamsPlace::Chat(chat) = place {
			self.share(chat, item).await?;
		}
		(id, url, kept.name.unwrap_or_else(|| name.into())).xok()
	}

	/// Let the others in `chat`, and nobody else, read `item`
	/// ([driveItem: invite](https://learn.microsoft.com/en-us/graph/api/driveitem-invite)).
	async fn share(&self, chat: &str, item: Url) -> Result {
		let me = self.link.me().await?;
		let recipients = self
			.link
			.members(chat)
			.await?
			.into_iter()
			.filter_map(|member| member.user_id)
			.filter(|user| *user != me.id)
			.map(|user| json!({ "objectId": user }))
			.collect::<Vec<_>>();
		if recipients.is_empty() {
			return OK;
		}
		let request =
			Request::post(item.push("invite")).with_json_body(&json!({
				"requireSignIn": true,
				"sendInvitation": false,
				"roles": ["read"],
				"recipients": recipients,
			}))?;
		self.link.api.ask("share file", request).await?;
		OK
	}

	/// Without the characters neither OneDrive nor SharePoint takes in a name
	/// ([Addressing driveItems](https://learn.microsoft.com/en-us/graph/onedrive-addressing-driveitems)).
	fn file_name(name: &str) -> String {
		let name = name.replace(
			['"', '*', ':', '<', '>', '?', '/', '\\', '|', '#', '%'],
			"_",
		);
		match name.trim_matches([' ', '.']) {
			"" => "file".into(),
			name => name.trim_start_matches('~').into(),
		}
	}

	/// The GUID within an `eTag`, ie `"{153FA47D-..},1"`.
	fn guid(tag: &str) -> Option<String> {
		let (_, tag) = tag.split_once('{')?;
		let (guid, _) = tag.split_once('}')?;
		guid.to_ascii_lowercase().xsome()
	}

	pub async fn read(&self, file: VendorFile) -> Result<MediaBytes> {
		let request = match TeamsFileRef::parse(&file.reference)? {
			// api/chatmessagehostedcontent-get, one of a message since edited
			// too
			TeamsFileRef::Hosted { thread, post, id } => Request::get(
				TeamsPlace::parse(&thread)?
					.message(&post)
					.push("hostedContents")
					.push(id)
					.push("$value"),
			)
			.with_header_raw("ConsistencyLevel", "eventual"),
			// api/shares-get, "Encoding sharing URLs"
			TeamsFileRef::Shared(url) => {
				self.check_reached(file.name.as_deref().unwrap_or(&url))?;
				Request::get(
					Url::coerce("shares")
						.push(format!(
							"u!{}",
							BASE64_URL_SAFE_NO_PAD.encode(url.as_str())
						))
						.push("driveItem")
						.push("content"),
				)
			}
		};
		let response = self.link.api.ask("read file", request).await?;
		let media_type = file
			.media_type
			.filter(|media_type| *media_type != MediaType::Bytes)
			.unwrap_or_else(|| {
				response
					.headers
					.first_raw("content-type")
					.map(MediaType::from)
					.unwrap_or(MediaType::Bytes)
					.or_sniffed(&response.body)
			});
		MediaBytes::new(media_type, response.body).xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn a_name_is_one_a_drive_takes() {
		for (name, taken) in [
			("Budget.docx", "Budget.docx"),
			("a/b:c?.txt", "a_b_c_.txt"),
			("~$lock", "$lock"),
			("..", "file"),
		] {
			TeamsFiles::file_name(name).as_str().xpect_eq(taken);
		}
	}

	#[beet::test]
	fn finds_a_guid() {
		TeamsFiles::guid("\"{153FA47D-18C9-4179-BE08-9879815A9F90},1\"")
			.unwrap()
			.as_str()
			.xpect_eq("153fa47d-18c9-4179-be08-9879815a9f90");
		TeamsFiles::guid("\"c:1\"").xpect_none();
	}
}
