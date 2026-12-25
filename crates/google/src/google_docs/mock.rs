//! A stand-in for a person's documents, answering as the
//! [reference](https://developers.google.com/workspace/docs/api/reference/rest)
//! has each method, with Drive's
//! [listing](https://developers.google.com/workspace/drive/api/reference/rest/v3/files/list)
//! and [copying](https://developers.google.com/workspace/drive/api/reference/rest/v3/files/copy)
//! beside them.
//!
//! What no page says is assumed as follows: a refusal is of the form Google's
//! other products give, a comment leaves the revision as it is, a table's new
//! cells take after the paragraph it was put in, `replaceAllText` reaches
//! headers, footnotes and what is suggested to go, in the style of the first
//! letter replaced, a link that goes leaves the style before it whatever else
//! the request resets, whoever may only comment writes comments and suggests
//! nothing, no revision answers them, a copy has every tab, and a title is
//! found by the beginning of any word of it.
use super::acts::*;
use super::api::*;
use super::draft::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use core::ops::Range;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;

#[derive(Clone)]
struct GoogleDocsMock(Arc<Mutex<Shelf>>);

#[derive(Clone, Default)]
struct Shelf {
	documents: Vec<MockDocument>,
	/// How many ids were made.
	made: usize,
	/// Words a person adds to a document as the next write to it arrives.
	meanwhile: Option<&'static str>,
	/// Keep no comment and no suggestion from here.
	loses_comments: bool,
	/// Find none of the words to replace from here.
	replaces_none: bool,
	/// Refuse every write from here, whatever its revision.
	refuses: bool,
	/// How many writes arrived.
	writes: usize,
}

