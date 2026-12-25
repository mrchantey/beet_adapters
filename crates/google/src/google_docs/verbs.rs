//! What is asked of a document but its comments: finding one, its words, and
//! writing them.
use super::acts::*;
use super::api::*;
use super::draft::*;
use super::passage::*;
use super::text::*;
use super::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// A document's id, the part of its address between `/d/` and `/edit`.
#[derive(
	Debug,
	Clone,
	PartialEq,
	Eq,
	Hash,
	Reflect,
	StringPrimitive,
	Serialize,
	Deserialize,
)]
#[serde(try_from = "SmolStr", into = "SmolStr")]
pub struct GoogleDocId(SmolStr);

impl GoogleDocId {
	/// Errors where `id` is no such part, ie a whole address.
	pub fn parse(id: &str) -> Result<Self> {
		let is_id = !id.is_empty()
			&& id.chars().all(|letter| {
				letter.is_ascii_alphanumeric() || "-_".contains(letter)
			});
		if !is_id {
			bevybail!(
				"`{id}` is no document's id, the part of its address between \
				 `/d/` and `/edit`"
			);
		}
		Self(id.into()).xok()
	}

	/// Where a person opens it.
	pub(super) fn url(&self) -> SmolStr {
		format!("https://docs.google.com/document/d/{self}/edit").into()
	}
}

/// A document of a list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GoogleDocEntry {
	pub id: GoogleDocId,
	pub title: String,
	pub url: SmolStr,
	pub modified: Option<Timestamp>,
}

/// A document's words.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GoogleDoc {
	pub id: GoogleDocId,
	pub title: String,
	pub url: SmolStr,
	/// Names it as it stands, for a write to go through only while it does,
	/// absent where the account may not edit it. Good for a day.
	pub revision: Option<SmolStr>,
	pub tabs: Vec<GoogleDocTab>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GoogleDocTab {
	pub id: SmolStr,
	pub title: SmolStr,
	/// The tab it is within.
	pub parent: Option<SmolStr>,
	/// As Markdown.
	pub text: String,
}

/// What writing to a document left.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GoogleDocWritten {
	pub id: GoogleDocId,
	pub title: String,
	pub url: SmolStr,
	/// As [`GoogleDoc::revision`], where it is known.
	pub revision: Option<SmolStr>,
}

/// What replacing words of a document came to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GoogleDocReplaced {
	pub id: GoogleDocId,
	pub title: String,
	pub url: SmolStr,
	/// As [`GoogleDoc::revision`], where it is known.
	pub revision: Option<SmolStr>,
	/// How many places each replacement changed, in the order given.
	pub replaced: Vec<usize>,
}

/// The documents the account may see, those last changed first.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleDocsList(
	/// Only those whose title Google matches to this, by the beginning of it
	/// and never the middle of a word.
	#[param]
	title: Option<SmolStr>,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let documents = ProductMount::own_of::<GoogleDocsApi>(&cx.caller)
		.await?
		.list(title.as_deref(), page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &documents)
}

/// A document's words as Markdown, tab by tab, without its comments and what
/// is only suggested.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleDocsRead(
	/// Its id, the part of its address between `/d/` and `/edit`.
	#[param(path)]
	document: SmolStr,
	/// The id of the one tab to read, every one where left out.
	#[param]
	tab: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let id = GoogleDocId::parse(&document)?;
	let document = ProductMount::own_of::<GoogleDocsApi>(&cx.caller)
		.await?
		.read(&id)
		.await?;
	let document = cx
		.caller
		.world()
		.with(move |world: &mut World| {
			GoogleDoc::read(world, id, &document, tab.as_deref())
		})
		.await?;
	MediaBytes::serialize(MediaType::Json, &document)
}

/// Make a document of the text given, in the root folder of the account's own
/// Drive.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleDocsCreate(
	cx: ActionContext<GoogleDocsCreateInput>,
) -> Result<MediaBytes> {
	let (api, receipts) = GoogleDocsApi::with_receipts(&cx.caller).await?;
	let (title, draft) = cx.input.read(&cx.caller).await?;
	let token = GoogleDocsApi::token(cx.input.token);
	let written = api.create_once(&receipts, title, draft, token).await?;
	MediaBytes::serialize(MediaType::Json, &written)
}

/// What [`GoogleDocsCreate`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct GoogleDocsCreateInput {
	/// The `title` of the document's frontmatter where left out.
	#[serde(default)]
	pub title: Option<String>,
	/// Its words, ie as Markdown, of text and markup alone and no picture.
	pub document: String,
	/// What it is written in, Markdown where left out.
	#[serde(default)]
	pub media_type: Option<MediaType>,
	/// Names this act, so asking again makes one document. Minted where left
	/// out.
	#[serde(default)]
	pub token: Option<SmolStr>,
}

