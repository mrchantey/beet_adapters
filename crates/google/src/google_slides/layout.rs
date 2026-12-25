//! [`SlideLayout`], the places a layout has for what is on a slide.
use super::draft::*;
use super::types::*;
use beet::prelude::*;

/// The layout a slide is made of, and which of its places are filled.
pub(super) struct SlideLayout<'a> {
	pub id: &'a SmolStr,
	/// None where there is no title to put there.
	pub title: Option<&'a SmolStr>,
	pub body: Option<&'a SmolStr>,
}

impl<'a> SlideLayout<'a> {
	/// The layout for `draft` among those of `master`, the one it names or the
	/// first with a place for a title, one for words where it has any, and no
	/// more.
	///
	/// # Errors
	/// Errors where there is none, and where the one named has no place for
	/// what is on the slide.
	pub fn new(
		presentation: &'a WirePresentation,
		master: &str,
		draft: &SlideDraft,
	) -> Result<Self> {
		let layouts = presentation
			.layouts
			.iter()
			.filter(|layout| {
				layout.layout_properties.master_object_id == master
			})
			.collect::<Vec<_>>();
		let has_words = matches!(draft.body, SlideBody::Words(_));
		let layout = match &draft.layout {
			Some(name) => layouts.iter().find(|layout| {
				layout
					.layout_properties
					.display_name
					.eq_ignore_ascii_case(name)
			}),
			None => {
				// one theme may have several, ie a big number with its caption
				let usual = if has_words {
					"TITLE_AND_BODY"
				} else {
					"TITLE_ONLY"
				};
				let is_fit = |layout: &&&WirePage| {
					let places = Self::places(layout);
					let count = |kinds: &[&str]| {
						places
							.iter()
							.filter(|(kind, _)| kinds.contains(kind))
							.count()
					};
					count(&["TITLE", "CENTERED_TITLE"]) == 1
						&& count(&Self::WORDS) == usize::from(has_words)
				};
				layouts
					.iter()
					.filter(is_fit)
					.find(|layout| layout.layout_properties.name == usual)
					.or_else(|| layouts.iter().find(is_fit))
			}
		};
		let names = || {
			layouts
				.iter()
				.map(|layout| {
					format!("`{}`", layout.layout_properties.display_name)
				})
				.collect::<Vec<_>>()
				.join(", ")
		};
		let layout = layout.ok_or_else(|| match &draft.layout {
			Some(name) => bevyhow!(
				"the presentation's theme has no layout `{name}`, and has {}",
				names()
			),
			None => bevyhow!(
				"the presentation's theme has no layout of a title{} alone: \
				 name one of {}",
				if has_words { " and a text" } else { "" },
				names()
			),
		})?;
		let name = &layout.layout_properties.display_name;
		let places = Self::places(layout);
		let place = |kinds: &[&str]| {
			kinds.iter().find_map(|kind| {
				places
					.iter()
					.find(|(other, _)| other == kind)
					.map(|(_, id)| *id)
			})
		};
		let title =
			match draft.title.is_empty() {
				true => None,
				false => Some(place(&["TITLE", "CENTERED_TITLE"]).ok_or_else(
					|| bevyhow!("the layout `{name}` has no place for a title"),
				)?),
			};
		let body = match has_words {
			false => None,
			true => Some(place(&Self::WORDS).ok_or_else(|| {
				bevyhow!("the layout `{name}` has no place for words")
			})?),
		};
		Self {
			id: &layout.object_id,
			title,
			body,
		}
		.xok()
	}

	/// What words go in, the first there is.
	const WORDS: [&'static str; 2] = ["BODY", "SUBTITLE"];

	/// Each place on it, its type and its id.
	fn places(layout: &WirePage) -> Vec<(&str, &SmolStr)> {
		layout
			.elements()
			.into_iter()
			.map(|element| (element.place(), &element.object_id))
			.filter(|(kind, _)| !kind.is_empty())
			.collect()
	}
}