#[derive(Clone, Default)]
struct MockDocument {
	id: String,
	title: String,
	revision: usize,
	access: MockAccess,
	is_trashed: bool,
	is_document: bool,
	tabs: Vec<MockTab>,
	threads: Vec<Json>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum MockAccess {
	#[default]
	Edit,
	Comment,
	View,
}

#[derive(Clone, Default)]
struct MockTab {
	id: String,
	title: String,
	parent: Option<String>,
	/// The body first, whose id is empty.
	segments: Vec<MockSegment>,
	/// The preset of each list.
	lists: Vec<&'static str>,
	/// Its `inlineObjects` and `positionedObjects`.
	objects: Json,
}

#[derive(Clone, Default)]
struct MockSegment {
	id: String,
	/// `headers`, `footers`, `footnotes`, or `body`.
	kind: &'static str,
	/// One for each index.
	units: Vec<Unit>,
}

/// What is at one index
/// ([Structure](https://developers.google.com/workspace/docs/api/concepts/structure)).
#[derive(Clone, PartialEq)]
struct Unit {
	kind: UnitKind,
	/// The text's style, else nothing.
	style: Json,
	/// Whether it is only suggested, or only suggested to go.
	suggested: Option<&'static str>,
}

#[derive(Clone, PartialEq)]
enum UnitKind {
	/// Half of a letter, or the whole of one.
	Text(u16),
	/// Ends a paragraph, of a style and maybe a bullet, its list and level.
	End {
		style: Json,
		bullet: Option<(usize, usize)>,
	},
	/// A `ParagraphElement` other than text.
	Object(Json),
	Section,
	Table,
	Row,
	Cell,
	TableEnd,
}

struct DocsRefusal(u16, &'static str, String);

type Answered<T = Json> = Result<T, DocsRefusal>;

impl DocsRefusal {
	fn invalid(message: impl Into<String>) -> Self {
		Self(400, "INVALID_ARGUMENT", message.into())
	}

	fn not_found() -> Self {
		Self(404, "NOT_FOUND", "Requested entity was not found.".into())
	}

	fn forbidden() -> Self {
		Self(
			403,
			"PERMISSION_DENIED",
			"The caller does not have permission".into(),
		)
	}

	fn body(&self) -> Json {
		json!({"error": {
			"code": self.0, "status": self.1, "message": self.2,
		}})
	}

	fn respond(&self, body: &Json) -> Response {
		Response::with_json(body)
			.unwrap()
			.with_status(StatusCode::new(self.0))
	}
}

/// Refuse a field Google does not know, as it does.
fn require_known(asked: &Json, known: &[&str]) -> Answered<()> {
	let fields = asked
		.as_object()
		.ok_or_else(|| DocsRefusal::invalid("not an object"))?;
	match fields.keys().find(|key| !known.contains(&key.as_str())) {
		Some(key) => Err(DocsRefusal::invalid(format!(
			"Invalid JSON payload received. Unknown name \"{key}\": Cannot \
			 find field."
		))),
		None => Ok(()),
	}
}

fn number(value: &Json) -> Answered<usize> {
	value
		.as_u64()
		.map(|number| number as usize)
		.ok_or_else(|| DocsRefusal::invalid("not a number"))
}

impl Unit {
	fn new(kind: UnitKind) -> Self {
		Self {
			kind,
			style: json!({}),
			suggested: None,
		}
	}

	fn end(style: &str) -> Self {
		Self::new(UnitKind::End {
			style: json!({ "namedStyleType": style }),
			bullet: None,
		})
	}

	fn text(text: &str, style: &Json) -> Vec<Self> {
		text.encode_utf16()
			.map(|unit| Self {
				style: style.clone(),
				..Self::new(UnitKind::Text(unit))
			})
			.collect()
	}

	/// Whether it is of a paragraph.
	fn is_inline(&self) -> bool {
		matches!(
			self.kind,
			UnitKind::Text(_) | UnitKind::End { .. } | UnitKind::Object(_)
		)
	}
}

impl MockSegment {
	/// The paragraph holding `index`, its end within it.
	fn paragraph(&self, index: usize) -> Answered<Range<usize>> {
		if !self.units.get(index).is_some_and(Unit::is_inline) {
			return Err(DocsRefusal::invalid(format!(
				"Index {index} must be inside the bounds of an existing \
				 paragraph."
			)));
		}
		let is_end = |unit: &Unit| matches!(unit.kind, UnitKind::End { .. });
		let start = self.units[..index]
			.iter()
			.rposition(|unit| is_end(unit) || !unit.is_inline())
			.map_or(0, |index| index + 1);
		let end = index + self.units[index..].iter().position(is_end).unwrap();
		Ok(start..end + 1)
	}

	/// Every paragraph that overlaps `range`.
	fn paragraphs(&self, range: Range<usize>) -> Vec<Range<usize>> {
		let mut found = Vec::new();
		let mut index = range.start;
		while index < range.end {
			match self.paragraph(index) {
				Ok(paragraph) => {
					index = paragraph.end;
					found.push(paragraph);
				}
				Err(_) => index += 1,
			}
		}
		found
	}

	fn is_in_table(&self, index: usize) -> bool {
		let count = |kind: UnitKind| {
			self.units[..index]
				.iter()
				.filter(|unit| unit.kind == kind)
				.count()
		};
		count(UnitKind::Table) > count(UnitKind::TableEnd)
	}

	fn end_mut(
		&mut self,
		paragraph: &Range<usize>,
	) -> (&mut Json, &mut Option<(usize, usize)>) {
		match &mut self.units[paragraph.end - 1].kind {
			UnitKind::End { style, bullet } => (style, bullet),
			_ => unreachable!("a paragraph ends"),
		}
	}

	/// What `text` a paragraph holds, a unit that is none as one that no text
	/// has.
	fn words(&self, paragraph: &Range<usize>) -> Vec<u16> {
		self.units[paragraph.clone()]
			.iter()
			.map(|unit| match unit.kind {
				UnitKind::Text(unit) => unit,
				_ => 0,
			})
			.collect()
	}

	fn find(&self, words: &str) -> Vec<Range<usize>> {
		let words = words.encode_utf16().collect::<Vec<_>>();
		self.paragraphs(0..self.units.len())
			.into_iter()
			.flat_map(|paragraph| {
				let held = self.words(&paragraph);
				let mut found = Vec::new();
				let mut index = 0;
				while index + words.len() <= held.len() {
					match held[index..].starts_with(&words) {
						true => {
							let start = paragraph.start + index;
							found.push(start..start + words.len());
							index += words.len();
						}
						false => index += 1,
					}
				}
				found
			})
			.collect()
	}

	/// Put text in, each newline ending a paragraph like the one it is in.
	fn insert(&mut self, index: usize, text: &str) -> Answered<usize> {
		let paragraph = self.paragraph(index)?;
		let end = self.units[paragraph.end - 1].clone();
		let like = match index > paragraph.start {
			true => &self.units[index - 1],
			false => &self.units[index],
		};
		let style = like.style.clone();
		let units = text
			.chars()
			// "will be stripped out of the inserted text"
			.filter(|letter| {
				!matches!(
					letter,
					'\0'..='\u{8}' | '\u{c}'..='\u{1f}'
						| '\u{e000}'..='\u{f8ff}'
				)
			})
			.flat_map(|letter| match letter {
				'\n' => {
					let mut end = Unit {
						style: style.clone(),
						..end.clone()
					};
					// "not settable on newline characters"
					end.style.as_object_mut().unwrap().remove("link");
					vec![end]
				}
				letter => Unit::text(&letter.to_string(), &style),
			})
			.collect::<Vec<_>>();
		let count = units.len();
		self.units.splice(index..index, units);
		Ok(count)
	}

	/// `StructuralElement`s, or a cell's, from `index` on.
	fn content(&self, index: &mut usize, is_final: bool) -> Vec<Json> {
		let mut content = Vec::new();
		while let Some(unit) = self.units.get(*index) {
			let start = *index;
			let mut block = match unit.kind {
				UnitKind::Section => {
					*index += 1;
					json!({ "sectionBreak": {} })
				}
				UnitKind::Table => {
					*index += 1;
					let mut rows = Vec::new();
					while self.units[*index].kind == UnitKind::Row {
						*index += 1;
						let mut cells = Vec::new();
						while self.units[*index].kind == UnitKind::Cell {
							*index += 1;
							cells.push(
								json!({ "content": self.content(index, false) }),
							);
						}
						rows.push(json!({ "tableCells": cells }));
					}
					*index += 1;
					json!({ "table": {
						"rows": rows.len(),
						"columns": rows[0]["tableCells"]
							.as_array()
							.unwrap()
							.len(),
						"tableRows": rows,
					}})
				}
				UnitKind::Row | UnitKind::Cell | UnitKind::TableEnd => {
					assert!(!is_final);
					break;
				}
				_ => {
					let paragraph = self.paragraph(start).ok().unwrap();
					*index = paragraph.end;
					json!({ "paragraph": self.shape(paragraph) })
				}
			};
			if start != 0 {
				block["startIndex"] = start.into();
			}
			block["endIndex"] = (*index).into();
			content.push(block);
		}
		content
	}

	/// `Paragraph`, a run for each style in a row.
	fn shape(&self, paragraph: Range<usize>) -> Json {
		let mut elements = Vec::new();
		let mut start = paragraph.start;
		while start < paragraph.end {
			let first = &self.units[start];
			let count = match first.kind {
				UnitKind::Object(_) => 1,
				_ => self.units[start..paragraph.end]
					.iter()
					.take_while(|unit| {
						!matches!(unit.kind, UnitKind::Object(_))
							&& unit.style == first.style
							&& unit.suggested == first.suggested
					})
					.count(),
			};
			let mut element = match &first.kind {
				UnitKind::Object(object) => object.clone(),
				_ => {
					let text = self.units[start..start + count]
						.iter()
						.map(|unit| match unit.kind {
							UnitKind::Text(unit) => unit,
							_ => u16::from(b'\n'),
						})
						.collect::<Vec<_>>();
					json!({ "textRun": {
						"content": String::from_utf16(&text).unwrap(),
						"textStyle": first.style,
					}})
				}
			};
			let suggestion = match first.suggested {
				Some("insertion") => Some("suggestedInsertionIds"),
				Some(_) => Some("suggestedDeletionIds"),
				None => None,
			};
			if let Some(ids) = suggestion
				&& let Some(run) = element.get_mut("textRun")
			{
				run[ids] = json!(["suggest.1"]);
			}
			if start != 0 {
				element["startIndex"] = start.into();
			}
			element["endIndex"] = (start + count).into();
			elements.push(element);
			start += count;
		}
		let UnitKind::End { style, bullet } =
			&self.units[paragraph.end - 1].kind
		else {
			unreachable!("a paragraph ends");
		};
		let mut shape =
			json!({ "elements": elements, "paragraphStyle": style });
		// kept with its style, having no index of its own
		if let Some(ids) = shape["paragraphStyle"]
			.as_object_mut()
			.unwrap()
			.remove("positionedObjectIds")
		{
			shape["positionedObjectIds"] = ids;
		}
		if let Some((list, level)) = bullet {
			shape["bullet"] =
				json!({ "listId": format!("kix.list{list}"), "textStyle": {} });
			if *level > 0 {
				shape["bullet"]["nestingLevel"] = (*level).into();
			}
		}
		shape
	}
}

impl MockTab {
	/// A tab of nothing, as a new document has it.
	fn new(id: &str, title: &str) -> Self {
		Self {
			id: id.into(),
			title: title.into(),
			segments: vec![MockSegment {
				kind: "body",
				units: vec![
					Unit::new(UnitKind::Section),
					Unit::end("NORMAL_TEXT"),
				],
				..default()
			}],
			..default()
		}
	}

	fn segment(&mut self, id: &Json) -> Answered<&mut MockSegment> {
		let id = id.as_str().unwrap_or_default();
		self.segments
			.iter_mut()
			.find(|segment| segment.id == id)
			.ok_or_else(|| DocsRefusal::invalid("no such segment"))
	}

	/// `DocumentTab`.
	fn shape(&self) -> Json {
		let mut shape = match &self.objects {
			Json::Null => json!({}),
			objects => objects.clone(),
		};
		for segment in &self.segments {
			let mut held = json!({ "content": segment.content(&mut 0, true) });
			if segment.kind == "body" {
				shape["body"] = held;
				continue;
			}
			let id = match segment.kind {
				"headers" => "headerId",
				"footers" => "footerId",
				_ => "footnoteId",
			};
			held[id] = segment.id.as_str().into();
			shape[segment.kind][&segment.id] = held;
		}
		for (index, preset) in self.lists.iter().enumerate() {
			let levels = match *preset {
				"NUMBERED_DECIMAL_ALPHA_ROMAN" => ["DECIMAL", "ALPHA", "ROMAN"]
					.map(|glyph| json!({ "glyphType": glyph })),
				_ => {
					["●", "○", "■"].map(|glyph| json!({ "glyphSymbol": glyph }))
				}
			};
			// nine of them, the three over again
			let levels = levels.iter().cycle().take(9).collect::<Vec<_>>();
			shape["lists"][format!("kix.list{index}")] = json!({
				"listProperties": { "nestingLevels": levels },
			});
		}
		shape
	}
}

impl MockDocument {
	fn revision(&self) -> String {
		format!("rev-{}-{}", self.id, self.revision)
	}

	/// As `documents.get` gives it
	/// (<https://developers.google.com/workspace/docs/api/reference/rest/v1/documents/get>).
	fn shape(&self, param: impl Fn(&str) -> Option<String>) -> Answered {
		// 1. "omitting" it goes by the person's access
		let suggestions = match param("suggestionsViewMode").as_deref() {
			None | Some("DEFAULT_FOR_CURRENT_ACCESS") => match self.access {
				MockAccess::View => "PREVIEW_WITHOUT_SUGGESTIONS",
				_ => "SUGGESTIONS_INLINE",
			},
			Some("SUGGESTIONS_INLINE" | "PREVIEW_SUGGESTIONS_ACCEPTED")
				if self.access == MockAccess::View =>
			{
				return Err(DocsRefusal::forbidden());
			}
			Some("SUGGESTIONS_INLINE") => "SUGGESTIONS_INLINE",
			Some("PREVIEW_SUGGESTIONS_ACCEPTED") => {
				"PREVIEW_SUGGESTIONS_ACCEPTED"
			}
			Some("PREVIEW_WITHOUT_SUGGESTIONS") => {
				"PREVIEW_WITHOUT_SUGGESTIONS"
			}
			Some(mode) => return Err(DocsRefusal::invalid(mode)),
		};
		// 2. "Comments are only returned if suggestions are returned inline"
		let fields = param("fields");
		let has_tabs = param("includeTabsContent").as_deref() == Some("true")
			|| fields
				.as_ref()
				.is_some_and(|fields| fields.contains("tabs"));
		let has_comments = match param("commentsViewMode").as_deref() {
			None | Some("COMMENTS_VIEW_MODE_OMITTED") => false,
			Some("COMMENTS_VIEW_MODE_INCLUDED") => {
				if suggestions != "SUGGESTIONS_INLINE" || !has_tabs {
					return Err(DocsRefusal::invalid("comments_view_mode"));
				}
				true
			}
			Some(mode) => return Err(DocsRefusal::invalid(mode)),
		};
		// 3. its tabs, one within another
		let hidden = match suggestions {
			"PREVIEW_WITHOUT_SUGGESTIONS" => Some("insertion"),
			"PREVIEW_SUGGESTIONS_ACCEPTED" => Some("deletion"),
			_ => None,
		};
		let tabs = self
			.tabs
			.iter()
			.cloned()
			.map(|mut tab| {
				for segment in &mut tab.segments {
					segment.units.retain(|unit| {
						hidden.is_none() || unit.suggested != hidden
					});
				}
				tab
			})
			.collect::<Vec<_>>();
		fn within(tabs: &[MockTab], parent: Option<&str>) -> Json {
			tabs.iter()
				.filter(|tab| tab.parent.as_deref() == parent)
				.enumerate()
				.map(|(index, tab)| {
					let mut shape = json!({
						"tabProperties": {
							"tabId": tab.id, "title": tab.title,
							"index": index,
						},
						"documentTab": tab.shape(),
					});
					if let Some(parent) = parent {
						shape["tabProperties"]["parentTabId"] = parent.into();
					}
					let children = within(tabs, Some(&tab.id));
					if children != json!([]) {
						shape["childTabs"] = children;
					}
					shape
				})
				.collect()
		}
		let mut shape = json!({
			"documentId": self.id,
			"title": self.title,
			"suggestionsViewMode": suggestions,
		});
		match has_tabs {
			true => shape["tabs"] = within(&tabs, None),
			// the first tab alone, as before there were any
			false => shape["body"] = tabs[0].shape()["body"].clone(),
		}
		// "only populated if the user has edit access"
		if self.access == MockAccess::Edit {
			shape["revisionId"] = self.revision().into();
		}
		if has_comments && !self.threads.is_empty() {
			shape["comments"] = self.threads.clone().into();
		}
		if let Some(fields) = fields {
			let fields = fields.split(',').collect::<Vec<_>>();
			shape
				.as_object_mut()
				.unwrap()
				.retain(|key, _| fields.contains(&key.as_str()));
		}
		Ok(shape)
	}

	/// The first where none is named.
	fn tab(&mut self, id: &Json) -> Answered<&mut MockTab> {
		match id.as_str() {
			None => Ok(&mut self.tabs[0]),
			Some(id) => self
				.tabs
				.iter_mut()
				.find(|tab| tab.id == id)
				.ok_or_else(|| {
					DocsRefusal::invalid(format!("No tab with id: {id}"))
				}),
		}
	}

	/// The tab and the segment of a `Range`, and what of it.
	fn range(
		&mut self,
		range: &Json,
	) -> Answered<(&mut MockTab, String, Range<usize>)> {
		require_known(range, &[
			"startIndex",
			"endIndex",
			"tabId",
			"segmentId",
		])?;
		let start = number(&range["startIndex"])?;
		let end = number(&range["endIndex"])?;
		let tab = self.tab(&range["tabId"])?;
		let segment = tab.segment(&range["segmentId"])?;
		if start >= end || end > segment.units.len() {
			return Err(DocsRefusal::invalid(format!(
				"The range {start}..{end} is empty or outside the segment"
			)));
		}
		let id = segment.id.clone();
		Ok((tab, id, start..end))
	}

	/// The style a request sets, each of its `fields` by turn, `None` being
	/// reset.
	fn styled(
		style: &Json,
		fields: &Json,
		known: &[&str],
	) -> Answered<Vec<(String, Option<Json>)>> {
		require_known(style, known)?;
		let fields = fields
			.as_str()
			.filter(|fields| !fields.is_empty())
			.ok_or_else(|| {
				DocsRefusal::invalid("At least one field must be specified.")
			})?;
		let fields = match fields {
			"*" => known.to_vec(),
			fields => fields.split(',').collect(),
		};
		if let Some(field) = style
			.as_object()
			.unwrap()
			.keys()
			.find(|key| !fields.contains(&key.as_str()))
		{
			panic!("`{field}` is given and no field of the mask");
		}
		fields
			.into_iter()
			.map(|field| {
				if !known.contains(&field) {
					return Err(DocsRefusal::invalid(format!(
						"Invalid field: {field}"
					)));
				}
				Ok((field.to_string(), style.get(field).cloned()))
			})
			.collect()
	}

	fn restyle(held: &mut Json, styled: &[(String, Option<Json>)]) {
		for (field, value) in styled {
			let held = held.as_object_mut().unwrap();
			match value {
				Some(value) => held.insert(field.clone(), value.clone()),
				None => held.remove(field),
			};
		}
	}

	/// One request of a batch
	/// (<https://developers.google.com/workspace/docs/api/reference/rest/v1/documents/request>).
	fn apply(
		&mut self,
		name: &str,
		asked: &Json,
		is_suggested: bool,
		made: &mut usize,
	) -> Answered {
		match name {
			"insertText" => {
				require_known(asked, &["text", "location"])?;
				let location = &asked["location"];
				require_known(location, &["index", "tabId", "segmentId"])?;
				let index = number(&location["index"])?;
				self.tab(&location["tabId"])?
					.segment(&location["segmentId"])?
					.insert(index, asked["text"].as_str().unwrap())?;
				Ok(json!({}))
			}
			"insertTable" => {
				require_known(asked, &["rows", "columns", "location"])?;
				let location = &asked["location"];
				let index = number(&location["index"])?;
				let rows = number(&asked["rows"])?;
				let columns = number(&asked["columns"])?;
				if rows == 0 || columns == 0 {
					return Err(DocsRefusal::invalid("an empty table"));
				}
				let segment = self
					.tab(&location["tabId"])?
					.segment(&location["segmentId"])?;
				// "a newline character will be inserted before"
				segment.insert(index, "\n")?;
				let end = segment.units[index].clone();
				let mut table = vec![Unit::new(UnitKind::Table)];
				for _ in 0..rows {
					table.push(Unit::new(UnitKind::Row));
					for _ in 0..columns {
						table.push(Unit::new(UnitKind::Cell));
						table.push(end.clone());
					}
				}
				table.push(Unit::new(UnitKind::TableEnd));
				segment.units.splice(index + 1..index + 1, table);
				Ok(json!({}))
			}
			"updateTextStyle" => {
				require_known(asked, &["textStyle", "fields", "range"])?;
				let mut styled =
					Self::styled(&asked["textStyle"], &asked["fields"], &[
						"bold",
						"italic",
						"underline",
						"strikethrough",
						"smallCaps",
						"backgroundColor",
						"foregroundColor",
						"fontSize",
						"weightedFontFamily",
						"baselineOffset",
						"link",
					])?;
				// "the text foreground color ... and underline" go with a link
				if styled
					.iter()
					.any(|(field, value)| field == "link" && value.is_some())
				{
					styled.push(("underline".into(), Some(true.into())));
				}
				let (tab, segment, range) = self.range(&asked["range"])?;
				let segment = tab.segment(&segment.into())?;
				let unlinks = styled
					.iter()
					.any(|(field, value)| field == "link" && value.is_none());
				// "to match the style of the preceding text (or the default
				// text styles if the preceding text is another link)"
				let before = range
					.start
					.checked_sub(1)
					.map(|index| segment.units[index].style.clone())
					.filter(|style| style.get("link").is_none())
					.unwrap_or_else(|| json!({}));
				for unit in &mut segment.units[range] {
					if !unit.is_inline() {
						continue;
					}
					let was_linked = unit.style.get("link").is_some();
					Self::restyle(&mut unit.style, &styled);
					if unlinks && was_linked {
						unit.style = before.clone();
					}
					// "not settable on newline characters"
					if matches!(unit.kind, UnitKind::End { .. }) {
						unit.style.as_object_mut().unwrap().remove("link");
					}
				}
				Ok(json!({}))
			}
			"updateParagraphStyle" => {
				require_known(asked, &["paragraphStyle", "fields", "range"])?;
				let styled = Self::styled(
					&asked["paragraphStyle"],
					&asked["fields"],
					&[
						"namedStyleType",
						"alignment",
						"lineSpacing",
						"direction",
						"spacingMode",
						"spaceAbove",
						"spaceBelow",
						"borderBetween",
						"borderTop",
						"borderBottom",
						"borderLeft",
						"borderRight",
						"indentFirstLine",
						"indentStart",
						"indentEnd",
						"keepLinesTogether",
						"keepWithNext",
						"avoidWidowAndOrphan",
						"shading",
						"pageBreakBefore",
					],
				)?;
				let (tab, segment, range) = self.range(&asked["range"])?;
				let segment = tab.segment(&segment.into())?;
				let breaks =
					styled.iter().any(|(field, _)| field == "pageBreakBefore");
				for paragraph in segment.paragraphs(range) {
					// "paragraphs in unsupported regions, including `Table`"
					if breaks && segment.is_in_table(paragraph.start) {
						return Err(DocsRefusal::invalid("pageBreakBefore"));
					}
					Self::restyle(segment.end_mut(&paragraph).0, &styled);
				}
				Ok(json!({}))
			}
			"deleteParagraphBullets" => {
				require_known(asked, &["range"])?;
				let (tab, segment, range) = self.range(&asked["range"])?;
				let segment = tab.segment(&segment.into())?;
				for paragraph in segment.paragraphs(range) {
					let (style, bullet) = segment.end_mut(&paragraph);
					// "visually preserved by adding indent"
					if let Some((_, level)) = bullet.take() {
						style["indentStart"] = json!({
							"magnitude": 36 * (level + 1), "unit": "PT",
						});
					}
				}
				Ok(json!({}))
			}
			"createParagraphBullets" => {
				require_known(asked, &["range", "bulletPreset"])?;
				let preset = match asked["bulletPreset"].as_str() {
					Some("BULLET_DISC_CIRCLE_SQUARE") => {
						"BULLET_DISC_CIRCLE_SQUARE"
					}
					Some("NUMBERED_DECIMAL_ALPHA_ROMAN") => {
						"NUMBERED_DECIMAL_ALPHA_ROMAN"
					}
					_ => return Err(DocsRefusal::invalid("bulletPreset")),
				};
				let (tab, id, range) = self.range(&asked["range"])?;
				// 1. of the list just before, where that is of the same preset
				let lists = tab.lists.clone();
				let segment = tab.segment(&id.clone().into())?;
				let paragraphs = segment.paragraphs(range);
				let before = paragraphs[0]
					.start
					.checked_sub(1)
					.and_then(|index| match &segment.units[index].kind {
						UnitKind::End { bullet, .. } => *bullet,
						_ => None,
					})
					.map(|(list, _)| list)
					.filter(|list| lists[*list] == preset);
				let list = before.unwrap_or(lists.len());
				// 2. each at the level of the tabs it begins with, which go
				for paragraph in paragraphs.into_iter().rev() {
					let level = segment
						.words(&paragraph)
						.iter()
						.take_while(|unit| **unit == u16::from(b'\t'))
						.count();
					*segment.end_mut(&paragraph).1 = Some((list, level));
					let start = paragraph.start;
					segment.units.drain(start..start + level);
				}
				if before.is_none() {
					tab.lists.push(preset);
				}
				Ok(json!({}))
			}
			"replaceAllText" => {
				require_known(asked, &[
					"replaceText",
					"tabsCriteria",
					"containsText",
				])?;
				let found = &asked["containsText"];
				require_known(found, &["text", "matchCase", "searchByRegex"])?;
				assert_eq!(found["matchCase"], true, "else any case is taken");
				assert_ne!(found["searchByRegex"], true);
				let words = found["text"]
					.as_str()
					.filter(|words| !words.is_empty())
					.ok_or_else(|| DocsRefusal::invalid("no text"))?;
				let with = asked["replaceText"].as_str().unwrap();
				if let Some(ids) = asked["tabsCriteria"]["tabIds"].as_array() {
					for id in ids {
						self.tab(id)?;
					}
				}
				let mut count = 0;
				for tab in &mut self.tabs {
					let ids = asked["tabsCriteria"]["tabIds"].as_array();
					if ids.is_some_and(|ids| {
						!ids.iter().any(|id| id == tab.id.as_str())
					}) {
						continue;
					}
					for segment in &mut tab.segments {
						for range in segment.find(words).into_iter().rev() {
							count += 1;
							let start = range.start;
							let style = segment.units[start].style.clone();
							let put = segment.insert(range.end, with)?;
							let end = range.end;
							for unit in &mut segment.units[end..end + put] {
								unit.style = style.clone();
								unit.suggested =
									is_suggested.then_some("insertion");
							}
							match is_suggested {
								true => {
									for unit in &mut segment.units[range] {
										unit.suggested = Some("deletion");
									}
								}
								false => {
									segment.units.drain(range);
								}
							}
						}
					}
				}
				// a zero left out, as Google leaves out a default
				Ok(match count {
					0 => json!({ "replaceAllText": {} }),
					count => json!({ "replaceAllText": {
						"occurrencesChanged": count,
					}}),
				})
			}
			"insertComment" => {
				require_known(asked, &[
					"content",
					"assigneeEmailAddress",
					"range",
				])?;
				let text = Self::content(&asked["content"])?;
				let (tab, segment, range) = self.range(&asked["range"])?;
				let segment = tab.segment(&segment.into())?;
				let quote = segment.words(&range);
				*made += 1;
				let thread = json!({
					"commentId": format!("comment-{made}"),
					"headPost": GoogleDocsMock::post(*made, &text),
					"status": "OPEN",
					"plainTextQuote": String::from_utf16(&quote).unwrap(),
				});
				self.threads.push(thread.clone());
				Ok(json!({ "insertComment": { "commentThread": thread } }))
			}
			"addCommentReply" => {
				require_known(asked, &["post", "commentId", "suggestionId"])?;
				let post = &asked["post"];
				require_known(post, &[
					"content",
					"assigneeEmail",
					"commentAction",
				])?;
				let text = Self::content(&post["content"])?;
				let thread = self
					.threads
					.iter_mut()
					.find(|thread| thread["commentId"] == asked["commentId"])
					.ok_or_else(|| DocsRefusal::invalid("no such comment"))?;
				*made += 1;
				let mut reply = GoogleDocsMock::post(*made, &text);
				match post["commentAction"].as_str() {
					Some("RESOLVE") => {
						thread["status"] = "RESOLVED".into();
						reply["commentAction"] = "RESOLVE".into();
					}
					Some(action) => return Err(DocsRefusal::invalid(action)),
					None => {}
				}
				if thread.get("replies").is_none() {
					thread["replies"] = json!([]);
				}
				thread["replies"]
					.as_array_mut()
					.unwrap()
					.push(reply.clone());
				Ok(json!({ "addCommentReply": { "post": reply } }))
			}
			name => Err(DocsRefusal::invalid(format!(
				"Invalid JSON payload received. Unknown name \"{name}\""
			))),
		}
	}

	/// "This field cannot be empty, and must not exceed 2048 UTF-8 code units."
	fn content(text: &Json) -> Answered<String> {
		text.as_str()
			.filter(|text| (1..=2_048).contains(&text.len()))
			.map(ToString::to_string)
			.ok_or_else(|| DocsRefusal::invalid("content"))
	}

	/// The text of a tab, a line for each paragraph and nothing of a table but
	/// its cells, as it stands with what is suggested.
	fn text(&self, tab: usize) -> String {
		let units = self.tabs[tab].segments[0]
			.units
			.iter()
			.filter_map(|unit| match unit.kind {
				UnitKind::Text(unit) => Some(unit),
				UnitKind::End { .. } => Some(u16::from(b'\n')),
				_ => None,
			})
			.collect::<Vec<_>>();
		String::from_utf16(&units).unwrap()
	}
}

impl GoogleDocsMock {
	const ADDRESS: &'static str = "ann@example.com";
	/// A letter with something of every kind in it.
	const LETTER: &'static str = "1LetterOfThePottery";
	/// One to be filled in.
	const TEMPLATE: &'static str = "1TemplateOfThePottery";
	/// One the account may only comment on, and one it may only read.
	const COMMENTED: &'static str = "1Commented";
	const VIEWED: &'static str = "1Viewed";
	/// One of a hundred cups, `cup 0.` the first.
	const CUPS: &'static str = "1More3";

	fn new() -> Self {
		let document =
			|id: &str, title: &str, access: MockAccess| MockDocument {
				id: id.into(),
				title: title.into(),
				access,
				is_document: true,
				tabs: vec![MockTab::new("t.0", "Tab 1")],
				..default()
			};
		// 1. a template, one of its words on two tabs and in a header
		let mut template =
			document(Self::TEMPLATE, "Letter, Ann's", MockAccess::Edit);
		let mut second = MockTab::new("t.1", "Terms");
		second.parent = Some("t.0".into());
		template.tabs.push(second);
		let body = &mut template.tabs[0].segments[0];
		let bold = json!({ "bold": true });
		let mut units = Unit::text("🌱 Dear ", &json!({}));
		units.extend(Unit::text("{{name}}", &bold));
		units.extend(Unit::text(", your cups are {{state}}.", &json!({})));
		units.push(Unit::end("HEADING_2"));
		units.extend(Unit::text("Thanks", &json!({})));
		units.push(Unit::end("NORMAL_TEXT"));
		body.units.splice(1..2, units);
		template.tabs[1].segments[0]
			.insert(1, "Terms for {{name}}, from {{when}}")
			.ok()
			.unwrap();
		template.tabs[0].segments.push(MockSegment {
			id: "kix.header".into(),
			kind: "headers",
			units: [Unit::text("Ann's Pottery", &json!({})), vec![Unit::end(
				"NORMAL_TEXT",
			)]]
			.concat(),
		});
		template.threads = vec![
			json!({
				"commentId": "comment-0",
				"headPost": Self::post(0, "Is this still so?"),
				"status": "OPEN",
				"plainTextQuote": "your cups",
				"replies": [
					{ "postId": "post-gone", "deleted": true },
					{
						"postId": "post-robin",
						"content": "It is",
						"author": { "displayName": "Robin Reed" },
						"createTime": "2026-12-24T09:30:00Z",
					},
				],
			}),
			json!({
				"commentId": "comment-gone",
				"headPost": { "postId": "post-gone-too", "deleted": true },
				"status": "RESOLVED",
			}),
		];

		// 2. some to only comment on and to only read
		let mut commented =
			document(Self::COMMENTED, "For comment", MockAccess::Comment);
		commented.tabs[0].segments[0]
			.insert(1, "Glazes by season")
			.ok()
			.unwrap();
		let mut viewed = document(Self::VIEWED, "Seen", MockAccess::View);
		viewed.tabs[0].segments[0]
			.insert(1, "Only seen")
			.ok()
			.unwrap();

		// 3. more to list, over three pages, and what is not listed
		let mut documents =
			vec![Self::letter(document), template, commented, viewed];
		documents.extend((0..4).map(|index| {
			document(
				&format!("1More{index}"),
				&format!("Kiln log {index}"),
				MockAccess::Edit,
			)
		}));
		// one of many words, each in it once
		let cups = (0..100)
			.map(|index| format!("cup {index}."))
			.collect::<Vec<_>>()
			.join("\n");
		documents.last_mut().unwrap().tabs[0].segments[0]
			.insert(1, &cups)
			.ok()
			.unwrap();
		documents.push(MockDocument {
			is_trashed: true,
			..document("1Trashed", "Kiln log gone", MockAccess::Edit)
		});
		documents.push(MockDocument {
			is_document: false,
			..document("1Picture", "Kiln log.png", MockAccess::Edit)
		});
		Self(Arc::new(Mutex::new(Shelf {
			documents,
			..default()
		})))
	}

	/// One of every kind of thing that is read.
	fn letter(
		document: impl Fn(&str, &str, MockAccess) -> MockDocument,
	) -> MockDocument {
		let mut letter = document(Self::LETTER, "Letter", MockAccess::Edit);
		let none = json!({});
		let mono =
			json!({ "weightedFontFamily": { "fontFamily": "Courier New" } });
		let object = |object: Json| vec![Unit::new(UnitKind::Object(object))];
		let text = |text: &str| Unit::text(text, &json!({}));
		let bullet = |list: usize, level: usize| {
			vec![Unit::new(UnitKind::End {
				style: json!({ "namedStyleType": "NORMAL_TEXT" }),
				bullet: Some((list, level)),
			})]
		};
		let end = |style: &str| vec![Unit::end(style)];
		let mut suggested = text(" maybe");
		for unit in &mut suggested {
			unit.suggested = Some("insertion");
		}
		let units = [
			vec![Unit::new(UnitKind::Section)],
			text("Spring firing"),
			end("TITLE"),
			// each kind of mark, one across a line broken
			text("Dear "),
			Unit::text("all\u{b}of you", &json!({ "bold": true })),
			text(", see "),
			Unit::text(
				"the kiln",
				&json!({ "link": { "url": "https://example.com/kiln" } }),
			),
			text(" at "),
			Unit::text("below", &json!({ "link": { "headingId": "h.1" } })),
			text(" 2*3*4 "),
			Unit::text("fire()", &mono),
			suggested,
			text("."),
			end("NORMAL_TEXT"),
			end("NORMAL_TEXT"),
			// what is no text
			object(json!({ "person": {
				"personId": "kix.person",
				"textStyle": {},
				"personProperties": {
					"name": "Robin Reed", "email": "robin@example.com",
				},
			}})),
			text(" by "),
			object(json!({ "dateElement": {
				"dateId": "kix.date",
				"textStyle": {},
				"dateElementProperties": { "displayText": "1 Mar 2027" },
			}})),
			text(" in "),
			object(json!({ "richLink": {
				"richLinkId": "kix.link",
				"textStyle": {},
				"richLinkProperties": {
					"title": "The glazes", "uri": "https://example.com/glazes",
				},
			}})),
			object(json!({ "footnoteReference": {
				"footnoteId": "kix.note", "footnoteNumber": "1",
				"textStyle": {},
			}})),
			object(json!({ "inlineObjectElement": {
				"inlineObjectId": "kix.picture", "textStyle": {},
			}})),
			end("NORMAL_TEXT"),
			text("Steps"),
			end("HEADING_3"),
			text("Wedge"),
			bullet(0, 0),
			text("by hand"),
			bullet(0, 1),
			text("Throw"),
			bullet(0, 0),
			text("Clay"),
			bullet(1, 0),
			Unit::text("cone = 6", &mono),
			end("NORMAL_TEXT"),
			vec![Unit {
				style: mono.clone(),
				..Unit::end("NORMAL_TEXT")
			}],
			Unit::text("fire(cone)", &mono),
			end("NORMAL_TEXT"),
			object(json!({ "horizontalRule": { "textStyle": {} } })),
			end("NORMAL_TEXT"),
			vec![
				Unit::new(UnitKind::Table),
				Unit::new(UnitKind::Row),
				Unit::new(UnitKind::Cell),
			],
			text("Cup"),
			end("NORMAL_TEXT"),
			vec![Unit::new(UnitKind::Cell)],
			text("Price"),
			end("NORMAL_TEXT"),
			vec![Unit::new(UnitKind::Row), Unit::new(UnitKind::Cell)],
			text("Blue"),
			end("NORMAL_TEXT"),
			text("large"),
			end("NORMAL_TEXT"),
			vec![Unit::new(UnitKind::Cell)],
			text("$20"),
			end("NORMAL_TEXT"),
			vec![Unit::new(UnitKind::TableEnd)],
			text("# of cups: 12"),
			end("NORMAL_TEXT"),
			text("On the shelf"),
			vec![Unit::new(UnitKind::End {
				style: json!({
					"namedStyleType": "NORMAL_TEXT",
					"positionedObjectIds": ["kix.placed"],
				}),
				bullet: None,
			})],
		]
		.concat();
		// the newline of a line of code is of its font too, and none is of a
		// style that no text here has
		let tab = &mut letter.tabs[0];
		tab.segments[0].units = units
			.iter()
			.enumerate()
			.map(|(index, unit)| match (index.checked_sub(1), &unit.kind) {
				(Some(before), UnitKind::End { .. })
					if units[before].style == mono =>
				{
					Unit {
						style: mono.clone(),
						..unit.clone()
					}
				}
				_ => unit.clone(),
			})
			.collect();
		tab.segments.push(MockSegment {
			id: "kix.note".into(),
			kind: "footnotes",
			units: [
				Unit::text(" As it was in 2026", &none),
				end("NORMAL_TEXT"),
			]
			.concat(),
		});
		let picture = |title: &str| {
			json!({ "embeddedObject": {
				"title": title, "description": "at dawn",
			}})
		};
		tab.objects = json!({
			"inlineObjects": { "kix.picture": {
				"objectId": "kix.picture",
				"inlineObjectProperties": picture("The kiln"),
			}},
			"positionedObjects": { "kix.placed": {
				"objectId": "kix.placed",
				"positionedObjectProperties": picture("The shelf"),
			}},
		});
		tab.lists =
			vec!["NUMBERED_DECIMAL_ALPHA_ROMAN", "BULLET_DISC_CIRCLE_SQUARE"];
		letter
	}

	fn post(number: usize, text: &str) -> Json {
		json!({
			"postId": format!("post-{number}"),
			"content": text,
			"author": { "displayName": "Ann", "me": true },
			"createTime": "2026-12-24T09:00:00Z",
		})
	}

	fn shelf(&self) -> std::sync::MutexGuard<'_, Shelf> {
		self.0.lock().unwrap()
	}

	fn document(&self, id: &str) -> MockDocument {
		self.shelf()
			.documents
			.iter()
			.find(|document| document.id == id)
			.cloned()
			.unwrap()
	}

	/// Those of a title, in the order they were made.
	fn titled(&self, title: &str) -> Vec<MockDocument> {
		self.shelf()
			.documents
			.iter()
			.filter(|document| document.title == title)
			.cloned()
			.collect()
	}

	fn reply(&self, parts: &RequestParts, body: &str) -> Answered {
		let path = parts
			.path()
			.iter()
			.map(|segment| segment.as_str())
			.collect::<Vec<_>>();
		let param = |name: &str| parts.get_param(name).map(ToString::to_string);
		let body = || {
			serde_json::from_str::<Json>(body)
				.map_err(|err| DocsRefusal::invalid(err.to_string()))
		};
		let known = |known: &[&str]| {
			for param in parts.params().iter() {
				let name = param.key.as_str();
				assert!(known.contains(&name), "`{name}` is no param");
			}
		};
		let is_post = *parts.method() == HttpMethod::Post;
		match (path.as_slice(), is_post) {
			(["oauth2", "v2", "userinfo"], false) => {
				Ok(json!({ "email": Self::ADDRESS, "id": "1100" }))
			}
			(["v1", "documents"], true) => self.shelf().create(&body()?),
			(["v1", "documents", id], false) => {
				known(&[
					"includeTabsContent",
					"suggestionsViewMode",
					"commentsViewMode",
					"fields",
				]);
				self.shelf().find(id)?.shape(param)
			}
			(["v1", "documents", id], true) => {
				let Some(id) = id.strip_suffix(":batchUpdate") else {
					return Err(DocsRefusal::not_found());
				};
				self.shelf().write(id, &body()?)
			}
			(["drive", "v3", "files"], false) => {
				known(&[
					"q",
					"orderBy",
					"pageSize",
					"fields",
					"supportsAllDrives",
					"includeItemsFromAllDrives",
					"pageToken",
				]);
				self.shelf().list(param)
			}
			(["drive", "v3", "files", id, "copy"], true) => {
				known(&["supportsAllDrives", "copyComments", "fields"]);
				assert_eq!(param("copyComments").as_deref(), Some("false"));
				self.shelf().copy(id, &body()?)
			}
			_ => Err(DocsRefusal::not_found()),
		}
	}
}

impl Shelf {
	/// Items on a page, however many more are asked for.
	const PAGE: usize = 3;

