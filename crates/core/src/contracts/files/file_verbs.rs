//! The files contract's routes.
use crate::prelude::*;
use beet::prelude::*;

/// A file or folder, by its id or its path, `null` where there is none.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn FilesGet(
	/// Its id.
	#[param]
	id: Option<SmolStr>,
	/// Or its path from the drive's root, ie `site/index.html`.
	#[param]
	path: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let drive = FileDrive::of(&cx.caller).await?;
	let entry = match (id, path) {
		(Some(id), None) => drive.get(FileId::parse(&id)?).await?,
		(None, Some(path)) => drive.resolve(&FwdPath::new(path)?).await?,
		_ => bevybail!("name one item, by `--id` or by `--path`"),
	};
	MediaBytes::serialize(MediaType::Json, &entry)
}

/// What a folder holds, in no promised order.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn FilesList(
	/// The folder's id, or `root`.
	#[param(path)]
	folder: SmolStr,
	/// Where to go on from, a last answer's `next`.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let entries = FileDrive::of(&cx.caller)
		.await?
		.list(folder.parse()?, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &entries)
}

/// Every item of one name in a folder, the one a path means first.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn FilesFind(
	/// The folder's id, or `root`.
	#[param(path)]
	folder: SmolStr,
	/// The name, its extension included.
	#[param]
	name: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let entries = FileDrive::of(&cx.caller)
		.await?
		.find(folder.parse()?, name)
		.await?;
	MediaBytes::serialize(MediaType::Json, &entries)
}

/// What [`FilesSearch`] reads as its JSON body, its text being in no log.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilesSearchInput {
	pub text: SmolStr,
	#[serde(default)]
	pub page: Option<PageCursor>,
}

/// The items whose name or content holds a text, as the product matches them.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn FilesSearch(
	cx: ActionContext<FilesSearchInput>,
) -> Result<MediaBytes> {
	let entries = FileDrive::of(&cx.caller)
		.await?
		.search(cx.input.text, cx.input.page)
		.await?;
	MediaBytes::serialize(MediaType::Json, &entries)
}

/// A file's bytes.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn FilesRead(
	/// The file's id.
	#[param(path)]
	id: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	FileDrive::of(&cx.caller)
		.await?
		.read(FileId::parse(&id)?)
		.await
}

/// A vendor's document as one of the formats `files/get` lists for it.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn FilesExport(
	/// The document's id.
	#[param(path)]
	id: SmolStr,
	/// The media type, ie `text/markdown`.
	#[param]
	format: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	FileDrive::of(&cx.caller)
		.await?
		.export(FileId::parse(&id)?, MediaType::from_content_type(&format))
		.await
}

/// What [`FilesCreate`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilesCreateInput {
	pub folder: FileFolder,
	pub file: FileArgument,
	/// Names this act, so asking again creates once. Minted where left out.
	#[serde(default)]
	pub token: Option<SmolStr>,
}

/// Add a file to a folder, never replacing one.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn FilesCreate(
	cx: ActionContext<FilesCreateInput>,
) -> Result<MediaBytes> {
	let drive = FileDrive::of(&cx.caller).await?;
	let name =
		cx.input.file.name().ok_or_else(|| {
			bevyhow!("a file given as base64 needs its `name`")
		})?;
	let body = cx.input.file.read(&cx.caller).await?;
	let input = cx.input;
	let token = input
		.token
		.map(CallToken::new)
		.unwrap_or_else(CallToken::mint);
	let entry = drive.create(input.folder, name, body, token).await?;
	MediaBytes::serialize(MediaType::Json, &entry)
}

/// Add a folder.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn FilesCreateFolder(
	/// The id of the folder it goes in, or `root`.
	#[param(path)]
	folder: SmolStr,
	/// What it is called.
	#[param]
	name: SmolStr,
	/// Names this act, so asking again creates once. Minted where left out.
	#[param]
	token: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let token = token.map(CallToken::new).unwrap_or_else(CallToken::mint);
	let entry = FileDrive::of(&cx.caller)
		.await?
		.create_folder(folder.parse()?, name, token)
		.await?;
	MediaBytes::serialize(MediaType::Json, &entry)
}

