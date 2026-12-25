//! [`MockHtml`], invented markup a site adapter's own names find.
use crate::prelude::*;
use beet::prelude::*;

/// Writes the elements a css selector would find, so an invented site holds
/// whatever its adapter looks for, and follows the names as they are read again.
///
/// It knows tags, ids, classes, attributes and what is within what. A `:` part,
/// ie `:not([disabled])`, says what an element is not, so it is left out.
///
/// ```
/// # use beet_adapters_core::testing::*;
/// MockHtml::element("form button.send[aria-label='Send now']", &[], "Send")
/// 	== "<form><button class=\"send\" aria-label=\"Send now\">Send</button></form>";
/// ```
pub struct MockHtml;

/// One element, not yet written.
#[derive(Default)]
struct MockElement {
	tag: String,
	attributes: Vec<(String, String)>,
	inner: String,
}

impl MockHtml {
	/// The element `selector` finds, within whatever that has around it, holding
	/// the markup `inner`.
	pub fn element(
		selector: &str,
		attributes: &[(&str, &str)],
		inner: &str,
	) -> String {
		let mut compounds = MockElement::parse_all(selector);
		let mut found = compounds.pop().unwrap_or_default();
		for (name, value) in attributes {
			found.set(name, value);
		}
		found.inner = inner.into();
		compounds
			.into_iter()
			.rev()
			.fold(found.write(), |inner, around| {
				MockElement { inner, ..around }.write()
			})
	}

	/// The element found by `name`, by the first of its css locators.
	pub fn named(name: &SiteName, inner: &str) -> String {
		Self::element(Self::selector(name), &[], inner)
	}

	/// The first css selector of `name`.
	pub fn selector(name: &SiteName) -> &str {
		name.locators
			.iter()
			.find_map(|locator| match locator {
				Locator::Css(selector) => Some(selector.as_str()),
				_ => None,
			})
			.unwrap_or_else(|| panic!("`{name}` has no css selector"))
	}

	/// A row of `rows` saying `held`, each a field's name and its text, which
	/// may be given several times.
	pub fn row(rows: &SiteRows, held: &[(&str, &str)]) -> String {
		let mut row = MockElement::parse_all(rows.selectors[0]).pop().unwrap();
		let mut children = Vec::<(&str, usize, MockElement)>::new();
		for field in &rows.fields {
			let texts = held
				.iter()
				.filter(|(name, _)| *name == field.name)
				.enumerate();
			for (count, (_, text)) in texts {
				let spot = field.spots[0];
				let element = match spot.selector.strip_prefix('&') {
					Some(own) => {
						for around in MockElement::parse_all(own) {
							for (name, value) in around.attributes {
								row.set(&name, &value);
							}
						}
						&mut row
					}
					// fields of one element are held by one
					None => {
						let place =
							children.iter().position(|(selector, index, _)| {
								*selector == spot.selector && *index == count
							});
						let place = place.unwrap_or_else(|| {
							children.push((
								spot.selector,
								count,
								MockElement::parse_all(spot.selector)
									.pop()
									.unwrap(),
							));
							children.len() - 1
						});
						&mut children[place].2
					}
				};
				match spot.attribute {
					Some(attribute) => element.set(attribute, text),
					None => element.inner = Self::escape(text),
				}
			}
		}
		for (_, _, child) in &children {
			let child = match (row.tag.as_str(), child.tag.as_str()) {
				("tr", tag) if tag != "td" => {
					format!("<td>{}</td>", child.write())
				}
				_ => child.write(),
			};
			row.inner.push_str(&child);
		}
		row.write()
	}

	/// `text` as markup shows it.
	pub fn escape(text: &str) -> String {
		text.replace('&', "&amp;")
			.replace('<', "&lt;")
			.replace('>', "&gt;")
			.replace('"', "&quot;")
	}
}