	fn find(&mut self, id: &str) -> Answered<&mut MockDocument> {
		self.documents
			.iter_mut()
			.find(|document| document.id == id && document.is_document)
			.ok_or_else(DocsRefusal::not_found)
	}

	/// "Creates a blank document using the title given in the request. Other
	/// fields in the request, including any provided content, are ignored."
	fn create(&mut self, asked: &Json) -> Answered {
		require_known(asked, &["title"])?;
		self.made += 1;
		let document = MockDocument {
			id: format!("1Made{}", self.made),
			title: asked["title"].as_str().unwrap_or("Untitled").into(),
			is_document: true,
			tabs: vec![MockTab::new("t.0", "Tab 1")],
			..default()
		};
		let shape = document.shape(|_| None);
		self.documents.push(document);
		shape
	}

	/// <https://developers.google.com/workspace/docs/api/reference/rest/v1/documents/batchUpdate>
	fn write(&mut self, id: &str, asked: &Json) -> Answered {
		require_known(asked, &["requests", "writeControl"])?;
		let control = &asked["writeControl"];
		require_known(control, &[
			"writeMode",
			"requiredRevisionId",
			"targetRevisionId",
		])?;
		let meanwhile = self.meanwhile.take();
		let loses_comments = self.loses_comments;
		let replaces_none = self.replaces_none;
		self.writes += 1;
		if self.refuses {
			return Err(DocsRefusal::invalid("Invalid requests[0]"));
		}
		let mut made = self.made;
		let document = self.find(id)?;
		if let Some(words) = meanwhile {
			document.tabs[0].segments[0].insert(1, words)?;
			document.revision += 1;
		}
		// 1. who may, and at which revision
		let requests = asked["requests"]
			.as_array()
			.filter(|requests| !requests.is_empty())
			.ok_or_else(|| {
				DocsRefusal::invalid("Must specify at least one request.")
			})?
			.iter()
			.map(|request| {
				let request = request.as_object().unwrap();
				assert_eq!(request.len(), 1);
				let (name, asked) = request.iter().next().unwrap();
				(name.clone(), asked.clone())
			})
			.collect::<Vec<_>>();
		let is_comment = |name: &String| {
			matches!(name.as_str(), "insertComment" | "addCommentReply")
		};
		let only_comments = requests.iter().all(|(name, _)| is_comment(name));
		let is_allowed = match document.access {
			MockAccess::Edit => true,
			MockAccess::Comment => only_comments,
			MockAccess::View => false,
		};
		if !is_allowed {
			return Err(DocsRefusal::forbidden());
		}
		if let Some(required) = control["requiredRevisionId"].as_str()
			&& required != document.revision()
		{
			return Err(DocsRefusal::invalid(
				"The required revision ID does not match the latest revision.",
			));
		}
		let is_suggested = match control["writeMode"].as_str() {
			None | Some("EDIT") => false,
			Some("SUGGEST") => true,
			Some(mode) => return Err(DocsRefusal::invalid(mode)),
		};
		// 2. in order, all of them or none
		let mut changed = document.clone();
		let has_table = requests.iter().any(|(name, _)| name == "insertTable");
		let replies = requests
			.iter()
			.map(|(name, asked)| {
				if replaces_none && name == "replaceAllText" {
					return Ok(json!({ "replaceAllText": {} }));
				}
				changed.apply(name, asked, is_suggested, &mut made)
			})
			.collect::<Answered<Vec<_>>>()?;
		// "you can't insert text into a table in the same batch"
		let is_after = |name: &String| name == "insertText";
		assert!(
			!has_table
				|| !requests
					.iter()
					.skip_while(|(name, _)| name != "insertTable")
					.any(|(name, _)| is_after(name)),
			"text in the batch that made a table"
		);
		// 3. whether comments and suggestions were kept
		let asks_comments =
			is_suggested || requests.iter().any(|(name, _)| is_comment(name));
		let state = match (asks_comments, loses_comments) {
			(false, _) => "NO_UPDATES_REQUESTED",
			(true, false) => "ALL_SAVED",
			(true, true) => {
				changed.threads = document.threads.clone();
				"ALL_FAILED_UNKNOWN_REASON"
			}
		};
		if !only_comments {
			changed.revision += 1;
		}
		*document = changed;
		let mut answer = json!({
			"documentId": document.id,
			"replies": replies,
			"commentUpdateState": state,
		});
		if document.access == MockAccess::Edit {
			answer["writeControl"] =
				json!({ "requiredRevisionId": document.revision() });
		}
		self.made = made;
		Ok(answer)
	}