/// Copy a document, ie a template to fill by `google_docs/replace`, without
/// its comments. The copy is in the same folder, whoever shares that seeing it.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleDocsCopy(
	/// The id of the document to copy.
	#[param(path)]
	document: SmolStr,
	/// The title of the copy.
	#[param]
	title: SmolStr,
	/// Names this act, so asking again makes one copy. Minted where left out.
	#[param]
	token: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let document = GoogleDocId::parse(&document)?;
	let (api, receipts) = GoogleDocsApi::with_receipts(&cx.caller).await?;
	let token = GoogleDocsApi::token(token);
	let written = api.copy_once(&receipts, document, title, token).await?;
	MediaBytes::serialize(MediaType::Json, &written)
}

/// Write text after everything in a document, whoever can open it seeing it
/// there.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleDocsAppend(
	/// The id of the document to write to.
	#[param(path)]
	document: SmolStr,
	cx: ActionContext<Request>,
) -> Result<MediaBytes> {
	let document = GoogleDocId::parse(&document)?;
	let (api, receipts) = GoogleDocsApi::with_receipts(&cx.caller).await?;
	let input = cx.input.body.into_json::<GoogleDocsAppendInput>().await?;
	let draft = input.read(&cx.caller).await?;
	let token = GoogleDocsApi::token(input.token);
	let written = api
		.append_once(
			&receipts,
			document,
			input.tab,
			input.revision,
			draft,
			token,
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &written)
}

/// What [`GoogleDocsAppend`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct GoogleDocsAppendInput {
	/// The words to add, ie as Markdown, of text and markup alone and no
	/// picture.
	pub document: String,
	/// What they are written in, Markdown where left out.
	#[serde(default)]
	pub media_type: Option<MediaType>,
	/// The id of the tab to write to, the first where left out.
	#[serde(default)]
	pub tab: Option<SmolStr>,
	/// The revision `google_docs/read` gave, for this to be refused where the
	/// document has changed since.
	#[serde(default)]
	pub revision: Option<SmolStr>,
	/// Names this act, so asking again writes once. Minted where left out.
	#[serde(default)]
	pub token: Option<SmolStr>,
}

/// Change words of a document where they stand, in the format they have,
/// whoever can open it seeing it changed. All of the replacements are made or
/// none is.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleDocsReplace(
	/// The id of the document to change.
	#[param(path)]
	document: SmolStr,
	cx: ActionContext<Request>,
) -> Result<MediaBytes> {
	GoogleDocsReplaceInput::act(cx, &document, ReplaceMode::Edit).await
}

/// Suggest changing words of a document, which somebody who may edit it then
/// accepts or rejects. All of the replacements are suggested or none is.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleDocsSuggest(
	/// The id of the document to suggest changes to.
	#[param(path)]
	document: SmolStr,
	cx: ActionContext<Request>,
) -> Result<MediaBytes> {
	GoogleDocsReplaceInput::act(cx, &document, ReplaceMode::Suggest).await
}

/// What [`GoogleDocsReplace`] and [`GoogleDocsSuggest`] read as their JSON
/// body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct GoogleDocsReplaceInput {
	/// Made in order.
	pub replacements: Vec<GoogleDocsReplacement>,
	/// The id of the one tab to change, every one where left out.
	#[serde(default)]
	pub tab: Option<SmolStr>,
	/// The revision `google_docs/read` gave, for this to be refused where the
	/// document has changed since.
	#[serde(default)]
	pub revision: Option<SmolStr>,
	/// Names this act, so asking again changes nothing more. Minted where left
	/// out.
	#[serde(default)]
	pub token: Option<SmolStr>,
}

/// Words, and those to stand in their place.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct GoogleDocsReplacement {
	/// The words as they stand, within one paragraph and without Markdown's
	/// marks, ie `{{name}}`.
	pub find: String,
	/// Plain text, a line break in it beginning a paragraph.
	pub with: String,
	/// Change every place they are. Left out, they must be in one place alone.
	#[serde(default)]
	pub every: bool,
}

impl GoogleDoc {
	fn read(
		world: &mut World,
		id: GoogleDocId,
		document: &WireDocument,
		tab: Option<&str>,
	) -> Result<Self> {
		let tabs = match tab {
			Some(_) => vec![document.tab(tab)?],
			None => document.all_tabs(),
		};
		Self {
			url: id.url(),
			id,
			title: document.title.clone(),
			revision: document.revision_id.clone(),
			tabs: tabs
				.into_iter()
				.map(|tab| {
					let WireTabProperties {
						tab_id,
						title,
						parent_tab_id,
					} = tab.tab_properties.clone();
					GoogleDocTab {
						id: tab_id,
						title,
						parent: Some(parent_tab_id)
							.filter(|parent| !parent.is_empty()),
						text: TabText::to_markdown(&tab.document_tab, world)?,
					}
					.xok()
				})
				.collect::<Result<_>>()?,
		}
		.xok()
	}
}

impl GoogleDocsApi {
	/// How a document is named to whoever consents to a change of it.
	pub(super) async fn named(
		caller: &AsyncEntity,
		request: &Request,
	) -> Result<String> {
		let id = GoogleDocId::parse(&Verb::argument(request, "document")?)?;
		let api = ProductMount::own_of::<Self>(caller).await?;
		let title = api.heading(&id).await?.title;
		format!("`{title}` ({id}) of {}", api.account.name()).xok()
	}
}