impl MockElement {
	/// Each compound of `selector`, the outermost first.
	fn parse_all(selector: &str) -> Vec<Self> {
		let mut compounds = vec![String::new()];
		let mut depth = 0;
		let mut quote = None;
		for char in selector.trim().chars() {
			match (char, quote) {
				(_, Some(open)) if char == open => quote = None,
				(_, Some(_)) => {}
				('"' | '\'', None) => quote = Some(char),
				('[' | '(', None) => depth += 1,
				(']' | ')', None) => depth -= 1,
				(' ' | '>', None) if depth == 0 => {
					compounds.push(String::new());
					continue;
				}
				_ => {}
			}
			compounds.last_mut().unwrap().push(char);
		}
		compounds
			.iter()
			.filter(|compound| !compound.is_empty())
			.map(|compound| Self::parse(compound))
			.collect::<Vec<_>>()
			.xmap(|parsed| match parsed.is_empty() {
				true => vec![Self::parse("")],
				false => parsed,
			})
	}

	fn parse(compound: &str) -> Self {
		let name_end = |text: &str| {
			text.find(|char| matches!(char, '#' | '.' | '[' | ':'))
				.unwrap_or(text.len())
		};
		let (tag, mut rest) = compound.split_at(name_end(compound));
		let mut element = Self {
			tag: match tag {
				"" | "*" => "div".into(),
				tag => tag.into(),
			},
			..default()
		};
		while let Some(kind) = rest.chars().next() {
			let after = &rest[1..];
			if kind == '[' {
				let (attribute, next) =
					after.split_once(']').unwrap_or((after, ""));
				let (name, value) =
					attribute.split_once('=').unwrap_or((attribute, ""));
				element.set(
					name.trim_end_matches(['^', '$', '*', '~', '|']),
					value.trim_matches(['"', '\'']),
				);
				rest = next;
				continue;
			}
			if kind == ':' {
				let end = match (after.find('('), after.rfind(')')) {
					(Some(open), Some(close)) if open < close => close + 1,
					_ => name_end(after),
				};
				rest = &after[end..];
				continue;
			}
			let (name, next) = after.split_at(name_end(after));
			let attribute = if kind == '#' { "id" } else { "class" };
			element.set(attribute, name);
			rest = next;
		}
		element
	}

	/// Hold an attribute, a class beside those there are.
	fn set(&mut self, name: &str, value: &str) {
		let held = self.attributes.iter_mut().find(|(held, _)| held == name);
		match held {
			Some((name, held)) if name == "class" => {
				held.push(' ');
				held.push_str(value);
			}
			Some((_, held)) => *held = value.into(),
			None => self.attributes.push((name.into(), value.into())),
		}
	}

	fn write(&self) -> String {
		let Self {
			tag,
			attributes,
			inner,
		} = self;
		let attributes = attributes
			.iter()
			.map(|(name, value)| {
				format!(" {name}=\"{}\"", MockHtml::escape(value))
			})
			.collect::<String>();
		match tag.as_str() {
			"img" | "input" | "br" => format!("<{tag}{attributes}>"),
			_ => format!("<{tag}{attributes}>{inner}</{tag}>"),
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn writes_what_a_selector_finds() {
		for (selector, html) in [
			("#send", "<div id=\"send\">x</div>"),
			(
				"button.big.send:not([disabled])",
				"<button class=\"big send\">x</button>",
			),
			(
				"form > [aria-label='Send now']",
				"<form><div aria-label=\"Send now\">x</div></form>",
			),
			("a[href^=\"/t/\"]", "<a href=\"/t/\">x</a>"),
		] {
			MockHtml::element(selector, &[], "x").xpect_eq(html);
		}
	}

	#[beet::test]
	fn writes_a_row_of_its_fields() {
		let rows = SiteRows::new("row", ["li[data-row]"], [
			SiteField::new("link", [SiteSpot::attribute("a", "href")]),
			SiteField::new("name", [SiteSpot::text("a")]),
			SiteField::new("unread", [SiteSpot::text("&.unread")]),
			SiteField::new("file", [SiteSpot::attribute("img", "src")]),
		]);
		MockHtml::row(&rows, &[
			("link", "/t/1"),
			("name", "Mira & co"),
			("file", "1.png"),
			("file", "2.png"),
		])
		.xpect_eq(
			"<li data-row=\"\"><a href=\"/t/1\">Mira &amp; co</a><img src=\"1.png\"><img src=\"2.png\"></li>",
		);
	}
}
