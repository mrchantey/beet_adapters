//! A stand-in for a person's presentations, answering as the
//! [reference](https://developers.google.com/workspace/slides/api/reference/rest)
//! has each method, with Drive's listing and copying beside them.
//!
//! What no page says is assumed as follows: a refusal is of the form Google's
//! other products give, a new presentation has a title slide, a slide is made
//! with every place of its layout but the number's, text past a text's own end
//! or taken out of an empty one is refused, `replaceAllText` reaches every page
//! where none is named, the speaker's notes of a slide not among them, and a
//! picture is kept on a host that is sent no token.
use super::api::*;
use super::draft::*;
use crate::editor::mock::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use core::ops::Range;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;

#[derive(Clone)]
struct GoogleSlidesMock(Arc<Mutex<Shelf>>);

#[derive(Clone, Default)]
struct Shelf {
	decks: Vec<MockDeck>,
	/// How many ids were made.
	made: usize,
	/// The title of a slide a person puts first as the next write arrives.
	meanwhile: Option<&'static str>,
	/// Find none of the words to replace from here.
	replaces_none: bool,
	/// Refuse every write that has this request.
	refuses: Option<&'static str>,
	/// How many writes arrived.
	writes: usize,
}

#[derive(Clone, Default)]
struct MockDeck {
	id: String,
	title: String,
	revision: usize,
	/// Whether the account may only read it.
	is_viewed: bool,
	is_trashed: bool,
	is_deck: bool,
	slides: Vec<MockSlide>,
	layouts: Vec<MockLayout>,
}

/// One of a theme, which has a master for each `master` its layouts name.
#[derive(Clone)]
struct MockLayout {
	id: String,
	master: String,
	name: &'static str,
	display_name: &'static str,
	/// Each place on it.
	places: Vec<&'static str>,
	/// Words of its own, that no slide of it holds.
	words: MockText,
}

#[derive(Clone)]
struct MockSlide {
	id: String,
	layout: String,
	master: String,
	is_skipped: bool,
	elements: Vec<MockElement>,
	/// The id notes are written to.
	notes_id: String,
	/// The shape they are in, which may not be there.
	notes: Option<MockText>,
}

#[derive(Clone)]
struct MockElement {
	id: String,
	title: &'static str,
	description: &'static str,
	kind: MockKind,
}

#[derive(Clone)]
enum MockKind {
	/// What it is a place for, and its text.
	Shape(Option<String>, MockText),
	/// Its cells by row, none where one is spanned by another.
	Table(Vec<Vec<Option<MockCell>>>),
	Group(Vec<MockElement>),
	/// Any other, as it is given.
	Other(Json),
}

#[derive(Clone, Default)]
struct MockCell {
	text: MockText,
	/// How many rows and columns it spans besides its own.
	spans: (usize, usize),
}

/// The text of a shape or a cell, one unit for each index
/// ([Text structure and styling](https://developers.google.com/workspace/slides/api/concepts/text)).
#[derive(Clone, PartialEq)]
struct MockText {
	units: Vec<Unit>,
	/// The preset of each list.
	lists: Vec<String>,
}

#[derive(Clone, PartialEq)]
struct Unit {
	kind: UnitKind,
	style: Json,
}

#[derive(Clone, PartialEq)]
enum UnitKind {
	/// Half of a letter, or the whole of one.
	Text(u16),
	/// The slide's number.
	Auto,
	/// Ends a paragraph, with its list and level where it is of one.
	End(Option<(usize, usize)>),
}

impl Default for MockText {
	/// "There is always an implicit newline character at the end".
	fn default() -> Self {
		Self {
			units: vec![Unit {
				kind: UnitKind::End(None),
				style: json!({}),
			}],
			lists: default(),
		}
	}
}

impl MockText {
	fn new(text: &str) -> Self { Self::of(&[(text, json!({}))]) }

	/// Runs, each of a style.
	fn of(runs: &[(&str, Json)]) -> Self {
		let mut this = Self::default();
		for (text, style) in runs {
			let end = this.units.pop().unwrap();
			this.units.extend(Self::units(text, style, &end));
			this.units.push(end);
		}
		this
	}

	fn units(text: &str, style: &Json, end: &Unit) -> Vec<Unit> {
		text.encode_utf16()
			.map(|unit| match unit == u16::from(b'\n') {
				true => {
					let mut style = style.clone();
					// "Links are not settable on newline characters"
					style.as_object_mut().unwrap().remove("link");
					Unit {
						style,
						..end.clone()
					}
				}
				false => Unit {
					kind: UnitKind::Text(unit),
					style: style.clone(),
				},
			})
			.collect()
	}

	/// Where its own words end, before the newline that is implied.
	fn end(&self) -> usize { self.units.len() - 1 }

	fn plain(&self) -> String {
		let units = self
			.units
			.iter()
			.map(|unit| match unit.kind {
				UnitKind::Text(unit) => unit,
				UnitKind::Auto => u16::from(b'#'),
				UnitKind::End(_) => u16::from(b'\n'),
			})
			.collect::<Vec<_>>();
		String::from_utf16(&units).unwrap()
	}

	fn paragraphs(&self) -> Vec<Range<usize>> {
		let mut start = 0;
		self.units
			.iter()
			.enumerate()
			.filter(|(_, unit)| matches!(unit.kind, UnitKind::End(_)))
			.map(|(index, _)| {
				let paragraph = start..index + 1;
				start = index + 1;
				paragraph
			})
			.collect()
	}

	/// <https://developers.google.com/workspace/slides/api/reference/rest/v1/presentations/request#inserttextrequest>
	fn insert(&mut self, index: usize, text: &str) -> Answered<()> {
		if index > self.end() {
			return Err(GoogleRefusal::invalid(format!(
				"The insertion index ({index}) should not be greater than the \
				 existing text length ({}).",
				self.end()
			)));
		}
		let end = self.units[index..]
			.iter()
			.find(|unit| matches!(unit.kind, UnitKind::End(_)))
			.unwrap()
			.clone();
		let style = self.units[index.saturating_sub(1)].style.clone();
		// "will be stripped out of the inserted text"
		let text = text
			.chars()
			.filter(|letter| {
				!matches!(
					letter,
					'\0'..='\u{8}' | '\u{c}'..='\u{1f}'
						| '\u{e000}'..='\u{f8ff}'
				)
			})
			.collect::<String>();
		self.units
			.splice(index..index, Self::units(&text, &style, &end));
		Ok(())
	}

	/// A `Range` of it, within its own words.
	fn range(&self, asked: &Json) -> Answered<Range<usize>> {
		require_known(asked, &["type", "startIndex", "endIndex"])?;
		let range = match asked["type"].as_str() {
			Some("ALL") => 0..self.end(),
			Some("FIXED_RANGE") => {
				number(&asked["startIndex"])?..number(&asked["endIndex"])?
			}
			_ => return Err(GoogleRefusal::invalid("Invalid range type")),
		};
		if range.is_empty() || range.end > self.end() {
			return Err(GoogleRefusal::invalid(format!(
				"The range {range:?} is not of a text of {}.",
				self.end()
			)));
		}
		Ok(range)
	}

	/// <https://developers.google.com/workspace/slides/api/reference/rest/v1/presentations/request#updatetextstylerequest>
	fn style(
		&mut self,
		range: Range<usize>,
		style: &Json,
		fields: &str,
	) -> Answered<()> {
		const KNOWN: [&str; 6] = [
			"bold",
			"italic",
			"strikethrough",
			"weightedFontFamily",
			"baselineOffset",
			"link",
		];
		require_known(style, &KNOWN)?;
		for field in fields.split(',') {
			if !KNOWN.contains(&field) {
				return Err(GoogleRefusal::invalid(format!(
					"Invalid field: {field}"
				)));
			}
			for unit in &mut self.units[range.clone()] {
				let held = unit.style.as_object_mut().unwrap();
				let is_end = matches!(unit.kind, UnitKind::End(_));
				match style.get(field) {
					Some(_) if field == "link" && is_end => {}
					Some(value) => {
						held.insert(field.into(), value.clone());
						// "the text will be underlined"
						if field == "link" {
							held.insert("underline".into(), true.into());
						}
					}
					None => {
						held.remove(field);
					}
				}
			}
		}
		Ok(())
	}

	/// <https://developers.google.com/workspace/slides/api/reference/rest/v1/presentations/request#createparagraphbulletsrequest>
	fn bullet(&mut self, range: Range<usize>, preset: &str) -> Answered<()> {
		if !matches!(
			preset,
			"BULLET_DISC_CIRCLE_SQUARE" | "NUMBERED_DIGIT_ALPHA_ROMAN"
		) {
			return Err(GoogleRefusal::invalid(format!(
				"Invalid value at 'bullet_preset': {preset}"
			)));
		}
		let paragraphs = self.paragraphs();
		let first = paragraphs
			.iter()
			.position(|held| held.end > range.start)
			.unwrap();
		// "added to that preceding list"
		let before = first
			.checked_sub(1)
			.and_then(|index| {
				match self.units[paragraphs[index].end - 1].kind {
					UnitKind::End(bullet) => bullet,
					_ => None,
				}
			})
			.map(|(list, _)| list)
			.filter(|list| self.lists[*list] == preset);
		let list = before.unwrap_or_else(|| {
			self.lists.push(preset.into());
			self.lists.len() - 1
		});
		for paragraph in paragraphs
			.into_iter()
			.filter(|held| held.end > range.start && held.start < range.end)
			.rev()
		{
			// "these leading tabs are removed by this request"
			let level = self.units[paragraph.clone()]
				.iter()
				.take_while(|unit| unit.kind == UnitKind::Text(9))
				.count();
			self.units[paragraph.end - 1].kind =
				UnitKind::End(Some((list, level)));
			self.units.drain(paragraph.start..paragraph.start + level);
		}
		Ok(())
	}