	/// By the words of a query this asks alone
	/// (<https://developers.google.com/workspace/drive/api/guides/ref-search-terms>).
	fn list(&self, param: impl Fn(&str) -> Option<String>) -> Answered {
		let asked = param("q").unwrap_or_default();
		let terms = asked.split(" and ").collect::<Vec<_>>();
		let mut is_document = false;
		let mut is_kept = false;
		let mut title = None;
		for term in terms {
			match term {
				"mimeType = 'application/vnd.google-apps.document'" => {
					is_document = true
				}
				"trashed = false" => is_kept = true,
				term => {
					let quoted = term
						.strip_prefix("name contains '")
						.and_then(|term| term.strip_suffix('\''))
						.ok_or_else(|| DocsRefusal::invalid("Invalid Value"))?;
					// "escape single quotes in queries with \'"
					let bare = quoted.replace("\\\\", "").replace("\\'", "");
					if bare.contains('\'') || bare.contains('\\') {
						return Err(DocsRefusal::invalid("Invalid Value"));
					}
					title = Some(
						quoted
							.replace("\\'", "'")
							.replace("\\\\", "\\")
							.to_lowercase(),
					);
				}
			}
		}
		let files = self
			.documents
			.iter()
			.filter(|document| {
				(!is_document || document.is_document)
					&& (!is_kept || !document.is_trashed)
			})
			// "only performs prefix matching"
			.filter(|document| {
				let held = document.title.to_lowercase();
				title.as_ref().is_none_or(|title| {
					held.starts_with(title.as_str())
						|| held.contains(&format!(" {title}"))
				})
			})
			.map(|document| {
				json!({
					"id": document.id,
					"name": document.title,
					"modifiedTime": "2026-12-24T09:00:00.000Z",
				})
			})
			.collect::<Vec<_>>();
		let from = match param("pageToken") {
			Some(token) => token
				.strip_prefix("page-")
				.and_then(|from| from.parse::<usize>().ok())
				.ok_or_else(|| DocsRefusal::invalid("Invalid Value"))?,
			None => 0,
		};
		let to = (from + Self::PAGE).min(files.len());
		let mut page = json!({ "files": files[from..to] });
		if to < files.len() {
			page["nextPageToken"] = format!("page-{to}").into();
		}
		Ok(page)
	}