impl GoogleDocsCreateInput {
	/// The title it is made under, and what is written in it.
	async fn read(&self, caller: &AsyncEntity) -> Result<(String, DocsDraft)> {
		let draft =
			DocsDraft::of(caller, &self.document, self.media_type.clone())
				.await?;
		let title = self
			.title
			.as_deref()
			.map(str::trim)
			.filter(|title| !title.is_empty())
			.or(draft.title.as_deref())
			.ok_or_else(|| {
				bevyhow!(
					"the document has no title: give it one, or a `title` in \
					 its frontmatter"
				)
			})?
			.to_string();
		(title, draft).xok()
	}
}

impl GoogleDocsAppendInput {
	async fn read(&self, caller: &AsyncEntity) -> Result<DocsDraft> {
		let draft =
			DocsDraft::of(caller, &self.document, self.media_type.clone())
				.await?;
		if draft.is_empty() {
			bevybail!("there is nothing to add: the document has no words");
		}
		draft.xok()
	}
}

impl GoogleDocsReplaceInput {
	async fn act(
		cx: ActionContext<Request>,
		document: &str,
		mode: ReplaceMode,
	) -> Result<MediaBytes> {
		let document = GoogleDocId::parse(document)?;
		let (api, receipts) = GoogleDocsApi::with_receipts(&cx.caller).await?;
		let input = cx.input.body.into_json::<Self>().await?;
		input.validate()?;
		let token = GoogleDocsApi::token(input.token.clone());
		let replaced = api
			.replace_once(&receipts, document, input, mode, token)
			.await?;
		MediaBytes::serialize(MediaType::Json, &replaced)
	}

	/// Refuse what could change words other than those meant, since each is
	/// made of the document as the one before leaves it.
	fn validate(&self) -> Result {
		if self.replacements.is_empty() {
			bevybail!("there is nothing to replace: give a replacement");
		}
		for (index, replacement) in self.replacements.iter().enumerate() {
			let GoogleDocsReplacement { find, .. } = replacement;
			Passages::require(find)?;
			for earlier in &self.replacements[..index] {
				if earlier.with.contains(find.as_str()) {
					bevybail!(
						"`{find}` is in what a replacement before it writes: \
						 put it first, or ask for it apart"
					);
				}
				if earlier.find.contains(find.as_str())
					|| find.contains(&earlier.find)
				{
					bevybail!(
						"`{}` and `{find}` are one within the other: ask for \
						 them apart",
						earlier.find
					);
				}
			}
		}
		OK
	}

	async fn describe(
		cx: ActionContext<Request>,
		verb: &str,
	) -> Result<String> {
		let named = GoogleDocsApi::named(&cx.caller, &cx.input).await?;
		let input = cx.input.body.into_json::<Self>().await?;
		input.validate()?;
		let replacements = input
			.replacements
			.iter()
			.map(|GoogleDocsReplacement { find, with, every }| {
				let every = if *every { "every " } else { "" };
				format!("{every}`{find}` with `{with}`")
			})
			.collect::<Vec<_>>()
			.join(", ");
		format!("{verb} in {named}: {replacements}").xok()
	}
}

impl GoogleDocsReplacement {
	/// What Google is given, without what it would take out itself.
	pub(super) fn replacement(&self) -> String {
		self.with
			.replace("\r\n", "\n")
			.chars()
			.filter(|letter| !DraftParagraph::is_taken_out(*letter))
			.collect()
	}
}

impl GoogleDocsCreate {
	pub(super) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let input = cx.input.body.into_json::<GoogleDocsCreateInput>().await?;
		let (title, draft) = input.read(&cx.caller).await?;
		let api = ProductMount::own_of::<GoogleDocsApi>(&cx.caller).await?;
		format!(
			"a new document `{title}` of {}, {}",
			api.account.name(),
			draft.summary()
		)
		.xok()
	}
}

impl GoogleDocsCopy {
	pub(super) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let title = Verb::argument(&cx.input, "title")?;
		let named = GoogleDocsApi::named(&cx.caller, &cx.input).await?;
		format!(
			"a copy called `{title}` of {named}, in its folder and seen by \
			 whoever shares that"
		)
		.xok()
	}
}

impl GoogleDocsAppend {
	pub(super) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let named = GoogleDocsApi::named(&cx.caller, &cx.input).await?;
		let input = cx.input.body.into_json::<GoogleDocsAppendInput>().await?;
		let draft = input.read(&cx.caller).await?;
		format!("add to the end of {named}, {}", draft.summary()).xok()
	}
}

impl GoogleDocsReplace {
	pub(super) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		GoogleDocsReplaceInput::describe(cx, "replace").await
	}
}

impl GoogleDocsSuggest {
	pub(super) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		GoogleDocsReplaceInput::describe(cx, "suggest replacing").await
	}
}