	/// How many places held `words`, each in the style of its first letter.
	fn replace(&mut self, words: &str, with: &str) -> usize {
		let words = words.encode_utf16().collect::<Vec<_>>();
		let mut count = 0;
		let mut index = 0;
		while index + words.len() <= self.units.len() {
			let is_there = self.units[index..index + words.len()]
				.iter()
				.zip(&words)
				.all(|(unit, word)| unit.kind == UnitKind::Text(*word));
			if !is_there {
				index += 1;
				continue;
			}
			let style = self.units[index].style.clone();
			let end = self.units[index..]
				.iter()
				.find(|unit| matches!(unit.kind, UnitKind::End(_)))
				.unwrap()
				.clone();
			let units = Self::units(with, &style, &end);
			let len = units.len();
			self.units.splice(index..index + words.len(), units);
			index += len;
			count += 1;
		}
		count
	}

	/// `TextContent`, a run for each style in a row.
	fn shape(&self) -> Json {
		let mut elements = Vec::new();
		let mut counts = HashMap::<(usize, usize), usize>::default();
		let mut element = |range: Range<usize>, name: &str, held: Json| {
			let mut element = json!({ "endIndex": range.end, name: held });
			// one at its default is left out
			if range.start != 0 {
				element["startIndex"] = range.start.into();
			}
			elements.push(element);
		};
		for paragraph in self.paragraphs() {
			let mut marker = json!({ "style": {} });
			if let UnitKind::End(Some((list, level))) =
				self.units[paragraph.end - 1].kind
			{
				let count = counts.entry((list, level)).or_default();
				*count += 1;
				let is_ordered = self.lists[list].starts_with("NUMBERED");
				let glyph = match (is_ordered, level) {
					(true, 1) => {
						format!("{}.", "abc".chars().nth(*count - 1).unwrap())
					}
					(true, _) => format!("{count}."),
					// a letter, as another editor's circle may be
					(false, 1) => "o".into(),
					(false, _) => "●".into(),
				};
				marker["bullet"] = json!({
					"listId": format!("list-{list}"),
					"glyph": glyph,
					"bulletStyle": {},
				});
				if level > 0 {
					marker["bullet"]["nestingLevel"] = level.into();
				}
			}
			element(paragraph.clone(), "paragraphMarker", marker);
			let mut start = paragraph.start;
			while start < paragraph.end {
				let first = &self.units[start];
				if first.kind == UnitKind::Auto {
					element(
						start..start + 1,
						"autoText",
						json!({
							"type": "SLIDE_NUMBER",
							"content": "7",
							"style": first.style,
						}),
					);
					start += 1;
					continue;
				}
				let units = self.units[start..paragraph.end]
					.iter()
					.take_while(|unit| {
						unit.kind != UnitKind::Auto && unit.style == first.style
					})
					.map(|unit| match unit.kind {
						UnitKind::Text(unit) => unit,
						_ => u16::from(b'\n'),
					})
					.collect::<Vec<_>>();
				let content = String::from_utf16(&units).unwrap();
				element(
					start..start + units.len(),
					"textRun",
					json!({ "content": content, "style": first.style }),
				);
				start += units.len();
			}
		}
		json!({ "textElements": elements })
	}
}

impl MockCell {
	fn new(text: &str) -> Self {
		Self {
			text: MockText::new(text),
			..default()
		}
	}

	fn spanning(mut self, rows: usize, columns: usize) -> Self {
		self.spans = (rows - 1, columns - 1);
		self
	}

	fn shape(&self, row: usize, column: usize) -> Json {
		// each at its default is left out
		let mut location = json!({});
		for (name, index) in [("rowIndex", row), ("columnIndex", column)] {
			if index > 0 {
				location[name] = index.into();
			}
		}
		json!({
			"location": location,
			"rowSpan": self.spans.0 + 1,
			"columnSpan": self.spans.1 + 1,
			"text": self.text.shape(),
		})
	}
}

impl MockElement {
	fn new(id: &str, kind: MockKind) -> Self {
		Self {
			id: id.into(),
			title: "",
			description: "",
			kind,
		}
	}

	fn place(id: &str, place: &str, text: MockText) -> Self {
		Self::new(id, MockKind::Shape(Some(place.into()), text))
	}

	fn shape(&self) -> Json {
		let mut shape = match &self.kind {
			MockKind::Shape(place, text) => {
				let mut shape = json!({ "shapeType": "TEXT_BOX" });
				if text.end() > 0 {
					shape["text"] = text.shape();
				}
				if let Some(place) = place {
					shape["placeholder"] =
						json!({ "type": place, "parentObjectId": "parent" });
				}
				json!({ "shape": shape })
			}
			MockKind::Table(rows) => {
				// "represented only once with a `columnSpan` greater than 1"
				let shaped = rows
					.iter()
					.enumerate()
					.map(|(index, row)| {
						let cells = row
							.iter()
							.enumerate()
							.filter_map(|(column, cell)| {
								cell.as_ref()?.shape(index, column).xsome()
							})
							.collect::<Vec<_>>();
						json!({ "tableCells": cells })
					})
					.collect::<Vec<_>>();
				json!({ "table": {
					"rows": rows.len(),
					"columns": rows[0].len(),
					"tableRows": shaped,
				}})
			}
			MockKind::Group(children) => {
				let children =
					children.iter().map(Self::shape).collect::<Vec<_>>();
				json!({ "elementGroup": { "children": children } })
			}
			MockKind::Other(shape) => shape.clone(),
		};
		shape["objectId"] = self.id.clone().into();
		for (name, words) in
			[("title", self.title), ("description", self.description)]
		{
			if !words.is_empty() {
				shape[name] = words.into();
			}
		}
		shape
	}

	fn texts_mut(&mut self) -> Vec<&mut MockText> {
		match &mut self.kind {
			MockKind::Shape(_, text) => vec![text],
			MockKind::Table(rows) => rows
				.iter_mut()
				.flatten()
				.flatten()
				.map(|cell| &mut cell.text)
				.collect(),
			MockKind::Group(children) => {
				children.iter_mut().flat_map(Self::texts_mut).collect()
			}
			MockKind::Other(_) => Vec::new(),
		}
	}
}

impl MockSlide {
	/// One of `layout`, each place on it by the id `placed` names for it.
	fn new(
		id: &str,
		layout: &MockLayout,
		placed: &HashMap<String, String>,
	) -> Self {
		let elements = layout
			.places
			.iter()
			.enumerate()
			.filter(|(_, place)| **place != "SLIDE_NUMBER")
			.map(|(index, place)| {
				let id = placed
					.get(&layout.place_id(index))
					.cloned()
					.unwrap_or_else(|| format!("{id}-place-{index}"));
				MockElement::place(&id, place, default())
			})
			.collect();
		Self {
			id: id.into(),
			layout: layout.id.clone(),
			master: layout.master.clone(),
			is_skipped: false,
			elements,
			notes_id: format!("{id}-notes"),
			notes: Some(default()),
		}
	}

	fn shape(&self) -> Json {
		let mut notes = vec![json!({
			"objectId": format!("{}-image", self.id),
			"shape": { "placeholder": { "type": "SLIDE_IMAGE" } },
		})];
		if let Some(text) = &self.notes {
			let mut shape =
				MockElement::place(&self.notes_id, "BODY", default()).shape();
			// the newline each text ends in is left of one emptied
			shape["shape"]["text"] = text.shape();
			notes.push(shape);
		}
		let elements = self
			.elements
			.iter()
			.map(MockElement::shape)
			.collect::<Vec<_>>();
		let mut shape = json!({
			"objectId": self.id,
			"pageElements": elements,
			"slideProperties": {
				"layoutObjectId": self.layout,
				"masterObjectId": self.master,
				"notesPage": {
					"objectId": format!("{}-page", self.id),
					"pageType": "NOTES",
					"pageElements": notes,
					"notesProperties": {
						"speakerNotesObjectId": self.notes_id,
					},
				},
			},
		});
		if self.is_skipped {
			shape["slideProperties"]["isSkipped"] = true.into();
		}
		shape
	}

	fn notes(&self) -> String {
		self.notes
			.as_ref()
			.map(|notes| notes.plain().trim_end().to_string())
			.unwrap_or_default()
	}

	/// The words of each element of it that has any.
	fn words(&self) -> Vec<String> {
		self.clone()
			.elements
			.iter_mut()
			.flat_map(MockElement::texts_mut)
			.map(|text| text.plain().trim_end().to_string())
			.filter(|text| !text.is_empty())
			.collect()
	}
}

impl MockLayout {
	fn new(
		master: &str,
		name: &'static str,
		display_name: &'static str,
		places: &[&'static str],
	) -> Self {
		Self {
			id: format!("{master}-{}", name.to_lowercase()),
			master: master.into(),
			name,
			display_name,
			places: places.to_vec(),
			words: MockText::new("For {{name}}"),
		}
	}

	/// The theme of a new presentation, in which several layouts have a title
	/// and a text.
	fn theme(master: &str) -> Vec<Self> {
		let layouts: [(&str, &str, &[&str]); 7] = [
			("TITLE", "Title slide", &[
				"CENTERED_TITLE",
				"SUBTITLE",
				"SLIDE_NUMBER",
			]),
			("BIG_NUMBER", "Big number", &["TITLE", "BODY"]),
			("SECTION_HEADER", "Section header", &["TITLE"]),
			("TITLE_AND_BODY", "Title and body", &[
				"TITLE",
				"BODY",
				"SLIDE_NUMBER",
			]),
			("TITLE_AND_TWO_COLUMNS", "Title and two columns", &[
				"TITLE", "BODY", "BODY",
			]),
			("TITLE_ONLY", "Title only", &["TITLE"]),
			("BLANK", "Blank", &[]),
		];
		layouts
			.into_iter()
			.map(|(name, shown, places)| Self::new(master, name, shown, places))
			.collect()
	}

	fn place_id(&self, index: usize) -> String {
		format!("{}-{index}", self.id)
	}

	fn shape(&self) -> Json {
		let mut elements = self
			.places
			.iter()
			.enumerate()
			.map(|(index, place)| {
				MockElement::place(&self.place_id(index), place, default())
					.shape()
			})
			.collect::<Vec<_>>();
		let words = MockKind::Shape(None, self.words.clone());
		elements.push(
			MockElement::new(&format!("{}-words", self.id), words).shape(),
		);
		json!({
			"objectId": self.id,
			"pageType": "LAYOUT",
			"pageElements": elements,
			"layoutProperties": {
				"masterObjectId": self.master,
				"name": self.name,
				"displayName": self.display_name,
			},
		})
	}
}

impl MockDeck {
	/// A presentation as it is made, of a title slide alone.
	fn new(id: &str, title: &str) -> Self {
		let layouts = MockLayout::theme("master");
		Self {
			id: id.into(),
			title: title.into(),
			is_deck: true,
			slides: vec![MockSlide::new("first", &layouts[0], &default())],
			layouts,
			..default()
		}
	}