	fn copy(&mut self, id: &str, asked: &Json) -> Answered {
		require_known(asked, &["name"])?;
		let copied = self
			.documents
			.iter()
			.find(|document| document.id == id)
			.cloned()
			.ok_or_else(DocsRefusal::not_found)?;
		self.made += 1;
		let copy = MockDocument {
			id: format!("1Made{}", self.made),
			title: asked["name"].as_str().unwrap().into(),
			access: MockAccess::Edit,
			revision: 0,
			threads: default(),
			..copied
		};
		let answer = json!({ "id": copy.id, "name": copy.title });
		self.documents.push(copy);
		Ok(answer)
	}
}

impl VendorMock for GoogleDocsMock {
	fn install(&self, app: &mut App) { app.add_plugins(GooglePlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let is_known = parts
				.headers
				.first_raw("authorization")
				.is_some_and(|sent| sent.contains(MockTransport::CREDENTIAL));
			if !is_known {
				let request = Request::from_parts(parts, body);
				return this
					.refuse(&request, MockRefusal::LapsedToken)
					.unwrap()
					.xok();
			}
			let body = body.into_bytes().await?;
			let body = core::str::from_utf8(&body)?;
			match this.reply(&parts, body) {
				Ok(reply) => Response::with_json(&reply),
				Err(refusal) => refusal.respond(&refusal.body()).xok(),
			}
		})
	}

