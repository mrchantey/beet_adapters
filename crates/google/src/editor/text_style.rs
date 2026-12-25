//! [`WireTextStyle`], as Google gives the style of a run in each of its
//! editors, and [`DraftMark`], as a draft has it.
use beet::prelude::*;
use serde_json::Map;
use serde_json::Value as Json;
use serde_json::json;

/// By the reference of
/// [Docs](https://developers.google.com/workspace/docs/api/reference/rest/v1/documents#textstyle)
/// and of
/// [Slides](https://developers.google.com/workspace/slides/api/reference/rest/v1/presentations.pages/text#textstyle),
/// one in what is read here.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct WireTextStyle {
	pub bold: bool,
	pub italic: bool,
	pub strikethrough: bool,
	pub baseline_offset: SmolStr,
	pub weighted_font_family: WireFont,
	pub link: Option<WireLink>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct WireFont {
	pub font_family: SmolStr,
}

/// One with no `url` is to a place in the document itself.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(crate) struct WireLink {
	pub url: Option<SmolStr>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub(crate) struct DraftMark {
	pub is_bold: bool,
	pub is_italic: bool,
	pub is_struck: bool,
	pub is_code: bool,
	pub is_raised: bool,
	pub is_lowered: bool,
	pub link: Option<SmolStr>,
}

impl WireTextStyle {
	/// The fonts words are taken for code by, there being no style for it.
	const MONOSPACE: [&'static str; 7] = [
		DraftMark::CODE_FONT,
		"Consolas",
		"Roboto Mono",
		"Source Code Pro",
		"Inconsolata",
		"JetBrains Mono",
		"Fira Code",
	];

	/// Whether it is of a font code is written in.
	pub fn is_monospace(&self) -> bool {
		Self::MONOSPACE
			.contains(&self.weighted_font_family.font_family.as_str())
	}
}

impl DraftMark {
	/// The font code is written in, there being no style for it.
	const CODE_FONT: &'static str = "Courier New";

	/// The `TextStyle` to ask for and the mask of what is set in it, none
	/// where the words are plain.
	pub fn as_style(&self) -> Option<(Json, String)> {
		let mut style = Map::new();
		for (is_so, name) in [
			(self.is_bold, "bold"),
			(self.is_italic, "italic"),
			(self.is_struck, "strikethrough"),
		] {
			if is_so {
				style.insert(name.into(), true.into());
			}
		}
		if self.is_code {
			let font = json!({ "fontFamily": Self::CODE_FONT });
			style.insert("weightedFontFamily".into(), font);
		}
		if self.is_raised || self.is_lowered {
			let offset = match self.is_raised {
				true => "SUPERSCRIPT",
				false => "SUBSCRIPT",
			};
			style.insert("baselineOffset".into(), offset.into());
		}
		if let Some(url) = &self.link {
			style.insert("link".into(), json!({ "url": url.as_str() }));
		}
		let fields = style.keys().cloned().collect::<Vec<_>>().join(",");
		(!style.is_empty()).then(|| (style.into(), fields))
	}
}