	/// With a slide for each title and text in place of the one it has.
	fn with_words(mut self, words: &[(&str, &str)]) -> Self {
		let layout = self
			.layouts
			.iter()
			.find(|layout| layout.name == "TITLE_AND_BODY")
			.unwrap();
		self.slides = words
			.iter()
			.enumerate()
			.map(|(index, (title, text))| {
				let id = format!("slide-{}", index + 1);
				let mut slide = MockSlide::new(&id, layout, &default());
				for (element, text) in
					slide.elements.iter_mut().zip([title, text])
				{
					*element.texts_mut()[0] = MockText::new(text);
				}
				slide
			})
			.collect();
		self
	}

	fn revision(&self) -> String {
		format!("rev-{}-{}", self.id, self.revision)
	}

	fn masters(&self) -> Vec<&str> {
		let mut masters = Vec::new();
		for layout in &self.layouts {
			if !masters.contains(&layout.master.as_str()) {
				masters.push(&layout.master);
			}
		}
		masters
	}

	fn shape(&self) -> Json {
		let slides =
			self.slides.iter().map(MockSlide::shape).collect::<Vec<_>>();
		let layouts = self
			.layouts
			.iter()
			.map(MockLayout::shape)
			.collect::<Vec<_>>();
		let masters = self
			.masters()
			.into_iter()
			.map(|master| {
				json!({
					"objectId": master,
					"pageType": "MASTER",
					"pageElements": [],
				})
			})
			.collect::<Vec<_>>();
		let mut shape = json!({
			"presentationId": self.id,
			"title": self.title,
			"slides": slides,
			"layouts": layouts,
			"masters": masters,
			"locale": "en",
		});
		// "Only populated if the user has edit access"
		if !self.is_viewed {
			shape["revisionId"] = self.revision().into();
		}
		shape
	}

	fn slide(&self, id: &str) -> &MockSlide {
		self.slides.iter().find(|slide| slide.id == id).unwrap()
	}

	/// "it must be unique among all pages and page elements"
	fn require_new(&self, id: &str) -> Answered<()> {
		let is_well = (5..=50).contains(&id.len())
			&& id.chars().enumerate().all(|(index, letter)| {
				letter.is_ascii_alphanumeric()
					|| letter == '_'
					|| (index > 0 && "-:".contains(letter))
			});
		if !is_well {
			return Err(GoogleRefusal::invalid(format!(
				"The object ID ({id}) is not valid."
			)));
		}
		let is_on = |shape: &Json| {
			// of every page, and each element of it
			let mut held = vec![shape];
			while let Some(shape) = held.pop() {
				if shape["objectId"] == id {
					return true;
				}
				held.extend(match shape {
					Json::Array(items) => items.iter().collect::<Vec<_>>(),
					Json::Object(fields) => fields.values().collect(),
					_ => Vec::new(),
				});
			}
			false
		};
		let is_taken = is_on(&self.shape());
		match is_taken {
			true => Err(GoogleRefusal::invalid(format!(
				"The object ID ({id}) should be unique among all pages and \
				 page elements in the presentation."
			))),
			false => Ok(()),
		}
	}

	/// The text a request names, a slide's notes being made where they are
	/// written to.
	fn text(&mut self, asked: &Json) -> Answered<&mut MockText> {
		let id = asked["objectId"].as_str().unwrap_or_default();
		let cell = &asked["cellLocation"];
		let missing = || {
			GoogleRefusal::invalid(format!(
				"The object ({id}) could not be found."
			))
		};
		for slide in &mut self.slides {
			if slide.notes_id == id {
				if slide.notes.is_none() {
					// "the actual shape may have different object ID"
					slide.notes_id = format!("{id}-made");
				}
				return Ok(slide.notes.get_or_insert_default());
			}
			for element in &mut slide.elements {
				if element.id != id {
					continue;
				}
				return match &mut element.kind {
					MockKind::Shape(_, text) if cell.is_null() => Ok(text),
					MockKind::Table(rows) if !cell.is_null() => {
						require_known(cell, &["rowIndex", "columnIndex"])?;
						let row = number(&cell["rowIndex"])?;
						let column = number(&cell["columnIndex"])?;
						rows.get_mut(row)
							.and_then(|row| row.get_mut(column)?.as_mut())
							.map(|cell| &mut cell.text)
							.ok_or_else(missing)
					}
					_ => Err(GoogleRefusal::invalid(format!(
						"Object ({id}) does not allow text editing."
					))),
				};
			}
		}
		Err(missing())
	}

	fn apply(&mut self, name: &str, asked: &Json) -> Answered {
		let known = |fields: &[&str]| require_known(asked, fields);
		match name {
			"createSlide" => self.create_slide(asked),
			"createTable" => self.create_table(asked),
			"insertText" => {
				known(&["objectId", "cellLocation", "text", "insertionIndex"])?;
				let words = asked["text"].as_str().unwrap_or_default();
				let index = number(&asked["insertionIndex"])?;
				self.text(asked)?.insert(index, words)?;
				Ok(json!({}))
			}
			"deleteText" => {
				known(&["objectId", "cellLocation", "textRange"])?;
				let text = self.text(asked)?;
				let range = text.range(&asked["textRange"])?;
				text.units.drain(range);
				Ok(json!({}))
			}
			"updateTextStyle" => {
				known(&[
					"objectId",
					"cellLocation",
					"textRange",
					"style",
					"fields",
				])?;
				let fields = asked["fields"].as_str().unwrap_or_default();
				let text = self.text(asked)?;
				let range = text.range(&asked["textRange"])?;
				text.style(range, &asked["style"], fields)?;
				Ok(json!({}))
			}
			"createParagraphBullets" => {
				known(&[
					"objectId",
					"cellLocation",
					"textRange",
					"bulletPreset",
				])?;
				let preset = asked["bulletPreset"].as_str().unwrap_or_default();
				let text = self.text(asked)?;
				let range = text.range(&asked["textRange"])?;
				text.bullet(range, preset)?;
				Ok(json!({}))
			}
			"replaceAllText" => self.replace(asked),
			"deleteObject" => {
				known(&["objectId"])?;
				let id = asked["objectId"].as_str().unwrap();
				let count = self.slides.len();
				self.slides.retain(|slide| slide.id != id);
				match self.slides.len() < count {
					true => Ok(json!({})),
					false => Err(GoogleRefusal::invalid(format!(
						"The object ({id}) could not be found."
					))),
				}
			}
			name => Err(GoogleRefusal::invalid(format!(
				"Unknown name \"{name}\" at 'requests[0]'"
			))),
		}
	}

	/// <https://developers.google.com/workspace/slides/api/reference/rest/v1/presentations/request#createsliderequest>
	fn create_slide(&mut self, asked: &Json) -> Answered {
		require_known(asked, &[
			"objectId",
			"insertionIndex",
			"slideLayoutReference",
			"placeholderIdMappings",
		])?;
		let id = asked["objectId"].as_str().unwrap();
		self.require_new(id)?;
		let index = number(&asked["insertionIndex"])?;
		if index > self.slides.len() {
			return Err(GoogleRefusal::invalid("The insertion index"));
		}
		// "the current master"
		let master = match self.slides.get(index.saturating_sub(1)) {
			Some(slide) => slide.master.clone(),
			None => self.masters()[0].to_string(),
		};
		require_known(&asked["slideLayoutReference"], &["layoutId"])?;
		let layout = self
			.layouts
			.iter()
			.filter(|layout| layout.master == master)
			.find(|layout| {
				asked["slideLayoutReference"]["layoutId"] == layout.id.as_str()
			})
			.cloned()
			.ok_or_else(|| {
				GoogleRefusal::invalid(
					"The layout is not present in the current master.",
				)
			})?;
		let mut placed = HashMap::default();
		for mapping in asked["placeholderIdMappings"].as_array().unwrap() {
			require_known(mapping, &["layoutPlaceholderObjectId", "objectId"])?;
			let place = mapping["layoutPlaceholderObjectId"].as_str().unwrap();
			let is_there = (0..layout.places.len())
				.any(|index| layout.place_id(index) == place);
			if !is_there {
				return Err(GoogleRefusal::invalid(format!(
					"The layout placeholder ({place}) could not be found."
				)));
			}
			let id = mapping["objectId"].as_str().unwrap();
			self.require_new(id)?;
			placed.insert(place.to_string(), id.to_string());
		}
		let slide = MockSlide::new(id, &layout, &placed);
		self.slides.insert(index, slide);
		Ok(json!({ "createSlide": { "objectId": id } }))
	}

	/// <https://developers.google.com/workspace/slides/api/reference/rest/v1/presentations/request#createtablerequest>
	fn create_table(&mut self, asked: &Json) -> Answered {
		require_known(asked, &[
			"objectId",
			"elementProperties",
			"rows",
			"columns",
		])?;
		require_known(&asked["elementProperties"], &["pageObjectId"])?;
		let id = asked["objectId"].as_str().unwrap();
		self.require_new(id)?;
		let rows = number(&asked["rows"])?;
		let columns = number(&asked["columns"])?;
		if rows == 0 || columns == 0 {
			return Err(GoogleRefusal::invalid("a table of nothing"));
		}
		let page = &asked["elementProperties"]["pageObjectId"];
		let slide = self
			.slides
			.iter_mut()
			.find(|slide| *page == slide.id.as_str())
			.ok_or_else(|| GoogleRefusal::invalid("no such page"))?;
		slide.elements.push(MockElement::new(
			id,
			MockKind::Table(vec![vec![Some(default()); columns]; rows]),
		));
		Ok(json!({ "createTable": { "objectId": id } }))
	}