	/// By <https://developers.google.com/workspace/docs/api/limits>, which
	/// names no time to wait, so `retry-after` stands in for one.
	fn refuse(
		&self,
		_request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		let refused = |code: u16, status: &'static str, message: &str| {
			DocsRefusal(code, status, message.to_string())
		};
		let refused = match refusal {
			MockRefusal::LapsedToken => refused(
				401,
				"UNAUTHENTICATED",
				"Request had invalid authentication credentials.",
			),
			MockRefusal::RefusedScope => refused(
				403,
				"PERMISSION_DENIED",
				"Request had insufficient authentication scopes.",
			),
			MockRefusal::Forbidden => DocsRefusal::forbidden(),
			MockRefusal::Throttled { .. } => refused(
				429,
				"RESOURCE_EXHAUSTED",
				"Quota exceeded for quota metric 'Read requests'",
			),
			MockRefusal::NotFound => DocsRefusal::not_found(),
			MockRefusal::Unavailable => refused(
				503,
				"UNAVAILABLE",
				"The service is currently unavailable.",
			),
			MockRefusal::QuotaSpent | MockRefusal::CursorExpired => {
				return None;
			}
		};
		let mut body = refused.body();
		if refusal == MockRefusal::RefusedScope {
			body["error"]["details"] = json!([{
				"@type": "type.googleapis.com/google.rpc.ErrorInfo",
				"reason": "ACCESS_TOKEN_SCOPE_INSUFFICIENT",
				"domain": "googleapis.com",
			}]);
		}
		let response = refused.respond(&body);
		match refusal {
			MockRefusal::Throttled { wait } => response.with_header(
				"retry-after",
				&wait.as_secs_f64().ceil().to_string(),
			),
			_ => response,
		}
		.xsome()
	}

	/// It has no feed.
	fn happen(&self, _event: MockEvent) {}
}

/// Run `test` with the documents of an account, every verb of theirs there.
async fn with_scene<Fut>(
	mock: &GoogleDocsMock,
	test: impl 'static + Send + FnOnce(MockScene) -> Fut,
) where
	Fut: 'static + Send + Future<Output = Result>,
{
	let scene = r#"
		<Router>
			<GoogleAccount bx:ref="office" name="office"
				client_id="1234.apps.googleusercontent.com"
				client_secret="OFFICE_GOOGLE_CLIENT" secret="OFFICE_GOOGLE"/>
			<GoogleDocs account=$entity:office verbs=[
				"google_docs", "google_docs/create", "google_docs/copy",
				"google_docs/append", "google_docs/replace",
				"google_docs/suggest", "google_docs/comment"
			]/>
		</Router>
	"#;
	MockTransport::new(mock.clone())
		.with_secret("OFFICE_GOOGLE_CLIENT", "client-secret")
		.run(scene, test)
		.await
		.unwrap();
}

/// Ask the scene's router, as its owner does.
fn ask(scene: &MockScene, request: Request) -> Reply<Json> {
	let world = scene.world();
	Box::pin(async move {
		let router = world
			.with_state::<Query<Entity, With<Router>>, _>(|routers| {
				routers.iter().next()
			})
			.await
			.ok_or_else(|| bevyhow!("the scene has no router"))?;
		world
			.entity(router)
			.exchange(request)
			.await
			.into_result()
			.await?
			.json()
			.await
	})
}

fn post(path: &str, body: Json) -> Request {
	Request::post(path).with_json_body(&body).unwrap()
}

/// What the answer to a refused `request` says.
async fn refusal(scene: &MockScene, request: Request) -> String {
	ask(scene, request).await.unwrap_err().to_string()
}

fn id(id: &str) -> GoogleDocId { GoogleDocId::parse(id).unwrap() }

/// Every read by every fault, and each act once for each token whichever of
/// its replies is lost, those of a batch for each table among them.
#[beet::test(timeout_ms = 60_000)]
async fn conforms() {
	let mock = GoogleDocsMock::new();
	let docs = mock.clone();
	with_scene(&mock, async move |scene| {
		let checks = ContractChecks::new(&scene.mock);
		let api = scene.own::<GoogleDocsApi>().await?;
		let receipts = CallReceipts::new(
			TableStore::new(InMemoryTableStore::new()),
			GoogleDocs::ID,
			"office",
		);

		// 1. what is read
		let list = |page| -> Reply<Paged<GoogleDocEntry>> {
			let api = api.clone();
			Box::pin(async move { api.list(None, page).await })
		};
		checks
			.pages("list", list)
			.await?
			.iter()
			.map(|entry| entry.title.as_str())
			.collect::<Vec<_>>()
			.xpect_eq(vec![
				"Letter",
				"Letter, Ann's",
				"For comment",
				"Seen",
				"Kiln log 0",
				"Kiln log 1",
				"Kiln log 2",
				"Kiln log 3",
			]);
		checks.read("list", || list(None)).await?;
		checks
			.read("read", || {
				let api = api.clone();
				Box::pin(
					async move { api.read(&id(GoogleDocsMock::LETTER)).await },
				)
			})
			.await?;
		checks
			.read("comments", || {
				let api = api.clone();
				Box::pin(async move {
					api.commented(&id(GoogleDocsMock::TEMPLATE)).await
				})
			})
			.await?;

		// 2. what is made
		let draft = |act: usize| {
			let text = format!(
				"Batch {act}\n\n| Cup | Price |\n|---|---|\n| Blue | $20 \
				 |\n\nThen\n\n| Kiln |\n|---|\n| North |\n\nEnd {act}"
			);
			MediaBytes::new_string(MediaType::Markdown, text)
		};
		let world = scene.world();
		let read = |act: usize| {
			let world = world.clone();
			async move {
				world
					.with(move |world: &mut World| {
						DocsDraft::parse(world, &draft(act))
					})
					.await
			}
		};
		checks
			.act(
				"create",
				false,
				|act, token| {
					let (api, receipts) = (api.clone(), receipts.clone());
					let draft = read(act);
					Box::pin(async move {
						let title = format!("Made {act}");
						let draft = draft.await?;
						api.create_once(&receipts, title, draft, token).await
					})
				},
				|act| {
					let count = docs.titled(&format!("Made {act}")).len();
					Box::pin(async move { count.xok() })
				},
			)
			.await?;
		checks
			.act(
				"copy",
				false,
				|act, token| {
					let title = format!("Copied {act}");
					api.copy_once(
						&receipts,
						id(GoogleDocsMock::TEMPLATE),
						title.into(),
						token,
					)
				},
				|act| {
					let count = docs.titled(&format!("Copied {act}")).len();
					Box::pin(async move { count.xok() })
				},
			)
			.await?;

		// 3. what is written, counted by its first words
		let times = |words: String| -> Reply<usize> {
			let text = docs.document(GoogleDocsMock::TEMPLATE).text(0);
			Box::pin(async move { text.matches(&words).count().xok() })
		};
		checks
			.act(
				"append",
				false,
				|act, token| {
					let (api, receipts) = (api.clone(), receipts.clone());
					let draft = read(act);
					Box::pin(async move {
						api.append_once(
							&receipts,
							id(GoogleDocsMock::TEMPLATE),
							None,
							None,
							draft.await?,
							token,
						)
						.await
					})
				},
				|act| times(format!("Batch {act}\n")),
			)
			.await?;
		let (api, receipts) = (&api, &receipts);
		for mode in [ReplaceMode::Edit, ReplaceMode::Suggest] {
			checks
				.act(
					mode.as_wire(),
					false,
					move |act, token| {
						api.replace_once(
							receipts,
							id(GoogleDocsMock::CUPS),
							GoogleDocsReplaceInput {
								replacements: vec![GoogleDocsReplacement {
									find: format!("cup {act}."),
									with: format!("(put {act}.)"),
									every: false,
								}],
								tab: None,
								revision: None,
								token: None,
							},
							mode,
							token,
						)
					},
					|act| {
						let count = docs
							.document(GoogleDocsMock::CUPS)
							.text(0)
							.matches(&format!("(put {act}.)"))
							.count();
						Box::pin(async move { count.xok() })
					},
				)
				.await?;
		}
		checks
			.act(
				"comment",
				false,
				|act, token| {
					api.comment_once(
						receipts,
						id(GoogleDocsMock::COMMENTED),
						GoogleDocsCommentInput {
							text: format!("Comment {act}."),
							on: Some("Glazes".into()),
							tab: None,
							reply_to: None,
							resolve: false,
							token: None,
						},
						token,
					)
				},
				|act| {
					let text = format!("Comment {act}.");
					let count = docs
						.document(GoogleDocsMock::COMMENTED)
						.threads
						.iter()
						.filter(|thread| thread["headPost"]["content"] == text)
						.count();
					Box::pin(async move { count.xok() })
				},
			)
			.await?;
		OK
	})
	.await;
}

/// [`GoogleDocsMock::LETTER`] as it reads, a suggestion in it left out.
const LETTER_READ: &str = r#"# Spring firing

