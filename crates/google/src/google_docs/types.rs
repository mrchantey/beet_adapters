//! What the Docs api gives, as its
//! [reference](https://developers.google.com/workspace/docs/api/reference/rest/v1/documents)
//! has it, only what is read here.
use beet::prelude::*;
use serde_json::Value as Json;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireDocument {
	pub document_id: SmolStr,
	pub title: String,
	/// Given to somebody who may edit it alone.
	pub revision_id: Option<SmolStr>,
	pub tabs: Vec<WireTab>,
	pub comments: Vec<WireThread>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireTab {
	pub tab_properties: WireTabProperties,
	pub child_tabs: Vec<WireTab>,
	pub document_tab: WireDocumentTab,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireTabProperties {
	pub tab_id: SmolStr,
	pub title: SmolStr,
	pub parent_tab_id: SmolStr,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireDocumentTab {
	pub body: WireSegment,
	pub headers: BTreeMap<SmolStr, WireSegment>,
	pub footers: BTreeMap<SmolStr, WireSegment>,
	pub footnotes: BTreeMap<SmolStr, WireSegment>,
	pub lists: HashMap<SmolStr, WireList>,
	pub inline_objects: HashMap<SmolStr, WireInlineObject>,
	pub positioned_objects: HashMap<SmolStr, WirePositionedObject>,
}

/// A body, a header, a footer or a footnote, each counting its own indexes.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(super) struct WireSegment {
	pub content: Vec<WireBlock>,
}

/// One with neither a paragraph nor a table is a section break or a table of
/// contents.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireBlock {
	pub end_index: usize,
	pub paragraph: Option<WireParagraph>,
	pub table: Option<WireTable>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireParagraph {
	pub elements: Vec<WireElement>,
	pub paragraph_style: WireParagraphStyle,
	pub bullet: Option<WireBullet>,
	/// The pictures placed on the page beside it.
	pub positioned_object_ids: Vec<SmolStr>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireParagraphStyle {
	pub named_style_type: SmolStr,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireBullet {
	pub list_id: SmolStr,
	/// Left out for the outermost.
	pub nesting_level: usize,
}

/// What is in a paragraph, one of its fields being there.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireElement {
	pub start_index: usize,
	pub text_run: Option<WireTextRun>,
	pub footnote_reference: Option<WireFootnoteReference>,
	pub horizontal_rule: Option<Json>,
	pub equation: Option<Json>,
	pub inline_object_element: Option<WireInlineObjectElement>,
	pub person: Option<WirePerson>,
	pub rich_link: Option<WireRichLink>,
	pub date_element: Option<WireDate>,
	pub dropdown: Option<WireDropdown>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireTextRun {
	pub content: String,
	pub text_style: WireTextStyle,
	/// Of what is only suggested to come.
	pub suggested_insertion_ids: Vec<SmolStr>,
	/// Of what is only suggested to go.
	pub suggested_deletion_ids: Vec<SmolStr>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireTextStyle {
	pub bold: bool,
	pub italic: bool,
	pub strikethrough: bool,
	pub baseline_offset: SmolStr,
	pub weighted_font_family: WireFont,
	pub link: Option<WireLink>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireFont {
	pub font_family: SmolStr,
}

/// One with no `url` is to a place in the document itself.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(super) struct WireLink {
	pub url: Option<SmolStr>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireFootnoteReference {
	pub footnote_id: SmolStr,
	pub footnote_number: SmolStr,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireInlineObjectElement {
	pub inline_object_id: SmolStr,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireInlineObject {
	pub inline_object_properties: WireInlineObjectProperties,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireInlineObjectProperties {
	pub embedded_object: WireEmbeddedObject,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WirePositionedObject {
	pub positioned_object_properties: WireInlineObjectProperties,
}

/// Its title and its description are together its alternative text.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(super) struct WireEmbeddedObject {
	pub title: String,
	pub description: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WirePerson {
	pub person_properties: WirePersonProperties,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(super) struct WirePersonProperties {
	/// Only where it is shown in place of the email.
	pub name: Option<SmolStr>,
	pub email: SmolStr,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireRichLink {
	pub rich_link_properties: WireRichLinkProperties,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(super) struct WireRichLinkProperties {
	pub title: SmolStr,
	pub uri: SmolStr,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireDate {
	pub date_element_properties: WireDateProperties,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireDateProperties {
	pub display_text: SmolStr,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireDropdown {
	pub dropdown_properties: WireDropdownProperties,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireDropdownProperties {
	pub display_value: SmolStr,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireTable {
	pub table_rows: Vec<WireTableRow>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireTableRow {
	pub table_cells: Vec<WireSegment>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireList {
	pub list_properties: WireListProperties,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireListProperties {
	/// The outermost first.
	pub nesting_levels: Vec<WireNestingLevel>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireNestingLevel {
	pub glyph_type: SmolStr,
}

/// A comment and what was answered to it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireThread {
	pub comment_id: SmolStr,
	pub head_post: WirePost,
	pub replies: Vec<WirePost>,
	pub status: SmolStr,
	pub plain_text_quote: String,
}

/// One that was removed has neither its words nor its author.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WirePost {
	pub post_id: SmolStr,
	pub content: String,
	pub author: WireAuthor,
	pub create_time: Option<SmolStr>,
	pub deleted: bool,
	pub comment_action: SmolStr,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireAuthor {
	/// May be absent from one who is anonymous.
	pub display_name: Option<SmolStr>,
	pub me: bool,
}

/// What a batch came to
/// ([batchUpdate](https://developers.google.com/workspace/docs/api/reference/rest/v1/documents/batchUpdate)).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireWritten {
	/// One for each request, in their order.
	pub replies: Vec<WireReply>,
	pub write_control: WireWriteControl,
	pub comment_update_state: SmolStr,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireWriteControl {
	/// The revision the document has since.
	pub required_revision_id: Option<SmolStr>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireReply {
	pub replace_all_text: WireReplaced,
	pub insert_comment: WireInsertedComment,
	pub add_comment_reply: WireAddedReply,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireReplaced {
	/// Left out for none.
	pub occurrences_changed: usize,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireInsertedComment {
	pub comment_thread: WireThread,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(super) struct WireAddedReply {
	pub post: WirePost,
}

/// A page of Drive's `files.list`, or the one its `files.copy` made
/// ([files](https://developers.google.com/workspace/drive/api/reference/rest/v3/files)).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WireFiles {
	pub files: Vec<WireFile>,
	pub next_page_token: Option<SmolStr>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WireFile {
	pub id: SmolStr,
	pub name: String,
	#[serde(default)]
	pub modified_time: Option<SmolStr>,
}

impl WireDocument {
	/// To be written to only while it is at `revision`, where one is named.
	pub fn at(mut self, revision: Option<&str>) -> Self {
		if let Some(revision) = revision {
			self.revision_id = Some(revision.into());
		}
		self
	}

	/// Every tab, one within another after it.
	pub fn all_tabs(&self) -> Vec<&WireTab> {
		fn walk<'a>(tabs: &'a [WireTab], found: &mut Vec<&'a WireTab>) {
			for tab in tabs {
				found.push(tab);
				walk(&tab.child_tabs, found);
			}
		}
		let mut found = Vec::new();
		walk(&self.tabs, &mut found);
		found
	}

	/// The tab of `id`, the first where none is named.
	///
	/// # Errors
	/// Errors where it has no such tab.
	pub fn tab(&self, id: Option<&str>) -> Result<&WireTab> {
		let mut tabs = self.all_tabs().into_iter();
		match id {
			Some(id) => tabs
				.find(|tab| tab.tab_properties.tab_id == id)
				.ok_or_else(|| {
					bevyhow!(
						"the document has no tab `{id}`, a tab's id being the \
						 one `google_docs/read` gives and not its title"
					)
				}),
			None => tabs
				.next()
				.ok_or_else(|| bevyhow!("Google gives a document of no tab")),
		}
	}
}

impl WireDocumentTab {
	/// Every part of it that holds words, by the id Google names one by, the
	/// body's being empty.
	pub fn segments(&self) -> impl Iterator<Item = (&str, &WireSegment)> {
		let others = [&self.headers, &self.footers, &self.footnotes]
			.into_iter()
			.flatten()
			.map(|(id, segment)| (id.as_str(), segment));
		core::iter::once(("", &self.body)).chain(others)
	}
}