	/// <https://developers.google.com/workspace/slides/api/reference/rest/v1/presentations/request#replacealltextrequest>
	fn replace(&mut self, asked: &Json) -> Answered {
		require_known(asked, &[
			"replaceText",
			"pageObjectIds",
			"containsText",
		])?;
		let criteria = &asked["containsText"];
		require_known(criteria, &["text", "matchCase", "searchByRegex"])?;
		assert_eq!(criteria["matchCase"], json!(true));
		assert_eq!(criteria["searchByRegex"], json!(false));
		let pages = asked["pageObjectIds"]
			.as_array()
			.into_iter()
			.flatten()
			.map(|page| page.as_str().unwrap().to_string())
			.collect::<Vec<_>>();
		for page in &pages {
			if !self.slides.iter().any(|slide| slide.id == *page) {
				return Err(GoogleRefusal::invalid(format!(
					"The page ({page}) could not be found."
				)));
			}
		}
		let words = criteria["text"].as_str().unwrap();
		let with = asked["replaceText"].as_str().unwrap();
		let mut count = 0;
		for slide in &mut self.slides {
			if !pages.is_empty() && !pages.contains(&slide.id) {
				continue;
			}
			for text in
				slide.elements.iter_mut().flat_map(MockElement::texts_mut)
			{
				count += text.replace(words, with);
			}
		}
		if pages.is_empty() {
			for layout in &mut self.layouts {
				count += layout.words.replace(words, with);
			}
		}
		// left out for none
		match count {
			0 => Ok(json!({ "replaceAllText": {} })),
			count => {
				Ok(json!({ "replaceAllText": { "occurrencesChanged": count } }))
			}
		}
	}
}

/// What a `fields` mask keeps of `shape`
/// (<https://developers.google.com/workspace/slides/api/guides/performance>).
fn masked(shape: &Json, mask: &str) -> Json {
	if let Some(items) = shape.as_array() {
		return items.iter().map(|item| masked(item, mask)).collect();
	}
	let mut kept = json!({});
	let mut depth = 0;
	let fields = mask.split(|letter| {
		match letter {
			'(' => depth += 1,
			')' => depth -= 1,
			_ => {}
		}
		letter == ',' && depth == 0
	});
	for field in fields {
		let (name, within) = match field.split_once('(') {
			Some((name, within)) => {
				(name, Some(within.strip_suffix(')').unwrap()))
			}
			None => (field, None),
		};
		assert!(
			!name.is_empty() && name.chars().all(char::is_alphanumeric),
			"`{name}` is no field"
		);
		if let Some(held) = shape.get(name) {
			kept[name] = match within {
				Some(within) => masked(held, within),
				None => held.clone(),
			};
		}
	}
	kept
}

impl GoogleSlidesMock {
	const ADDRESS: &'static str = "ann@example.com";
	const DECK: &'static str = "1DeckOfThePottery";
	const TEMPLATE: &'static str = "1TemplateOfThePottery";
	const CUPS: &'static str = "1CupsOfThePottery";
	/// Of two themes, a slide of each.
	const THEMED: &'static str = "1ThemedOfThePottery";
	const VIEWED: &'static str = "1ViewedOfThePottery";
	/// Where a picture of a slide is kept.
	const PICTURES: &'static str = "pictures.example.com";

	fn new() -> Self {
		let template = MockDeck::new(Self::TEMPLATE, "Offer, Ann's")
			.with_words(&[
				("For {{name}}", "Cups: {{count}}\nThanks, {{name}}"),
				("{{when}}", "Thanks"),
			]);
		let cups = (0..100)
			.map(|index| format!("cup {index}."))
			.collect::<Vec<_>>()
			.join("\n");
		let mut themed = MockDeck::new(Self::THEMED, "Two themes")
			.with_words(&[("Plain", "one"), ("Dark", "two")]);
		themed.layouts.extend([
			// of the usual name, and not of its places
			MockLayout::new("dark", "TITLE_AND_BODY", "Columns", &[
				"TITLE", "BODY", "BODY",
			]),
			MockLayout::new("dark", "CUSTOM_1", "Words", &["BODY", "TITLE"]),
			MockLayout::new("dark", "CUSTOM_2", "Quote", &["BODY"]),
		]);
		themed.slides[1].master = "dark".into();
		themed.slides[1].layout = "dark-custom_1".into();
		let mut decks = vec![
			Self::deck(),
			template,
			MockDeck::new(Self::CUPS, "Cups").with_words(&[("Cups", &cups)]),
			themed,
			MockDeck {
				is_viewed: true,
				..MockDeck::new(Self::VIEWED, "Seen")
			},
		];
		decks.extend((0..3).map(|index| {
			MockDeck::new(&format!("1More{index}"), &format!("Kiln {index}"))
		}));
		decks.push(MockDeck {
			is_trashed: true,
			..MockDeck::new("1Trashed", "Kiln gone")
		});
		decks.push(MockDeck {
			is_deck: false,
			..MockDeck::new("1Picture", "Kiln.png")
		});
		Self(Arc::new(Mutex::new(Shelf { decks, ..default() })))
	}

	/// One of every kind of thing that is read.
	fn deck() -> MockDeck {
		let mut deck = MockDeck::new(Self::DECK, "Spring firing")
			.with_words(&[("What we\u{b}made", ""), ("", "")]);
		*deck.slides[0].elements[1].texts_mut()[0] = Self::words();
		// an empty title is none, and one after another is words
		let title = |id: &str, text: &str| {
			MockElement::place(id, "TITLE", MockText::new(text))
		};
		deck.slides[0].elements.insert(0, title("blank", ""));
		deck.slides[0].elements.push(title("again", "Again"));
		deck.slides[0].notes = Some(MockText::new("Begin *here*\nand smile"));
		deck.slides[1].elements = Self::things();
		deck.slides[1].is_skipped = true;
		deck.slides[1].notes = None;
		deck
	}

	/// Every mark, a list within a list, code with a line of none in it, and
	/// the slide's number.
	fn words() -> MockText {
		let none = json!({});
		let mono =
			json!({ "weightedFontFamily": { "fontFamily": "Courier New" } });
		let mut text = MockText::of(&[
			("Dear ", none.clone()),
			("all\u{b}of you", json!({ "bold": true })),
			(", see ", none.clone()),
			(
				"the kiln",
				json!({ "link": { "url": "https://example.com/kiln" } }),
			),
			(" and ", none.clone()),
			(
				"the next",
				json!({ "link": { "relativeLink": "NEXT_SLIDE" } }),
			),
			("- 2*3*4\n\n  \n", none.clone()),
			("Wedge\n\tby hand\nThrow\nClay\n\tred\n", none.clone()),
			("cone = 6", mono.clone()),
			// a newline need not be of the font of the line it ends
			("\n", none.clone()),
			("\nfire(cone)", mono),
			("\nSlide ", none.clone()),
		]);
		text.units.insert(text.end(), Unit {
			kind: UnitKind::Auto,
			style: none,
		});
		let find = |text: &MockText, words: &str| {
			let units = text.plain().encode_utf16().collect::<Vec<_>>();
			let words = words.encode_utf16().collect::<Vec<_>>();
			units
				.windows(words.len())
				.position(|held| held == words)
				.unwrap()
		};
		let (wedge, clay, red) = (
			find(&text, "Wedge"),
			find(&text, "Clay"),
			find(&text, "red"),
		);
		for (range, preset) in [
			(clay..red + 1, "BULLET_DISC_CIRCLE_SQUARE"),
			(wedge..clay, "NUMBERED_DIGIT_ALPHA_ROMAN"),
		] {
			text.bullet(range, preset).ok().unwrap();
		}
		text
	}

	/// All that is no text of a shape alone.
	fn things() -> Vec<MockElement> {
		let other = |id: &str, shape: Json| {
			MockElement::new(id, MockKind::Other(shape))
		};
		let boxed = |id: &str, text: &str| {
			MockElement::new(id, MockKind::Shape(None, MockText::new(text)))
		};
		let mut steps = MockCell::new("wedge\nfire");
		let end = steps.text.end();
		steps
			.text
			.bullet(0..end, "NUMBERED_DIGIT_ALPHA_ROMAN")
			.ok()
			.unwrap();
		vec![
			MockElement {
				title: "The kiln",
				description: "at dawn",
				..other("image", json!({ "image": {} }))
			},
			other("video", json!({ "video": {} })),
			MockElement {
				title: "Cups [sold]",
				..other("chart", json!({ "sheetsChart": {} }))
			},
			other("line", json!({ "line": {} })),
			other("art", json!({ "wordArt": { "renderedText": "# Sale" } })),
			MockElement::new(
				"group",
				MockKind::Group(vec![
					boxed("boxed-1", "In a group"),
					boxed("boxed-2", "- and again"),
				]),
			),
			boxed("rule", "---\u{b}- not a list"),
			MockElement::new(
				"table",
				MockKind::Table(vec![
					vec![
						Some(MockCell::new("Cup")),
						Some(MockCell::new("Price").spanning(1, 2)),
						None,
					],
					vec![
						Some(MockCell::new("Blue\n\nlarge").spanning(2, 1)),
						Some(MockCell::new("$20")),
						Some(MockCell::new("now")),
					],
					vec![None, Some(MockCell::new("$30")), Some(steps)],
				]),
			),
			MockElement::place("number", "SLIDE_NUMBER", MockText::new("2")),
		]
	}

	/// A picture of this width.
	fn png(width: &str) -> Vec<u8> { format!("\u{89}PNG {width}").into_bytes() }

	fn shelf(&self) -> std::sync::MutexGuard<'_, Shelf> {
		self.0.lock().unwrap()
	}

	fn find(&self, id: &str) -> MockDeck {
		self.shelf()
			.decks
			.iter()
			.find(|deck| deck.id == id)
			.cloned()
			.unwrap()
	}