Dear **all**  
**of you**, see [the kiln](https://example.com/kiln) at below 2\*3\*4 `fire()`.

[Robin Reed](mailto:robin@example.com) by 1 Mar 2027 in [The glazes](https://example.com/glazes)[^1][picture: The kiln at dawn]

### Steps

1. Wedge
   1. by hand
2. Throw

- Clay

```
cone = 6

fire(cone)
```

---

| Cup | Price |
|---|---|
| Blue<br>large | $20 |

\# of cups: 12

[picture: The shelf at dawn] On the shelf

[^1]: As it was in 2026"#;

/// Everything a page of a document has, as Markdown, and nothing in it taken
/// for a mark that is none.
#[beet::test]
async fn reads_a_letter() {
	with_scene(&GoogleDocsMock::new(), async move |scene| {
		let letter = ask(
			&scene,
			Request::get(format!(
				"google_docs/read/{}",
				GoogleDocsMock::LETTER
			)),
		)
		.await?;
		letter["title"].xpect_eq(json!("Letter"));
		letter["revision"].xpect_eq(json!("rev-1LetterOfThePottery-0"));
		letter["url"].xpect_eq(json!(
			"https://docs.google.com/document/d/1LetterOfThePottery/edit"
		));
		letter["tabs"][0]["text"]
			.as_str()
			.unwrap()
			.xpect_eq(LETTER_READ);
		OK
	})
	.await;
}

/// Each tab apart, one within another saying which.
#[beet::test]
async fn reads_a_tab() {
	with_scene(&GoogleDocsMock::new(), async move |scene| {
		let path = format!("google_docs/read/{}", GoogleDocsMock::TEMPLATE);
		let read = ask(&scene, Request::get(&path)).await?;
		read["tabs"].as_array().unwrap().len().xpect_eq(2);
		read["tabs"][0]["parent"].xpect_eq(Json::Null);
		read["tabs"][0]["text"].xpect_eq(json!(
			"## 🌱 Dear **{{name}}**, your cups are {{state}}.\n\nThanks"
		));
		let terms =
			ask(&scene, Request::get(&path).with_param("tab", "t.1")).await?;
		terms["tabs"].xpect_eq(json!([{
			"id": "t.1", "title": "Terms", "parent": "t.0",
			"text": "Terms for {{name}}, from {{when}}",
		}]));
		refusal(&scene, Request::get(&path).with_param("tab", "Terms"))
			.await
			.xpect_contains("no tab `Terms`");
		// whoever may not edit it is given no revision to write to
		let viewed = ask(
			&scene,
			Request::get(format!(
				"google_docs/read/{}",
				GoogleDocsMock::VIEWED
			)),
		)
		.await?;
		viewed["revision"].xpect_eq(Json::Null);
		viewed["tabs"][0]["text"].xpect_eq(json!("Only seen"));
		OK
	})
	.await;
}

/// A quote in a title is one, and never the end of the query.
#[beet::test]
async fn finds_by_title() {
	with_scene(&GoogleDocsMock::new(), async move |scene| {
		for (title, found) in [
			("Kiln", 4),
			("Letter, Ann's", 1),
			("' or name contains '", 0),
			("\\", 0),
		] {
			let mut count = 0;
			let mut page = None::<String>;
			loop {
				let mut request =
					Request::get("google_docs/list").with_param("title", title);
				if let Some(page) = &page {
					request = request.with_param("page", page);
				}
				let answer = ask(&scene, request).await?;
				count += answer["items"].as_array().unwrap().len();
				page = answer["next"].as_str().map(ToString::to_string);
				if page.is_none() {
					break;
				}
			}
			count.xpect_eq(found);
		}
		OK
	})
	.await;
}

/// Of every kind of thing that is written, each index of it moved by those
/// before.
const WRITTEN: &str = r#"# Spring 🌱 firing

Dear **all of *you***, see [the kiln](https://example.com/kiln) and `fire()`.

- Wedge
  - by hand 🌱
    - slowly
- Throw ~~fast~~

## Prices

| Cup | Price |
|---|---|
| Blue 🌱 **large** | $20 |
|  | $30 |

1. Fire
2. Glaze

```
cone = 6

fire(cone)
```

| Kiln |
|---|
| North |

Thanks, x^2^"#;

/// What is written reads back as it was given, whatever a document ends with.
#[beet::test]
async fn writes_what_it_reads() {
	let mock = GoogleDocsMock::new();
	let docs = mock.clone();
	with_scene(&mock, async move |scene| {
		// 1. a new one, of the title its frontmatter has
		let document = format!("---\ntitle: Spring\n---\n\n{WRITTEN}");
		let made = ask(
			&scene,
			post("google_docs/create", json!({ "document": document })),
		)
		.await?;
		made["title"].xpect_eq(json!("Spring"));
		let read = |id: &Json| {
			let id = id.as_str().unwrap();
			ask(&scene, Request::get(format!("google_docs/read/{id}")))
		};
		let first = read(&made["id"]).await?;
		first["revision"].xpect_eq(made["revision"].clone());
		first["tabs"][0]["text"].as_str().unwrap().xpect_eq(WRITTEN);
		// 2. the same again after it, and after one that ends in a list
		let list = ask(
			&scene,
			post(
				"google_docs/create",
				json!({ "title": "List", "document":
					"- **one**\n- [**two**](https://example.com/two)" }),
			),
		)
		.await?;
		for (made, before) in [
			(&made, WRITTEN),
			(&list, "- **one**\n- [**two**](https://example.com/two)"),
		] {
			let id = made["id"].as_str().unwrap();
			ask(
				&scene,
				post(
					&format!("google_docs/append/{id}"),
					json!({ "document": WRITTEN }),
				),
			)
			.await?;
			read(&made["id"]).await?["tabs"][0]["text"]
				.as_str()
				.unwrap()
				.xpect_eq(format!("{before}\n\n{WRITTEN}").as_str());
		}
		// 3. no tab is left of what set a level, and nothing of a paragraph is
		// as the one before it was
		let list = docs.document(list["id"].as_str().unwrap());
		list.text(0).xnot().xpect_contains("\t");
		let body = &list.tabs[0].segments[0];
		let last = body.paragraph(body.units.len() - 1).ok().unwrap();
		let UnitKind::End { style, bullet } = &body.units[last.end - 1].kind
		else {
			unreachable!("a paragraph ends");
		};
		style.clone().xpect_eq(json!({
			"namedStyleType": "NORMAL_TEXT",
		}));
		bullet.xpect_none();
		// nor of a cell as the paragraph the table was put in was
		let cells = body
			.units
			.windows(2)
			.filter(|units| units[0].kind == UnitKind::Cell)
			.filter_map(|units| match &units[1].kind {
				UnitKind::End { style, bullet } => Some((style, bullet)),
				_ => None,
			})
			.collect::<Vec<_>>();
		cells.len().xpect_eq(1);
		cells[0].xpect_eq((&json!({ "namedStyleType": "NORMAL_TEXT" }), &None));
		OK
	})
	.await;
}

/// What has no request of its own: a quote, a rule, a task and a break.
#[beet::test]
async fn writes_what_docs_has_no_word_for() {
	let mock = GoogleDocsMock::new();
	let docs = mock.clone();
	with_scene(&mock, async move |scene| {
		let made = ask(
			&scene,
			post(
				"google_docs/create",
				json!({
					"title": "Odds",
					"document": "> Come early\n\n- [ ] sweep\n- [x] fire\n\n\
						[below](#below) and  \nover\u{e000}\n\n---",
				}),
			),
		)
		.await?;
		let made = docs.document(made["id"].as_str().unwrap());
		made.text(0)
			.xpect_eq("Come early\n☐ sweep\n☑ fire\nbelow and\u{b}over\n\n\n");
		let body = &made.tabs[0].segments[0];
		let styles = body
			.paragraphs(1..body.units.len())
			.into_iter()
			.map(|paragraph| match &body.units[paragraph.end - 1].kind {
				UnitKind::End { style, .. } => style.clone(),
				_ => unreachable!("a paragraph ends"),
			})
			.collect::<Vec<_>>();
		styles[0]["indentStart"]["magnitude"].xpect_eq(json!(36.0));
		styles[4]["borderBottom"]["dashStyle"].xpect_eq(json!("SOLID"));
		// words added later are under the rule, never on it
		styles[5].get("borderBottom").xpect_none();
		OK
	})
	.await;
}

/// Refused before anything is made: a component would run here, a picture is
/// not written, and a document needs a name.
#[beet::test]
async fn refuses_a_document() {
	let mock = GoogleDocsMock::new();
	let docs = mock.clone();
	with_scene(&mock, async move |scene| {
		let count = docs.shelf().documents.len();
		for (body, says) in [
			(json!({ "document": "Come early" }), "no title"),
			(
				json!({
					"title": "One",
					"document": "![kiln](https://example.com/kiln.png)",
				}),
				"picture",
			),
			(
				json!({
					"title": "One",
					"document": "<RouteMeta/>",
					"media_type": "Bsx",
				}),
				"text and markup alone",
			),
		] {
			refusal(&scene, post("google_docs/create", body))
				.await
				.xpect_contains(says);
		}
		// nor is a file copied that is none
		let sheet = Request::get("google_docs/copy/1Picture")
			.with_method(HttpMethod::Post)
			.with_param("title", "Mine");
		refusal(&scene, sheet).await.xpect_contains("not found");
		docs.shelf().documents.len().xpect_eq(count);
		OK
	})
	.await;
}

/// On every tab and in a header, in the format the words had, those past it
/// left as they were.
#[beet::test]
async fn fills_a_template() {
	let mock = GoogleDocsMock::new();
	let docs = mock.clone();
	with_scene(&mock, async move |scene| {
		let copy = ask(
			&scene,
			Request::get(format!(
				"google_docs/copy/{}",
				GoogleDocsMock::TEMPLATE
			))
			.with_method(HttpMethod::Post)
			.with_param("title", "Letter to Robin"),
		)
		.await?;
		let id = copy["id"].as_str().unwrap();
		let answer = ask(
			&scene,
			post(
				&format!("google_docs/replace/{id}"),
				json!({ "replacements": [
					{ "find": "{{name}}", "with": "Robin", "every": true },
					{ "find": "{{state}}", "with": "ready 🌱" },
					{ "find": "Ann's Pottery", "with": "The Pottery" },
				]}),
			),
		)
		.await?;
		answer["replaced"].xpect_eq(json!([2, 1, 1]));
		let read =
			ask(&scene, Request::get(format!("google_docs/read/{id}"))).await?;
		read["revision"].xpect_eq(answer["revision"].clone());
		read["tabs"][0]["text"].xpect_eq(json!(
			"## 🌱 Dear **Robin**, your cups are ready 🌱.\n\nThanks"
		));
		read["tabs"][1]["text"]
			.xpect_eq(json!("Terms for Robin, from {{when}}"));
		// the template is as it was
		docs.document(GoogleDocsMock::TEMPLATE).revision.xpect_eq(0);
		OK
	})
	.await;
}

/// Words that are nowhere, or in more places than meant, change nothing.
#[beet::test]
async fn refuses_a_replacement() {
	let mock = GoogleDocsMock::new();
	let docs = mock.clone();
	with_scene(&mock, async move |scene| {
		let path = format!("google_docs/replace/{}", GoogleDocsMock::TEMPLATE);
		for (replacements, says) in [
			(json!([]), "nothing to replace"),
			(
				json!([
					{ "find": "Thanks", "with": "Cheers" },
					{ "find": "{{nme}}", "with": "Robin" },
				]),
				"`{{nme}}` is nowhere",
			),
			(
				json!([{ "find": "{{name}}", "with": "Robin" }]),
				"in 2 places",
			),
			// not over a paragraph's end, nor by another case
			(json!([{ "find": "are\nThanks", "with": "" }]), "no passage"),
			(json!([{ "find": "thanks", "with": "" }]), "is nowhere"),
			// one that would change what another wrote
			(
				json!([
					{ "find": "Thanks", "with": "{{state}}" },
					{ "find": "{{state}}", "with": "ready" },
				]),
				"a replacement before it writes",
			),
			(
				json!([
					{ "find": "your cups", "with": "they" },
					{ "find": "cups", "with": "mugs" },
				]),
				"one within the other",
			),
		] {
			refusal(
				&scene,
				post(&path, json!({ "replacements": replacements })),
			)
			.await
			.xpect_contains(says);
		}
		docs.document(GoogleDocsMock::TEMPLATE).revision.xpect_eq(0);
		// but on the one tab it is in one place
		ask(
			&scene,
			post(
				&path,
				json!({
					"tab": "t.1",
					"replacements": [{ "find": "{{name}}", "with": "Robin" }],
				}),
			),
		)
		.await?["replaced"]
			.xpect_eq(json!([1]));
		docs.document(GoogleDocsMock::TEMPLATE)
			.text(0)
			.xpect_contains("{{name}}");
		// what Google counts none of is no success, though it is there
		docs.shelf().replaces_none = true;
		let body = json!({
			"replacements": [{ "find": "Thanks", "with": "Cheers" }],
		});
		refusal(&scene, post(&path, body))
			.await
			.xpect_contains("replaced nothing for `Thanks`");
		OK
	})
	.await;
}

/// A reader sees nothing of it until somebody accepts it.
#[beet::test]
async fn suggests() {
	let mock = GoogleDocsMock::new();
	let docs = mock.clone();
	with_scene(&mock, async move |scene| {
		let path = format!("google_docs/suggest/{}", GoogleDocsMock::TEMPLATE);
		let body = json!({
			"replacements": [{ "find": "Thanks", "with": "Many thanks" }],
		});
		ask(&scene, post(&path, body.clone())).await?["replaced"]
			.xpect_eq(json!([1]));
		docs.document(GoogleDocsMock::TEMPLATE)
			.text(0)
			.xpect_contains("ThanksMany thanks");
		ask(
			&scene,
			Request::get(format!(
				"google_docs/read/{}",
				GoogleDocsMock::TEMPLATE
			)),
		)
		.await?["tabs"][0]["text"]
			.as_str()
			.unwrap()
			.xpect_ends_with("\n\nThanks");
		// what is suggested is somebody's to settle first, be it the words to
		// go, those to come, or words that one of them parts
		for find in ["Thanks", "thanks", "ThanksMany"] {
			let body = json!({
				"replacements": [{ "find": find, "with": "Cheers" }],
			});
			refusal(&scene, post(&path, body))
				.await
				.xpect_contains("a change somebody suggested");
		}
		let letter = format!("google_docs/replace/{}", GoogleDocsMock::LETTER);
		let body = json!({
			"replacements": [{ "find": "fire().", "with": "it." }],
		});
		refusal(&scene, post(&letter, body))
			.await
			.xpect_contains("a change somebody suggested");
		// one Google could not keep is no success
		docs.shelf().loses_comments = true;
		let body = json!({
			"replacements": [{ "find": "{{state}}", "with": "ready" }],
		});
		refusal(&scene, post(&path, body))
			.await
			.xpect_contains("could not keep");
		OK
	})
	.await;
}

/// A person writing at the same moment moves every index, and the words meant
/// are found again. Where a revision is named, theirs is to be read first.
#[beet::test]
async fn follows_a_document_that_moves() {
	let mock = GoogleDocsMock::new();
	let docs = mock.clone();
	with_scene(&mock, async move |scene| {
		let template = GoogleDocsMock::TEMPLATE;
		docs.shelf().meanwhile = Some("PS ");
		ask(
			&scene,
			post(
				&format!("google_docs/append/{template}"),
				json!({ "document": "**Ann**" }),
			),
		)
		.await?;
		let path = format!("google_docs/read/{template}");
		let read = ask(&scene, Request::get(&path)).await?;
		read["tabs"][0]["text"].xpect_eq(json!(
			"## PS 🌱 Dear **{{name}}**, your cups are {{state}}.\n\n\
			 Thanks\n\n**Ann**"
		));
		docs.shelf().meanwhile = Some("PPS ");
		ask(
			&scene,
			post(
				&format!("google_docs/comment/{template}"),
				json!({ "text": "All of them?", "on": "your cups" }),
			),
		)
		.await?;
		docs.document(template).threads.last().unwrap()["plainTextQuote"]
			.xpect_eq(json!("your cups"));
		// what was read is no longer so
		let before = docs.document(template).text(0);
		for (verb, body) in [
			("append", json!({ "document": "Late" })),
			(
				"replace",
				json!({ "replacements": [
					{ "find": "Thanks", "with": "Late" },
				]}),
			),
		] {
			let mut body = body;
			body["revision"] = read["revision"].clone();
			let path = format!("google_docs/{verb}/{template}");
			refusal(&scene, post(&path, body))
				.await
				.xpect_contains("changed since that revision");
		}
		docs.document(template).text(0).xpect_eq(before);
		// what is refused for another reason is asked for once
		docs.shelf().refuses = true;
		let writes = docs.shelf().writes;
		let path = format!("google_docs/append/{template}");
		refusal(&scene, post(&path, json!({ "document": "Late" })))
			.await
			.xpect_contains("Invalid requests[0]");
		docs.shelf().writes.xpect_eq(writes + 1);
		OK
	})
	.await;
}

/// Its words, whose they are and whether it is settled, and an answer that
/// settles it.
#[beet::test]
async fn comments() {
	let mock = GoogleDocsMock::new();
	let docs = mock.clone();
	with_scene(&mock, async move |scene| {
		let template = GoogleDocsMock::TEMPLATE;
		let read = || {
			ask(
				&scene,
				Request::get(format!("google_docs/comments/{template}")),
			)
		};
		read().await?.xpect_eq(json!([{
			"id": "comment-0", "on": "your cups", "author": "Ann",
			"is_own": true, "text": "Is this still so?",
			"written": 1_798_102_800_000_u64, "is_resolved": false,
			"replies": [{
				"id": "post-robin", "author": "Robin Reed", "is_own": false,
				"text": "It is", "written": 1_798_104_600_000_u64,
			}],
		}]));
		let path = format!("google_docs/comment/{template}");
		let answer = ask(
			&scene,
			post(
				&path,
				json!({
					"text": "Thank you", "reply_to": "comment-0",
					"resolve": true,
				}),
			),
		)
		.await?;
		answer["comment"].xpect_eq(json!("comment-0"));
		let comments = read().await?;
		comments[0]["is_resolved"].xpect_eq(json!(true));
		comments[0]["replies"][1]["id"].xpect_eq(answer["reply"].clone());
		// past a pair of units that are one letter, and bold words
		ask(
			&scene,
			post(&path, json!({ "text": "Whose?", "on": "{{name}}, your" })),
		)
		.await?;
		read().await?[1]["on"].xpect_eq(json!("{{name}}, your"));
		ask(
			&scene,
			post(&path, json!({ "text": "Friend?", "on": "Dear" })),
		)
		.await?;
		read().await?[2]["on"].xpect_eq(json!("Dear"));

		// nothing is said where it is not meant
		let count = docs.document(template).threads.len();
		for (body, says) in [
			(json!({ "text": " ", "on": "Thanks" }), "says something"),
			(
				json!({ "text": "é".repeat(1_025), "on": "Thanks" }),
				"2048 bytes at most, and this one is 2050",
			),
			(json!({ "text": "So?" }), "one of the two"),
			(json!({ "text": "So?", "on": "{{name}}" }), "in 2 places"),
			(
				json!({ "text": "So?", "on": "Thanks", "resolve": true }),
				"only an answer",
			),
		] {
			refusal(&scene, post(&path, body))
				.await
				.xpect_contains(says);
		}
		docs.shelf().loses_comments = true;
		refusal(
			&scene,
			post(&path, json!({ "text": "So?", "on": "Thanks" })),
		)
		.await
		.xpect_contains("could not keep");
		docs.document(template).threads.len().xpect_eq(count);
		OK
	})
	.await;
}

/// Whoever may only comment comments, and is told that more is not theirs.
#[beet::test]
async fn goes_by_what_the_account_may() {
	with_scene(&GoogleDocsMock::new(), async move |scene| {
		let commented = GoogleDocsMock::COMMENTED;
		ask(
			&scene,
			post(
				&format!("google_docs/comment/{commented}"),
				json!({ "text": "Which?", "on": "Glazes" }),
			),
		)
		.await?["comment"]
			.xpect_eq(json!("comment-1"));
		refusal(
			&scene,
			post(
				&format!("google_docs/append/{commented}"),
				json!({ "document": "More" }),
			),
		)
		.await
		.xpect_contains("and not edit it");
		refusal(
			&scene,
			post(
				&format!("google_docs/append/{}", GoogleDocsMock::VIEWED),
				json!({ "document": "More" }),
			),
		)
		.await
		.xpect_contains("forbidden");
		for missing in ["1Gone", "1Picture"] {
			refusal(
				&scene,
				Request::get(format!("google_docs/read/{missing}")),
			)
			.await
			.xpect_contains("not found");
		}
		// no address, which would be another path
		refusal(&scene, Request::get("google_docs/read/a%2Fb"))
			.await
			.xpect_contains("no document's id");
		OK
	})
	.await;
}

/// What whoever consents to it is told, and that it fails where the act would.
#[beet::test]
async fn shows_what_it_would_do() {
	with_scene(&GoogleDocsMock::new(), async move |scene| {
		let tag = scene
			.world()
			.with_state::<Query<Entity, With<GoogleDocsApi>>, _>(|query| {
				query.iter().next()
			})
			.await
			.unwrap();
		let tag = scene.world().entity(tag);
		let at = |verb: &str, body: Json| {
			let template = GoogleDocsMock::TEMPLATE;
			post(&format!("{verb}?document={template}"), body)
		};
		let named = "`Letter, Ann's` (1TemplateOfThePottery) of office";
		tag.call_detached(
			GoogleDocsCreate::describe.into_action(),
			at(
				"create",
				json!({ "title": "Notes", "document": "Come *early*" }),
			),
		)
		.await?
		.xpect_eq("a new document `Notes` of office, 2 words: `Come early`");
		tag.call_detached(
			GoogleDocsCopy::describe.into_action(),
			at("copy", json!({})).with_param("title", "Letter to Robin"),
		)
		.await?
		.xpect_eq(format!(
			"a copy called `Letter to Robin` of {named}, in its folder and \
			 seen by whoever shares that"
		));
		tag.call_detached(
			GoogleDocsAppend::describe.into_action(),
			at("append", json!({ "document": "word ".repeat(31) })),
		)
		.await?
		.xpect_eq(format!(
			"add to the end of {named}, 31 words beginning `{}`",
			["word"; 30].join(" ")
		));
		let body = json!({ "replacements": [
			{ "find": "{{name}}", "with": "Robin", "every": true },
			{ "find": "Thanks", "with": "" },
		]});
		tag.call_detached(
			GoogleDocsReplace::describe.into_action(),
			at("replace", body.clone()),
		)
		.await?
		.xpect_eq(format!(
			"replace in {named}: every `{{{{name}}}}` with `Robin`, `Thanks` \
			 with ``"
		));
		tag.call_detached(
			GoogleDocsSuggest::describe.into_action(),
			at("suggest", body),
		)
		.await?
		.xpect_starts_with(format!("suggest replacing in {named}").as_str());
		tag.call_detached(
			GoogleDocsComment::describe.into_action(),
			at("comment", json!({ "text": "So?", "on": "Thanks" })),
		)
		.await?
		.xpect_eq(format!("comment on `Thanks` in {named}: `So?`"));
		tag.call_detached(
			GoogleDocsComment::describe.into_action(),
			at(
				"comment",
				json!({ "text": "Yes", "reply_to": "c1", "resolve": true }),
			),
		)
		.await?
		.xpect_eq(format!(
			"answer and resolve the comment c1 in {named}: `Yes`"
		));
		tag.call_detached(
			GoogleDocsAppend::describe.into_action(),
			post("append?document=1Gone", json!({ "document": "More" })),
		)
		.await
		.xpect_err();
		OK
	})
	.await;
}