/// What [`FilesReplace`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilesReplaceInput {
	pub id: FileId,
	/// The new bytes, its name left as it is.
	pub file: FileArgument,
	/// Refused where the file is no longer this version.
	#[serde(default)]
	pub expected: Option<FileVersion>,
}

/// Replace a file's bytes, its id and name kept.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn FilesReplace(
	cx: ActionContext<FilesReplaceInput>,
) -> Result<MediaBytes> {
	let drive = FileDrive::of(&cx.caller).await?;
	let body = cx.input.file.read(&cx.caller).await?;
	let input = cx.input;
	let entry = drive.replace(input.id, body, input.expected).await?;
	MediaBytes::serialize(MediaType::Json, &entry)
}

/// Put a file, or a folder and all it holds, in the product's trash.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn FilesTrash(
	/// The item's id.
	#[param(path)]
	id: SmolStr,
	/// Refuse where the file is no longer this version.
	#[param]
	expected: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let expected = expected
		.map(|version| FileVersion::parse(&version))
		.transpose()?;
	FileDrive::of(&cx.caller)
		.await?
		.trash(FileId::parse(&id)?, expected)
		.await?;
	MediaBytes::serialize(MediaType::Json, &())
}

/// Move an item, rename it, or both. A shared folder shows it to others.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn FilesMove(
	/// The item's id.
	#[param(path)]
	id: SmolStr,
	/// The folder it goes into, an id or `root`, its own where left out.
	#[param]
	folder: Option<SmolStr>,
	/// Its new name, its own where left out.
	#[param]
	name: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	if folder.is_none() && name.is_none() {
		bevybail!("name a `--folder` to move to, a new `--name`, or both");
	}
	let drive = FileDrive::of(&cx.caller).await?;
	let entry = drive
		.get(FileId::parse(&id)?)
		.await?
		.ok_or_else(|| bevyhow!("there is no item `{id}`"))?;
	let folder = match folder {
		Some(folder) => folder.parse()?,
		None => entry.parent.ok_or_else(|| {
			bevyhow!("the folder of `{id}` cannot be seen, so name one")
		})?,
	};
	let moved = drive
		.relocate(entry.id, folder, name.unwrap_or(entry.name))
		.await?;
	MediaBytes::serialize(MediaType::Json, &moved)
}

/// What a call would move, from which folder into which and under what name,
/// for whoever is asked to consent to it.
pub(super) async fn describe_move(
	cx: ActionContext<Request>,
) -> Result<String> {
	let id = FileId::parse(&Verb::argument(&cx.input, "id")?)?;
	let folder = Verb::find_argument(&cx.input, "folder")?;
	let name = Verb::find_argument(&cx.input, "name")?;
	let drive = FileDrive::of(&cx.caller).await?;
	let entry = drive
		.get(id.clone())
		.await?
		.ok_or_else(|| bevyhow!("there is no item `{id}`"))?;
	let mut line = format!("`{}`", entry.name);
	if let Some(parent) = &entry.parent {
		line.push_str(&format!(", in {}", folder_line(&drive, parent).await?));
	}
	if let Some(folder) = folder {
		let folder = folder.parse::<FileFolder>()?;
		line.push_str(&format!(
			", moved into {}",
			folder_line(&drive, &folder).await?
		));
	}
	if let Some(name) = name {
		line.push_str(&format!(", renamed `{name}`"));
	}
	line.xok()
}

/// A folder by its name, by its id where this account cannot see it.
async fn folder_line(drive: &FileDrive, folder: &FileFolder) -> Result<String> {
	let FileFolder::Id(id) = folder else {
		return "the top folder".to_string().xok();
	};
	match drive.get(id.clone()).await? {
		Some(found) => format!("the folder `{}`", found.name),
		None => format!("the folder of id `{id}`"),
	}
	.xok()
}