	/// How many are of a title.
	fn titled(&self, title: &str) -> usize {
		self.shelf()
			.decks
			.iter()
			.filter(|deck| deck.title == title)
			.count()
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
				.map_err(|err| GoogleRefusal::invalid(err.to_string()))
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
			(["v1", "presentations"], true) => self.shelf().create(&body()?),
			(["v1", "presentations", id], false) => {
				known(&["fields"]);
				let shape = self.shelf().find(id)?.shape();
				Ok(masked(&shape, &param("fields").unwrap()))
			}
			(["v1", "presentations", id], true) => {
				let Some(id) = id.strip_suffix(":batchUpdate") else {
					return Err(GoogleRefusal::not_found());
				};
				self.shelf().write(id, &body()?)
			}
			(
				["v1", "presentations", id, "pages", slide, "thumbnail"],
				false,
			) => {
				known(&[
					"thumbnailProperties.mimeType",
					"thumbnailProperties.thumbnailSize",
				]);
				let size = param("thumbnailProperties.thumbnailSize");
				self.shelf().thumbnail(id, slide, size.as_deref())
			}
			(["drive", "v3", "files"], false) => {
				let files = self
					.shelf()
					.decks
					.iter()
					.map(|deck| MockDriveFile {
						id: deck.id.clone(),
						title: deck.title.clone(),
						is_editor: deck.is_deck,
						is_trashed: deck.is_trashed,
					})
					.collect::<Vec<_>>();
				MockDriveFile::list(&files, "presentation", param)
			}
			(["drive", "v3", "files", id, "copy"], true) => {
				known(&["supportsAllDrives", "copyComments", "fields"]);
				assert_eq!(param("copyComments").as_deref(), Some("false"));
				self.shelf().copy(id, &body()?)
			}
			_ => Err(GoogleRefusal::not_found()),
		}
	}
}

impl Shelf {
	fn find(&mut self, id: &str) -> Answered<&mut MockDeck> {
		self.decks
			.iter_mut()
			.find(|deck| deck.id == id && deck.is_deck)
			.ok_or_else(GoogleRefusal::not_found)
	}

	/// "Creates a blank presentation using the title given in the request."
	fn create(&mut self, asked: &Json) -> Answered {
		require_known(asked, &["title"])?;
		self.made += 1;
		let title = asked["title"].as_str().unwrap();
		let deck = MockDeck::new(&format!("1Made{}", self.made), title);
		let shape = deck.shape();
		self.decks.push(deck);
		Ok(shape)
	}

	fn copy(&mut self, id: &str, asked: &Json) -> Answered {
		require_known(asked, &["name"])?;
		let copied = self
			.decks
			.iter()
			.find(|deck| deck.id == id)
			.cloned()
			.ok_or_else(GoogleRefusal::not_found)?;
		self.made += 1;
		let copy = MockDeck {
			id: format!("1Made{}", self.made),
			title: asked["name"].as_str().unwrap().into(),
			is_viewed: false,
			revision: 0,
			..copied
		};
		let answer = json!({ "id": copy.id, "name": copy.title });
		self.decks.push(copy);
		Ok(answer)
	}

	/// <https://developers.google.com/workspace/slides/api/reference/rest/v1/presentations.pages/getThumbnail>
	fn thumbnail(
		&mut self,
		id: &str,
		slide: &str,
		size: Option<&str>,
	) -> Answered {
		let deck = self.find(id)?;
		if !deck.slides.iter().any(|held| held.id == slide) {
			return Err(GoogleRefusal::not_found());
		}
		let width = match size {
			Some("SMALL") => 200,
			Some("MEDIUM") => 800,
			Some("LARGE") => 1600,
			_ => return Err(GoogleRefusal::invalid("no size")),
		};
		let host = GoogleSlidesMock::PICTURES;
		Ok(json!({
			"width": width,
			"height": width * 9 / 16,
			"contentUrl":
				format!("https://{host}/{id}/{slide}?signed=ann&width={width}"),
		}))
	}

	/// <https://developers.google.com/workspace/slides/api/reference/rest/v1/presentations/batchUpdate>
	fn write(&mut self, id: &str, asked: &Json) -> Answered {
		require_known(asked, &["requests", "writeControl"])?;
		let control = &asked["writeControl"];
		require_known(control, &["requiredRevisionId"])?;
		let meanwhile = self.meanwhile.take();
		let replaces_none = self.replaces_none;
		let refuses = self.refuses;
		self.writes += 1;
		let deck = self.find(id)?;
		if let Some(title) = meanwhile {
			let mut slide =
				MockSlide::new("meanwhile", &deck.layouts[0], &default());
			slide.elements[0].texts_mut()[0].insert(0, title)?;
			deck.slides.insert(0, slide);
			deck.revision += 1;
		}
		// 1. who may, and at which revision
		if deck.is_viewed {
			return Err(GoogleRefusal::forbidden());
		}
		let requests = asked["requests"]
			.as_array()
			.filter(|requests| !requests.is_empty())
			.ok_or_else(|| {
				GoogleRefusal::invalid("Must specify at least one request.")
			})?;
		if let Some(required) = control["requiredRevisionId"].as_str()
			&& required != deck.revision()
		{
			return Err(GoogleRefusal::invalid(
				"The required revision ID does not match the latest revision.",
			));
		}
		// 2. in order, all of them or none
		let mut changed = deck.clone();
		let replies = requests
			.iter()
			.map(|request| {
				let request = request.as_object().unwrap();
				assert_eq!(request.len(), 1);
				let (name, asked) = request.iter().next().unwrap();
				if refuses == Some(name.as_str()) {
					return Err(GoogleRefusal::invalid(format!(
						"Invalid requests[0].{name}"
					)));
				}
				if replaces_none && name == "replaceAllText" {
					return Ok(json!({ "replaceAllText": {} }));
				}
				changed.apply(name, asked)
			})
			.collect::<Answered<Vec<_>>>()?;
		changed.revision += 1;
		*deck = changed;
		Ok(json!({
			"presentationId": deck.id,
			"replies": replies,
			"writeControl": { "requiredRevisionId": deck.revision() },
		}))
	}
}

impl VendorMock for GoogleSlidesMock {
	fn install(&self, app: &mut App) { app.add_plugins(GooglePlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let sent = parts.headers.first_raw("authorization");
			if parts.url().host() == Some(Self::PICTURES) {
				assert!(sent.is_none(), "the token went to another host");
				assert_eq!(parts.get_param("signed"), Some("ann"));
				let width = parts.get_param("width").unwrap();
				return Response::ok()
					.with_body(Self::png(width))
					.with_header("content-type", "image/png")
					.xok();
			}
			let is_known = sent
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

	/// By <https://developers.google.com/workspace/slides/api/limits>.
	fn refuse(
		&self,
		_request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		GoogleRefusal::respond_as(refusal)
	}

	/// It has no feed.
	fn happen(&self, _event: MockEvent) {}
}

/// Run `test` with the presentations of an account, every verb of theirs
/// there.
async fn with_scene<Fut>(
	mock: &GoogleSlidesMock,
	test: impl 'static + Send + FnOnce(MockScene) -> Fut,
) where
	Fut: 'static + Send + Future<Output = Result>,
{
	let scene = r#"
		<Router>
			<GoogleAccount bx:ref="office" name="office"
				client_id="1234.apps.googleusercontent.com"
				client_secret="OFFICE_GOOGLE_CLIENT" secret="OFFICE_GOOGLE"/>
			<GoogleSlides account=$entity:office verbs=[
				"google_slides", "google_slides/create", "google_slides/copy",
				"google_slides/add", "google_slides/replace",
				"google_slides/notes"
			]/>
		</Router>
	"#;
	MockTransport::new(mock.clone())
		.with_secret("OFFICE_GOOGLE_CLIENT", "client-secret")
		.run(scene, test)
		.await
		.unwrap();
}

fn id(id: &str) -> GoogleSlidesId { GoogleSlidesId::parse(id).unwrap() }

/// Every read by every fault, and each act once for each token whichever of
/// its replies is lost. Slides added are told by the ids they were given, so
/// they, and notes, are never of an unknown outcome.
#[beet::test(timeout_ms = 60_000)]
async fn conforms() {
	let mock = GoogleSlidesMock::new();
	let slides = mock.clone();
	with_scene(&mock, async move |scene| {
		let checks = ContractChecks::new(&scene.mock);
		let api = scene.own::<GoogleSlidesApi>().await?;
		let receipts = CallReceipts::new(
			TableStore::new(InMemoryTableStore::new()),
			GoogleSlides::ID,
			"office",
		);

		// 1. what is read
		let list = |page| -> Reply<Paged<GoogleSlidesEntry>> {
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
				"Spring firing",
				"Offer, Ann's",
				"Cups",
				"Two themes",
				"Seen",
				"Kiln 0",
				"Kiln 1",
				"Kiln 2",
			]);
		checks.read("list", || list(None)).await?;
		checks
			.read("read", || {
				let api = api.clone();
				Box::pin(
					async move { api.read(&id(GoogleSlidesMock::DECK)).await },
				)
			})
			.await?;

		// 2. what is made
		let drafts = |act: usize| {
			vec![
				SlideDraft {
					title: format!("Batch {act}"),
					notes: format!("Say {act}"),
					..default()
				},
				SlideDraft {
					title: "More".into(),
					..default()
				},
			]
		};
		let (api, receipts, slides) = (&api, &receipts, &slides);
		let count = |count: usize| -> Reply<usize> {
			Box::pin(async move { count.xok() })
		};
		checks
			.act(
				"create",
				false,
				|act, token| {
					let title = format!("Made {act}");
					api.create_once(receipts, title, drafts(act), token)
				},
				|act| count(slides.titled(&format!("Made {act}"))),
			)
			.await?;
		checks
			.act(
				"copy",
				false,
				|act, token| {
					api.copy_once(
						receipts,
						id(GoogleSlidesMock::TEMPLATE),
						format!("Copied {act}").into(),
						token,
					)
				},
				|act| count(slides.titled(&format!("Copied {act}"))),
			)
			.await?;

		// 3. what is written, slides with their notes
		checks
			.act(
				"add",
				true,
				|act, token| {
					api.add_once(
						receipts,
						id(GoogleSlidesMock::TEMPLATE),
						default(),
						drafts(act),
						token,
					)
				},
				|act| {
					let deck = slides.find(GoogleSlidesMock::TEMPLATE);
					let is_so = |slide: &&MockSlide| {
						slide.words() == [format!("Batch {act}")]
							&& slide.notes() == format!("Say {act}")
					};
					count(deck.slides.iter().filter(is_so).count())
				},
			)
			.await?;
		checks
			.act(
				"notes",
				true,
				|act, token| {
					api.notes_once(
						receipts,
						id(GoogleSlidesMock::TEMPLATE),
						"slide-1".into(),
						format!("Note {act}"),
						None,
						token,
					)
				},
				|act| {
					let deck = slides.find(GoogleSlidesMock::TEMPLATE);
					let notes = deck.slide("slide-1").notes();
					count(usize::from(notes == format!("Note {act}")))
				},
			)
			.await?;
		checks
			.act(
				"replace",
				false,
				|act, token| {
					api.replace_once(
						receipts,
						id(GoogleSlidesMock::CUPS),
						GoogleSlidesReplaceInput {
							replacements: vec![GoogleReplacement {
								find: format!("cup {act}."),
								with: format!("(put {act}.)"),
								every: false,
							}],
							slide: None,
							revision: None,
							token: None,
						},
						token,
					)
				},
				|act| {
					let deck = slides.find(GoogleSlidesMock::CUPS);
					let words = deck.slide("slide-1").words().concat();
					count(words.matches(&format!("(put {act}.)")).count())
				},
			)
			.await?;
		OK
	})
	.await;
}

/// The first slide of [`GoogleSlidesMock::DECK`] as it reads.
const FIRST_READ: &str = concat!(
	"Dear **all**  \n",
	r#"**of you**, see [the kiln](https://example.com/kiln) and the next- 2\*3\*4

1. Wedge
   1. by hand
2. Throw

- Clay
  - red

```
cone = 6

fire(cone)
```

Slide 7

Again"#
);

/// The second.
const SECOND_READ: &str = r#"[picture: The kiln at dawn]

[video]

[chart: Cups [sold]]

\# Sale

In a group

\- and again

\---  
\- not a list

| Cup | Price |  |
|---|---|---|
| Blue<br>large | $20 | now |
|  | $30 | 1. wedge<br>2. fire |"#;

/// Everything there is on a slide, as Markdown, and nothing in it taken for a
/// mark that is none.
#[beet::test]
async fn reads_a_deck() {
	with_scene(&GoogleSlidesMock::new(), async move |scene| {
		let path = format!("google_slides/read/{}", GoogleSlidesMock::DECK);
		let deck = ask(&scene, Request::get(&path)).await?;
		deck["title"].xpect_eq(json!("Spring firing"));
		deck["revision"].xpect_eq(json!("rev-1DeckOfThePottery-0"));
		deck["url"].xpect_eq(json!(
			"https://docs.google.com/presentation/d/1DeckOfThePottery/edit"
		));
		deck["layouts"][3].xpect_eq(json!("Title and body"));
		let slides = deck["slides"].as_array().unwrap();
		slides.len().xpect_eq(2);
		slides[0]["text"].as_str().unwrap().xpect_eq(FIRST_READ);
		slides[1]["text"].as_str().unwrap().xpect_eq(SECOND_READ);
		// all else of each
		let rest = |index: usize| {
			let mut slide = slides[index].clone();
			slide.as_object_mut().unwrap().remove("text");
			slide
		};
		rest(0).xpect_eq(json!({
			"id": "slide-1", "number": 1, "layout": "Title and body",
			"title": "What we made", "notes": "Begin *here*\nand smile",
			"is_skipped": false,
		}));
		rest(1).xpect_eq(json!({
			"id": "slide-2", "number": 2, "layout": "Title and body",
			"title": null, "notes": "", "is_skipped": true,
		}));
		// one alone is as it is among the rest
		ask(&scene, Request::get(&path).with_param("slide", "slide-2")).await?
			["slides"]
			.xpect_eq(json!([slides[1]]));
		refusal(&scene, Request::get(&path).with_param("slide", "slide-9"))
			.await
			.xpect_contains("has no slide `slide-9`");
		OK
	})
	.await;
}

/// A picture is read where Google keeps it, without the account's token, and
/// its address is told to nobody.
#[beet::test]
async fn pictures_a_slide() {
	with_scene(&GoogleSlidesMock::new(), async move |scene| {
		let router = scene
			.world()
			.with_state::<Query<Entity, With<Router>>, _>(|routers| {
				routers.iter().next()
			})
			.await
			.unwrap();
		let path =
			format!("google_slides/picture/{}/slide-1", GoogleSlidesMock::DECK);
		for (size, width) in [
			(None, "800"),
			(Some("small"), "200"),
			(Some("large"), "1600"),
		] {
			let mut request = Request::get(&path);
			if let Some(size) = size {
				request = request.with_param("size", size);
			}
			let response = scene
				.world()
				.entity(router)
				.exchange(request)
				.await
				.into_result()
				.await?;
			response
				.parts
				.headers
				.first_raw("content-type")
				.unwrap()
				.xpect_eq("image/png");
			response
				.body
				.into_bytes()
				.await?
				.to_vec()
				.xpect_eq(GoogleSlidesMock::png(width));
		}
		refusal(&scene, Request::get(&path).with_param("size", "huge"))
			.await
			.xpect_contains("`huge` is no size");
		let missing =
			format!("google_slides/picture/{}/none", GoogleSlidesMock::DECK);
		refusal(&scene, Request::get(missing))
			.await
			.xpect_contains("not found");
		OK
	})
	.await;
}

/// Of every kind of thing that is written, each index of it moved by those
/// before.
const WRITTEN: &str = r#"**Prices** 🌱

Dear **all of *you***, see [the kiln](https://example.com/kiln) and `fire()`.

- Wedge
  - by hand 🌱
    - slowly
- Throw ~~fast~~

1. Fire
2. Glaze

```
cone = 6

fire(cone)
```

Thanks, x^2^"#;

const TABLE: &str = r#"| Cup | Price |
|---|---|
| Blue 🌱 **large** | $20 |
|  | $30 |"#;

/// What is written reads back as it was given, in the order it was, and the
/// slide a presentation begins with is gone.
#[beet::test]
async fn writes_what_it_reads() {
	let mock = GoogleSlidesMock::new();
	let slides = mock.clone();
	with_scene(&mock, async move |scene| {
		let column = |read: &Json, name: &str| {
			read["slides"]
				.as_array()
				.unwrap()
				.iter()
				.map(|slide| slide[name].clone())
				.collect::<Json>()
		};
		// 1. a new one, the first slide of the title its frontmatter has
		let first = format!("---\ntitle: One 🌱\n---\n\n{WRITTEN}");
		let made = ask(
			&scene,
			post(
				"google_slides/create",
				json!({ "title": " Spring\n firing ", "slides": [
					{ "document": first },
					{ "title": "Two", "document": TABLE, "notes": "Not *so*\nfast" },
					{ "title": "Three" },
				]}),
			),
		)
		.await?;
		made["title"].xpect_eq(json!("Spring firing"));
		let deck = made["id"].as_str().unwrap().to_string();
		let path = format!("google_slides/read/{deck}");
		let read = ask(&scene, Request::get(&path)).await?;
		read["revision"].xpect_eq(made["revision"].clone());
		column(&read, "id").xpect_eq(made["slides"].clone());
		column(&read, "title").xpect_eq(json!(["One 🌱", "Two", "Three"]));
		column(&read, "text").xpect_eq(json!([WRITTEN, TABLE, ""]));
		column(&read, "notes").xpect_eq(json!(["", "Not *so*\nfast", ""]));
		// each of the usual layout, not the first that would do
		column(&read, "layout").xpect_eq(json!([
			"Title and body",
			"Title only",
			"Title only"
		]));
		// no tab is left of what set a level
		slides.find(&deck).slides[0]
			.words()
			.concat()
			.xnot()
			.xpect_contains("\t");

		// 2. more, after the first
		let added = ask(
			&scene,
			post(
				&format!("google_slides/add/{deck}"),
				json!({ "after": made["slides"][0], "slides": [
					{ "title": "Aside", "document": "Under", "layout": "title SLIDE" },
					{ "layout": "Blank" },
				]}),
			),
		)
		.await?;
		let read = ask(&scene, Request::get(&path)).await?;
		column(&read, "id").xpect_eq(json!([
			made["slides"][0],
			added["slides"][0],
			added["slides"][1],
			made["slides"][1],
			made["slides"][2],
		]));
		read["slides"][1]["title"].xpect_eq(json!("Aside"));
		read["slides"][1]["text"].xpect_eq(json!("Under"));
		read["slides"][1]["layout"].xpect_eq(json!("Title slide"));
		read["slides"][2]["layout"].xpect_eq(json!("Blank"));

		// 3. one of no slides given is as Google makes it
		let blank = ask(
			&scene,
			post("google_slides/create", json!({ "title": "Blank" })),
		)
		.await?;
		let blank = slides.find(blank["id"].as_str().unwrap());
		blank.slides[0].id.as_str().xpect_eq("first");
		OK
	})
	.await;
}

/// What a slide has no word for is written as the nearest there is.
#[beet::test]
async fn writes_what_slides_have_no_word_for() {
	with_scene(&GoogleSlidesMock::new(), async move |scene| {
		let document = "## Early\n\n> Come *early*\n\n- [ ] sweep\n- [x] \
			fire\n\n[below](#below) and  \nover\u{e000}";
		let made = ask(
			&scene,
			post(
				"google_slides/create",
				json!({ "title": "Odds", "slides": [
					{ "title": "Odds\u{e000}", "document": document },
				]}),
			),
		)
		.await?;
		let id = made["id"].as_str().unwrap();
		let read =
			ask(&scene, Request::get(format!("google_slides/read/{id}")))
				.await?;
		read["slides"][0]["title"].xpect_eq(json!("Odds"));
		read["slides"][0]["text"].as_str().unwrap().xpect_eq(
			"**Early**\n\n*Come early*\n\n- ☐ sweep\n- ☑ fire\n\nbelow and  \
			 \nover",
		);
		OK
	})
	.await;
}

/// A list or code that a text ends in reaches to the newline that ends it, and
/// no request names that.
#[beet::test]
async fn writes_to_the_end() {
	with_scene(&GoogleSlidesMock::new(), async move |scene| {
		let code = "```\na\n```";
		let made = ask(
			&scene,
			post(
				"google_slides/create",
				json!({ "title": "Ends", "slides": [
					{ "title": "List", "document": "- a\n  - b" },
					{ "title": "Code", "document": code },
					{ "title": "Blank", "document": "```\na\n\n```" },
				]}),
			),
		)
		.await?;
		let id = made["id"].as_str().unwrap();
		let read =
			ask(&scene, Request::get(format!("google_slides/read/{id}")))
				.await?;
		for (index, text) in ["- a\n  - b", code, code].iter().enumerate() {
			read["slides"][index]["text"]
				.as_str()
				.unwrap()
				.xpect_eq(*text);
		}
		OK
	})
	.await;
}

/// A layout is looked for in the theme of the slide before, by the places it
/// has where none of the usual name is there.
#[beet::test]
async fn follows_the_theme() {
	let mock = GoogleSlidesMock::new();
	let slides = mock.clone();
	with_scene(&mock, async move |scene| {
		let path = format!("google_slides/add/{}", GoogleSlidesMock::THEMED);
		let words = json!([{ "title": "New", "document": "words" }]);
		// 1. the last slide is dark, and so is what follows it
		let last = ask(&scene, post(&path, json!({ "slides": words }))).await?;
		let first = ask(
			&scene,
			post(&path, json!({ "slides": words, "after": "slide-1" })),
		)
		.await?;
		let deck = slides.find(GoogleSlidesMock::THEMED);
		for (made, layout) in
			[(last, "dark-custom_1"), (first, "master-title_and_body")]
		{
			let slide = deck.slide(made["slides"][0].as_str().unwrap());
			slide.layout.as_str().xpect_eq(layout);
			// each in its own place, whichever is first
			for element in &slide.elements {
				let MockKind::Shape(Some(place), text) = &element.kind else {
					unreachable!("each is a place");
				};
				let words = match place.as_str() {
					"TITLE" => "New\n",
					_ => "words\n",
				};
				text.plain().as_str().xpect_eq(words);
			}
		}
		// 2. it has none for a title alone, and none of the other's
		for (slide, says) in [
			(
				json!({ "title": "New" }),
				"no layout of a title alone: name one of `Columns`, `Words`, \
				 `Quote`",
			),
			(
				json!({ "title": "New", "layout": "Blank" }),
				"no layout `Blank`, and has `Columns`, `Words`, `Quote`",
			),
			(
				json!({ "title": "New", "layout": "Quote" }),
				"`Quote` has no place for a title",
			),
		] {
			refusal(&scene, post(&path, json!({ "slides": [slide] })))
				.await
				.xpect_contains(says);
		}
		let blank = post(
			&format!("google_slides/add/{}", GoogleSlidesMock::DECK),
			json!({ "slides": [{ "document": "words", "layout": "Blank" }] }),
		);
		refusal(&scene, blank)
			.await
			.xpect_contains("`Blank` has no place for words");
		OK
	})
	.await;
}

/// Refused before anything is made.
#[beet::test]
async fn refuses_a_slide() {
	let mock = GoogleSlidesMock::new();
	let slides = mock.clone();
	with_scene(&mock, async move |scene| {
		let count = slides.shelf().decks.len();
		let table = "| a |\n|---|\n| b |";
		for (slide, says) in [
			(json!({}), "it is empty"),
			(json!({ "notes": "only" }), "it is empty"),
			(
				json!({ "document": format!("words\n\n{table}") }),
				"words or one table",
			),
			(
				json!({ "document": format!("{table}\n\n- c\n\n{table}") }),
				"words or one table",
			),
			(
				json!({ "document": "one\n\n---\n\ntwo" }),
				"no line across it",
			),
			(
				json!({ "document": "![kiln](https://example.com/kiln.png)" }),
				"picture",
			),
		] {
			let body = json!({ "title": "Deck", "slides": [
				{ "title": "Well" }, slide,
			]});
			let said =
				refusal(&scene, post("google_slides/create", body)).await;
			said.as_str().xpect_contains("slide 2 of these");
			said.as_str().xpect_contains(says);
		}
		refusal(
			&scene,
			post("google_slides/create", json!({ "title": " " })),
		)
		.await
		.xpect_contains("no title");
		let add = format!("google_slides/add/{}", GoogleSlidesMock::DECK);
		refusal(&scene, post(&add, json!({ "slides": [] })))
			.await
			.xpect_contains("nothing to add");
		let nowhere =
			json!({ "slides": [{ "title": "One" }], "after": "slide-9" });
		refusal(&scene, post(&add, nowhere))
			.await
			.xpect_contains("has no slide `slide-9`");
		// nor is a file copied that is none
		let picture = Request::get("google_slides/copy/1Picture")
			.with_method(HttpMethod::Post)
			.with_param("title", "Mine");
		refusal(&scene, picture).await.xpect_contains("not found");
		let shelf = slides.shelf();
		shelf.decks.len().xpect_eq(count);
		shelf.writes.xpect_eq(0);
		OK
	})
	.await;
}

/// On every slide and none of its layouts, in the format the words had.
#[beet::test]
async fn fills_a_template() {
	let mock = GoogleSlidesMock::new();
	let slides = mock.clone();
	with_scene(&mock, async move |scene| {
		let template = GoogleSlidesMock::TEMPLATE;
		let copy = ask(
			&scene,
			Request::get(format!("google_slides/copy/{template}"))
				.with_method(HttpMethod::Post)
				.with_param("title", "Offer to Robin"),
		)
		.await?;
		copy["title"].xpect_eq(json!("Offer to Robin"));
		let deck = copy["id"].as_str().unwrap().to_string();
		let path = format!("google_slides/replace/{deck}");
		let answer = ask(
			&scene,
			post(
				&path,
				json!({ "replacements": [
					{ "find": "{{name}}", "with": "Robin", "every": true },
					{ "find": "{{count}}", "with": "12 🌱" },
				]}),
			),
		)
		.await?;
		answer["replaced"].xpect_eq(json!([2, 1]));
		let held = slides.find(&deck);
		held.slide("slide-1").words().xpect_eq(vec![
			"For Robin".to_string(),
			"Cups: 12 🌱\nThanks, Robin".into(),
		]);
		held.layouts[0]
			.words
			.plain()
			.as_str()
			.xpect_eq("For {{name}}\n");
		held.revision()
			.as_str()
			.xpect_eq(answer["revision"].as_str().unwrap());
		// words of two slides are in one place on either
		let one = json!({ "slide": "slide-2", "replacements": [
			{ "find": "Thanks", "with": "Cheers" },
		]});
		ask(&scene, post(&path, one)).await?["replaced"].xpect_eq(json!([1]));
		let held = slides.find(&deck);
		held.slide("slide-1").words()[1]
			.as_str()
			.xpect_contains("Thanks");
		held.slide("slide-2").words()[1].as_str().xpect_eq("Cheers");
		// the template is as it was
		slides.find(template).revision.xpect_eq(0);
		OK
	})
	.await;
}

/// Words that are nowhere, or in more places than meant, change nothing, and a
/// word in a group or a table is somewhere.
#[beet::test]
async fn refuses_a_replacement() {
	let mock = GoogleSlidesMock::new();
	let slides = mock.clone();
	with_scene(&mock, async move |scene| {
		let one = |find: &str, with: &str| {
			json!({ "replacements": [{ "find": find, "with": with }] })
		};
		let path =
			format!("google_slides/replace/{}", GoogleSlidesMock::TEMPLATE);
		let mut on_second = one("{{name}}", "Robin");
		on_second["slide"] = "slide-2".into();
		for (body, says) in [
			(json!({ "replacements": [] }), "nothing to replace"),
			(
				json!({ "replacements": [
					{ "find": "{{when}}", "with": "Monday" },
					{ "find": "{{nme}}", "with": "Robin" },
				]}),
				"`{{nme}}` is nowhere in the presentation's slides",
			),
			(one("{{name}}", "Robin"), "in 2 places"),
			(on_second, "nowhere in the slide"),
			(
				json!({ "replacements": [
					{ "find": "Cups: {{", "with": "Bowls " },
					{ "find": "{{count}}", "with": "2" },
				]}),
				"`{{count}}` changes where it is",
			),
			// across the end of a paragraph
			(one("{{count}}\nThanks", ""), "no passage"),
		] {
			refusal(&scene, post(&path, body))
				.await
				.xpect_contains(says);
		}
		slides.shelf().writes.xpect_eq(0);
		// across what stands for something else, which holds no words
		let path = format!("google_slides/replace/{}", GoogleSlidesMock::DECK);
		refusal(&scene, post(&path, one("Slide 7", "")))
			.await
			.xpect_contains("nowhere");
		let both = json!({ "replacements": [
			{ "find": "In a group", "with": "Together" },
			{ "find": "$20", "with": "$30" },
		]});
		ask(&scene, post(&path, both)).await?["replaced"]
			.xpect_eq(json!([1, 1]));
		// where Google counts none it is no success
		slides.shelf().replaces_none = true;
		refusal(&scene, post(&path, one("Together", "Apart")))
			.await
			.xpect_contains("replaced nothing for `Together`");
		OK
	})
	.await;
}

/// Notes are written over whole, plain, and where a slide has no shape for
/// them.
#[beet::test]
async fn writes_notes() {
	let mock = GoogleSlidesMock::new();
	let slides = mock.clone();
	with_scene(&mock, async move |scene| {
		let deck = GoogleSlidesMock::DECK;
		let write = |slide: &str, notes: &str| {
			post(
				&format!("google_slides/notes/{deck}/{slide}"),
				json!({ "notes": notes }),
			)
		};
		for (slide, notes, held) in [
			(
				"slide-1",
				"Smile *more*\r\nthan before",
				"Smile *more*\nthan before",
			),
			("slide-1", "", ""),
			("slide-1", "Again", "Again"),
			("slide-2", "Made", "Made"),
			("slide-2", "Made again", "Made again"),
			("slide-2", "", ""),
		] {
			let written = ask(&scene, write(slide, notes)).await?;
			written["slides"].xpect_eq(json!([slide]));
			slides
				.find(deck)
				.slide(slide)
				.notes()
				.as_str()
				.xpect_eq(held);
		}
		// nothing is asked for where there is nothing to take out
		let writes = slides.shelf().writes;
		ask(&scene, write("slide-2", " \u{e000}\r\n")).await?;
		slides.shelf().writes.xpect_eq(writes);
		// and the revision told is the one it is at, whichever is named
		let past = post(
			&format!("google_slides/notes/{deck}/slide-2"),
			json!({ "notes": "", "revision": "rev-past" }),
		);
		ask(&scene, past).await?["revision"]
			.xpect_eq(json!(slides.find(deck).revision()));
		refusal(&scene, write("slide-9", "No"))
			.await
			.xpect_contains("has no slide `slide-9`");
		OK
	})
	.await;
}

/// A write goes by the presentation as it is, unless whoever asks holds it to
/// one they read.
#[beet::test]
async fn follows_a_presentation_that_moves() {
	let mock = GoogleSlidesMock::new();
	let slides = mock.clone();
	with_scene(&mock, async move |scene| {
		let deck = GoogleSlidesMock::TEMPLATE;
		let path = format!("google_slides/add/{deck}");
		let revision = slides.find(deck).revision();
		// 1. a slide put in before it moves where it goes
		slides.shelf().meanwhile = Some("Hello");
		let after = json!({
			"slides": [{ "title": "One" }], "after": "slide-1",
		});
		ask(&scene, post(&path, after)).await?;
		let titles = slides
			.find(deck)
			.slides
			.iter()
			.map(|slide| slide.words()[0].clone())
			.collect::<Vec<_>>();
		titles
			.join(", ")
			.as_str()
			.xpect_eq("Hello, For {{name}}, One, {{when}}");
		// 2. each kind of write is refused at another revision than named
		for (verb, mut body) in [
			(
				format!("add/{deck}"),
				json!({ "slides": [{ "title": "Two" }] }),
			),
			(format!("notes/{deck}/slide-1"), json!({ "notes": "No" })),
			(
				format!("replace/{deck}"),
				json!({ "replacements": [{ "find": "{{when}}", "with": "" }] }),
			),
		] {
			body["revision"] = revision.clone().into();
			refusal(&scene, post(&format!("google_slides/{verb}"), body))
				.await
				.xpect_contains("changed since that revision");
		}
		let held = slides.find(deck);
		held.slides.len().xpect_eq(titles.len());
		held.slide("slide-1").notes().as_str().xpect_eq("");
		// 3. one that is wrong is not asked for again
		slides.shelf().refuses = Some("createSlide");
		let writes = slides.shelf().writes;
		refusal(
			&scene,
			post(&path, json!({ "slides": [{ "title": "Two" }] })),
		)
		.await
		.xpect_contains("createSlide");
		slides.shelf().writes.xpect_eq(writes + 1);
		OK
	})
	.await;
}

/// One done whose reply is lost is refused when it is sent again, at a revision
/// that has moved by its own doing, and is told as done.
#[beet::test]
async fn tells_what_it_did_itself() {
	let mock = GoogleSlidesMock::new();
	let slides = mock.clone();
	with_scene(&mock, async move |scene| {
		let deck = GoogleSlidesMock::TEMPLATE;
		let count = slides.find(deck).slides.len();
		for (path, mut body) in [
			(
				format!("google_slides/add/{deck}"),
				json!({ "slides": [{ "title": "One" }] }),
			),
			(
				format!("google_slides/notes/{deck}/slide-1"),
				json!({ "notes": "Smile" }),
			),
		] {
			ask(&scene, Request::get(format!("google_slides/read/{deck}")))
				.await?;
			body["revision"] = slides.find(deck).revision().into();
			let writes = slides.shelf().writes;
			// the write comes after a read
			scene.mock.fail_after(1, MockFault::LoseReply);
			let written = ask(&scene, post(&path, body)).await?;
			slides.shelf().writes.xpect_eq(writes + 2);
			let held = slides.find(deck);
			written["revision"].xpect_eq(json!(held.revision()));
		}
		let held = slides.find(deck);
		held.slides.len().xpect_eq(count + 1);
		held.slide("slide-1").notes().as_str().xpect_eq("Smile");
		OK
	})
	.await;
}

/// Slides whose reply is lost, and that cannot be looked for, are of an unknown
/// outcome, which the error says where to look for.
#[beet::test]
async fn says_what_it_cannot_tell() {
	let mock = GoogleSlidesMock::new();
	let slides = mock.clone();
	with_scene(&mock, async move |scene| {
		let deck = GoogleSlidesMock::TEMPLATE;
		let read = Request::get(format!("google_slides/read/{deck}"));
		ask(&scene, read).await?;
		let count = slides.find(deck).slides.len();
		// the write, and the read that looks for it
		scene.mock.fail_after(1, MockFault::Malformed);
		scene.mock.fail_next(MockFault::Malformed);
		let slide = json!({ "slides": [{ "title": "One" }] });
		let said =
			refusal(&scene, post(&format!("google_slides/add/{deck}"), slide))
				.await;
		let held = slides.find(deck);
		held.slides.len().xpect_eq(count + 1);
		said.as_str().xpect_contains("the outcome is unknown");
		said.as_str()
			.xpect_contains(&format!("slide `{}`", held.slides[count].id));
		OK
	})
	.await;
}

/// What was done is said where the rest was not.
#[beet::test]
async fn says_what_was_done() {
	let mock = GoogleSlidesMock::new();
	let slides = mock.clone();
	with_scene(&mock, async move |scene| {
		slides.shelf().refuses = Some("createSlide");
		let half = json!({ "title": "Half", "slides": [{ "title": "One" }] });
		refusal(&scene, post("google_slides/create", half))
			.await
			.xpect_contains("`Half` was made, `1Made1`, and not all of it");
		// the notes of a slide are put in once it is there
		slides.shelf().refuses = Some("insertText");
		let deck = GoogleSlidesMock::TEMPLATE;
		let count = slides.find(deck).slides.len();
		let noted =
			json!({ "slides": [{ "layout": "Blank", "notes": "Smile" }] });
		let path = format!("google_slides/add/{deck}");
		refusal(&scene, post(&path, noted)).await.xpect_contains(
			"and what their speaker is told is not: give it by \
			 `google_slides/notes`",
		);
		slides.find(deck).slides.len().xpect_eq(count + 1);
		OK
	})
	.await;
}

/// One the account may only read is read, and written by nobody.
#[beet::test]
async fn goes_by_what_the_account_may() {
	with_scene(&GoogleSlidesMock::new(), async move |scene| {
		let viewed = GoogleSlidesMock::VIEWED;
		let read = |id: &str| Request::get(format!("google_slides/read/{id}"));
		ask(&scene, read(viewed)).await?["revision"].xpect_eq(Json::Null);
		refusal(
			&scene,
			post(
				&format!("google_slides/add/{viewed}"),
				json!({ "slides": [{ "title": "One" }] }),
			),
		)
		.await
		.xpect_contains("and not edit it");
		for missing in ["1Gone", "1Picture"] {
			refusal(&scene, read(missing))
				.await
				.xpect_contains("not found");
		}
		// no address, which would be another path
		refusal(&scene, read("a%2Fb"))
			.await
			.xpect_contains("no presentation's id");
		OK
	})
	.await;
}

/// What whoever consents to it is told, and that it fails where the act would.
#[beet::test]
async fn shows_what_it_would_do() {
	with_scene(&GoogleSlidesMock::new(), async move |scene| {
		let tag = scene
			.world()
			.with_state::<Query<Entity, With<GoogleSlidesApi>>, _>(|query| {
				query.iter().next()
			})
			.await
			.unwrap();
		let tag = scene.world().entity(tag);
		let request = |body: Json| {
			let deck = GoogleSlidesMock::TEMPLATE;
			post(&format!("act?presentation={deck}&slide=slide-1"), body)
		};
		let named = "`Offer, Ann's` (1TemplateOfThePottery) of office";

		// 1. what is made
		let made = json!({ "title": "Notes", "slides": [
			{ "title": "One", "document": "Come *early*", "notes": "Smile" },
			{ "layout": "Blank" },
		]});
		tag.call_detached(
			GoogleSlidesCreate::describe.into_action(),
			request(made),
		)
		.await?
		.as_str()
		.xpect_eq(
			"a new presentation `Notes` of office, of 2 slides, `One`, 2 \
			 words: `Come early`, noting `Smile`; no title",
		);
		tag.call_detached(
			GoogleSlidesCreate::describe.into_action(),
			request(json!({ "title": "Notes" })),
		)
		.await?
		.as_str()
		.xpect_eq(
			"a new presentation `Notes` of office, no slides but what \
			 Google begins one with",
		);
		tag.call_detached(
			GoogleSlidesCopy::describe.into_action(),
			request(json!({})).with_param("title", "For Robin"),
		)
		.await?
		.xpect_eq(format!(
			"a copy called `For Robin` of {named}, in its folder where the \
			 account can find that, and seen by whoever shares it"
		));

		// 2. what is written
		let mut table = json!({ "slides": [{ "document": TABLE }] });
		tag.call_detached(
			GoogleSlidesAdd::describe.into_action(),
			request(table.clone()),
		)
		.await?
		.xpect_eq(format!(
			"add to {named}, at the end, a slide, no title, a table of 7 \
			 words: `Cup Price Blue 🌱 large $20 $30`"
		));
		table["after"] = "slide-1".into();
		tag.call_detached(
			GoogleSlidesAdd::describe.into_action(),
			request(table),
		)
		.await?
		.as_str()
		.xpect_contains(", after slide `slide-1`, a slide");
		let mut body = json!({ "replacements": [
			{ "find": "{{name}}", "with": "Robin", "every": true },
			{ "find": "{{when}}", "with": "" },
		]});
		let replaced = "every `{{name}}` with `Robin`, `{{when}}` with ``";
		tag.call_detached(
			GoogleSlidesReplace::describe.into_action(),
			request(body.clone()),
		)
		.await?
		.xpect_eq(format!("replace in {named}: {replaced}"));
		body["slide"] = "slide-2".into();
		tag.call_detached(
			GoogleSlidesReplace::describe.into_action(),
			request(body),
		)
		.await?
		.xpect_eq(format!("replace in slide `slide-2` of {named}: {replaced}"));
		for (notes, says) in [
			(
				"Smile",
				format!(
					"write over the notes to the speaker of slide `slide-1` \
					 of {named}: `Smile`"
				),
			),
			(
				"",
				format!(
					"take out the notes to the speaker of slide `slide-1` of \
					 {named}"
				),
			),
		] {
			tag.call_detached(
				GoogleSlidesNotes::describe.into_action(),
				request(json!({ "notes": notes })),
			)
			.await?
			.xpect_eq(says);
		}
		tag.call_detached(
			GoogleSlidesNotes::describe.into_action(),
			post("act?presentation=1Gone&slide=a", json!({ "notes": "" })),
		)
		.await
		.xpect_err();
		OK
	})
	.await;
}
