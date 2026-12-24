//! iCalendar as a tree of components
//! ([RFC 5545](https://www.rfc-editor.org/rfc/rfc5545)), which writes back
//! whatever it does not know as it read it.
use crate::prelude::*;
use beet::prelude::*;

/// A component, ie a `VCALENDAR` and the `VEVENT` within it.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct IcalComponent {
	pub name: SmolStr,
	pub properties: Vec<IcalProperty>,
	pub components: Vec<IcalComponent>,
}

/// One line of a component, ie `DTSTART;TZID=Australia/Sydney:20270301T090000`.
#[derive(Debug, Clone, PartialEq)]
pub struct IcalProperty {
	/// In capitals.
	pub name: SmolStr,
	/// Each parameter's name in capitals, and its value as written, quotes and
	/// all.
	params: Vec<(SmolStr, String)>,
	/// As written, a text's escapes included.
	pub value: String,
}

impl IcalComponent {
	/// What of a series sets when it occurs.
	pub const RULES: [&str; 3] = ["RRULE", "RDATE", "EXRULE"];
	/// What a calendar written here says wrote it.
	const PROGRAM: &'static str = "-//beet//beet_adapters//EN";

	pub fn new(name: &'static str) -> Self {
		Self {
			name: SmolStr::new_static(name),
			..default()
		}
	}

	/// A `VCALENDAR` with nothing in it yet.
	pub fn calendar() -> Self {
		let mut calendar = Self::new("VCALENDAR");
		calendar.push(IcalProperty::new("VERSION", "2.0"));
		calendar.push(IcalProperty::new("PRODID", Self::PROGRAM));
		calendar
	}

	/// The `VCALENDAR` of `text`.
	///
	/// # Errors
	/// Errors where it is none, saying which line and never what it holds.
	pub fn parse(text: &str) -> Result<Self> {
		// 1. the lines a long one was folded into made one again
		let mut lines = Vec::<(usize, String)>::new();
		for (index, line) in text.lines().enumerate() {
			let line = line.strip_suffix('\r').unwrap_or(line);
			let folded = line.strip_prefix([' ', '\t']);
			match (folded, lines.last_mut()) {
				(Some(rest), Some((_, last))) => last.push_str(rest),
				_ if line.trim().is_empty() => {}
				_ => lines.push((index + 1, line.to_string())),
			}
		}
		// 2. each in the component begun last
		let mut open = Vec::<Self>::new();
		for (number, line) in lines {
			let property = IcalProperty::parse(&line)
				.ok_or_else(|| bevyhow!("line {number} is no iCalendar"))?;
			let name = property.value.trim().to_ascii_uppercase();
			match property.name.as_str() {
				"BEGIN" => open.push(Self {
					name: name.into(),
					..default()
				}),
				"END" => {
					let done = open
						.pop()
						.filter(|component| component.name == name)
						.ok_or_else(|| {
							bevyhow!("line {number} ends what never began")
						})?;
					match open.last_mut() {
						Some(parent) => parent.components.push(done),
						None if done.name == "VCALENDAR" => return done.xok(),
						None => bevybail!("line {number} ends no calendar"),
					}
				}
				_ => match open.last_mut() {
					Some(component) => component.properties.push(property),
					None => bevybail!("line {number} is in no calendar"),
				},
			}
		}
		bevybail!("it holds no whole calendar")
	}

	/// [`parse`](Self::parse), for a file as it came: a program may have folded
	/// a line within a character, which is whole again once unfolded
	/// ([RFC 5545 §3.1](https://www.rfc-editor.org/rfc/rfc5545#section-3.1)).
	pub fn parse_bytes(bytes: &[u8]) -> Result<Self> {
		if let Ok(text) = core::str::from_utf8(bytes) {
			return Self::parse(text);
		}
		let mut unfolded = Vec::with_capacity(bytes.len());
		let mut rest = bytes;
		while let Some((byte, after)) = rest.split_first() {
			match rest {
				[b'\r', b'\n', b' ' | b'\t', after @ ..]
				| [b'\n', b' ' | b'\t', after @ ..] => rest = after,
				_ => {
					unfolded.push(*byte);
					rest = after;
				}
			}
		}
		Self::parse(core::str::from_utf8(&unfolded)?)
	}

	/// As a server takes it, no line past 75 octets
	/// ([RFC 5545 §3.1](https://www.rfc-editor.org/rfc/rfc5545#section-3.1)).
	pub fn write(&self) -> String {
		let mut out = String::new();
		self.write_to(&mut out);
		out
	}

	fn write_to(&self, out: &mut String) {
		out.push_str(&format!("BEGIN:{}\r\n", self.name));
		for property in &self.properties {
			property.write_to(out);
		}
		for component in &self.components {
			component.write_to(out);
		}
		out.push_str(&format!("END:{}\r\n", self.name));
	}

	pub fn children<'a>(
		&'a self,
		name: &'a str,
	) -> impl Iterator<Item = &'a IcalComponent> {
		self.components
			.iter()
			.filter(move |component| component.name == name)
	}

	/// Every property of this name, in order.
	pub fn all<'a>(
		&'a self,
		name: &'a str,
	) -> impl Iterator<Item = &'a IcalProperty> {
		self.properties
			.iter()
			.filter(move |property| property.name == name)
	}

	pub fn get(&self, name: &str) -> Option<&IcalProperty> {
		self.properties
			.iter()
			.find(|property| property.name == name)
	}

	/// The words of a text property, empty where there is none.
	pub fn text(&self, name: &str) -> String {
		self.get(name).map(IcalProperty::text).unwrap_or_default()
	}

	pub fn has(&self, name: &str) -> bool { self.get(name).is_some() }

	/// Whether an event happens more than once, by what it says itself.
	pub fn repeats(&self) -> bool {
		Self::RULES.iter().any(|rule| self.has(rule))
	}

	/// Whether an event takes up its time.
	pub fn is_busy(&self) -> bool {
		!self.text("TRANSP").eq_ignore_ascii_case("TRANSPARENT")
	}

	/// What an event says of itself.
	pub fn status(&self) -> EventStatus {
		match self.text("STATUS").to_ascii_uppercase().as_str() {
			"" | "CONFIRMED" => EventStatus::Confirmed,
			"TENTATIVE" => EventStatus::Tentative,
			"CANCELLED" => EventStatus::Canceled,
			status => EventStatus::Unknown(status.into()),
		}
	}

	pub fn push(&mut self, property: IcalProperty) {
		self.properties.push(property);
	}

	/// Put `property` in place of any of its name.
	pub fn set(&mut self, property: IcalProperty) {
		let place = self
			.properties
			.iter()
			.position(|held| held.name == property.name);
		self.remove(&property.name);
		match place {
			Some(place) => self.properties.insert(place, property),
			None => self.properties.push(property),
		}
	}

	/// Set a text property, one with no words being removed.
	pub fn set_text(&mut self, name: &'static str, text: &str) {
		match text.is_empty() {
			true => self.remove(name),
			false => self.set(IcalProperty::text_of(name, text)),
		}
	}

	pub fn remove(&mut self, name: &str) {
		self.properties.retain(|property| property.name != name);
	}
}

impl IcalProperty {
	pub fn new(name: &'static str, value: impl Into<String>) -> Self {
		Self {
			name: SmolStr::new_static(name),
			params: Vec::new(),
			value: value.into(),
		}
	}

	/// One holding words
	/// ([RFC 5545 §3.3.11](https://www.rfc-editor.org/rfc/rfc5545#section-3.3.11)).
	pub fn text_of(name: &'static str, text: &str) -> Self {
		let value = text
			.replace("\r\n", "\n")
			.replace('\\', "\\\\")
			.replace('\n', "\\n")
			.replace(';', "\\;")
			.replace(',', "\\,");
		// no other control may be written
		let value = value
			.chars()
			.filter(|char| !char.is_control() || *char == '\t')
			.collect::<String>();
		Self::new(name, value)
	}

	/// With a parameter, its value quoted where it must be, and what cannot be
	/// quoted written as [RFC 6868](https://www.rfc-editor.org/rfc/rfc6868) has
	/// it.
	pub fn with_param(mut self, name: &'static str, value: &str) -> Self {
		self.set_param(name, value);
		self
	}

	pub fn set_param(&mut self, name: &'static str, value: &str) {
		let value = value
			.replace('^', "^^")
			.replace('\n', "^n")
			.replace('"', "^'")
			.chars()
			.filter(|char| !char.is_control())
			.collect::<String>();
		let value = match value.contains([':', ';', ',']) {
			true => format!("\"{value}\""),
			false => value,
		};
		match self.params.iter_mut().find(|(held, _)| held == name) {
			Some((_, held)) => *held = value,
			None => self.params.push((SmolStr::new_static(name), value)),
		}
	}

	pub fn remove_param(&mut self, name: &str) {
		self.params.retain(|(held, _)| held != name);
	}

	pub fn param(&self, name: &str) -> Option<String> {
		let (_, value) = self.params.iter().find(|(held, _)| held == name)?;
		let value = value.trim().trim_matches('"');
		let mut out = String::new();
		let mut chars = value.chars().peekable();
		while let Some(char) = chars.next() {
			let meant = match (char, chars.peek()) {
				('^', Some('n')) => '\n',
				('^', Some('\'')) => '"',
				('^', Some('^')) => '^',
				_ => {
					out.push(char);
					continue;
				}
			};
			chars.next();
			out.push(meant);
		}
		out.xsome()
	}

	/// The words of a text.
	pub fn text(&self) -> String {
		let mut out = String::new();
		let mut chars = self.value.chars();
		while let Some(char) = chars.next() {
			match char {
				'\\' => match chars.next() {
					Some('n' | 'N') => out.push('\n'),
					Some(char) => out.push(char),
					None => {}
				},
				char => out.push(char),
			}
		}
		out
	}

	/// `NAME *(";" PARAM "=" VALUE) ":" VALUE`, a quoted parameter holding any
	/// of those marks.
	fn parse(line: &str) -> Option<Self> {
		let mut is_quoted = false;
		let mut ends = Vec::new();
		let mut colon = None;
		for (index, char) in line.char_indices() {
			match char {
				'"' => is_quoted = !is_quoted,
				';' if !is_quoted => ends.push(index),
				':' if !is_quoted => {
					colon = Some(index);
					break;
				}
				_ => {}
			}
		}
		let colon = colon?;
		ends.push(colon);
		let name = line[..ends[0]].trim();
		if name.is_empty() {
			return None;
		}
		let params = ends
			.windows(2)
			.map(|ends| {
				let (name, value) =
					line[ends[0] + 1..ends[1]].split_once('=')?;
				Some((name.to_ascii_uppercase().into(), value.to_string()))
			})
			.collect::<Option<Vec<_>>>()?;
		Self {
			name: name.to_ascii_uppercase().into(),
			params,
			value: line[colon + 1..].to_string(),
		}
		.xsome()
	}

	fn write_to(&self, out: &mut String) {
		const MOST: usize = 75;
		let mut line = self.name.to_string();
		for (name, value) in &self.params {
			line.push_str(&format!(";{name}={value}"));
		}
		line.push(':');
		line.push_str(&self.value);
		let mut length = 0;
		for char in line.chars() {
			if length + char.len_utf8() > MOST {
				out.push_str("\r\n ");
				length = 1;
			}
			out.push(char);
			length += char.len_utf8();
		}
		out.push_str("\r\n");
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// What is not known is kept, in its place and as it was written.
	#[beet::test]
	fn keeps_what_it_does_not_know() {
		let text = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\n\
			X-WR-CALNAME;X-ODD=\"a:b;c\",d:Garden\\, front\r\n\
			BEGIN:VEVENT\r\nUID:1\r\nBEGIN:VALARM\r\nTRIGGER:-PT15M\r\n\
			END:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
		let calendar = IcalComponent::parse(text).unwrap();
		calendar.write().as_str().xpect_eq(text);
		calendar.text("X-WR-CALNAME").xpect_eq("Garden, front");
	}

	/// The examples of folding and of a quoted parameter in RFC 5545, §3.1 and
	/// §3.2.
	#[beet::test]
	fn reads_what_was_folded() {
		let text = "BEGIN:VCALENDAR\nDESCRIPTION:This is a lo\n ng description\n  \
			that exists on a long line.\nATTENDEE;DELEGATED-TO=\"mailto:jdoe@example.com\",\"mailto:jqpublic\n \
			@example.com\":mailto:jsmith@example.com\nEND:VCALENDAR";
		let calendar = IcalComponent::parse(text).unwrap();
		calendar
			.text("DESCRIPTION")
			.xpect_eq("This is a long description that exists on a long line.");
		calendar
			.get("ATTENDEE")
			.unwrap()
			.value
			.as_str()
			.xpect_eq("mailto:jsmith@example.com");
	}

	/// RFC 5545 §3.1: a simple program folds by octets, within a character.
	#[beet::test]
	fn unfolds_within_a_character() {
		let bytes = b"BEGIN:VCALENDAR\r\nSUMMARY:Cr\xc3\
			\r\n \xa8me\r\nEND:VCALENDAR\r\n";
		IcalComponent::parse_bytes(bytes)
			.unwrap()
			.text("SUMMARY")
			.as_str()
			.xpect_eq("Cr\u{e8}me");
	}

	#[beet::test]
	fn folds_between_characters() {
		let mut calendar = IcalComponent::new("VCALENDAR");
		let title = "Crème brûlée; ".repeat(20);
		calendar.set_text("SUMMARY", &title);
		let text = calendar.write();
		text.lines()
			.all(|line| line.trim_end().len() <= 75)
			.xpect_true();
		IcalComponent::parse(&text)
			.unwrap()
			.text("SUMMARY")
			.xpect_eq(title);
	}

	#[beet::test]
	fn escapes_a_parameter() {
		let name = "Wren \"the ^\" Ash, of: here";
		let property =
			IcalProperty::new("ATTENDEE", "x").with_param("CN", name);
		let mut line = String::new();
		property.write_to(&mut line);
		IcalProperty::parse(line.trim_end())
			.unwrap()
			.param("CN")
			.unwrap()
			.as_str()
			.xpect_eq(name);
	}

	/// An error says where and never what.
	#[beet::test]
	fn refuses_what_is_none() {
		for text in [
			"",
			"<html>Harvest</html>",
			"BEGIN:VEVENT\nSUMMARY:Harvest\nEND:VEVENT",
			"BEGIN:VCALENDAR\nHarvest\nEND:VCALENDAR",
			"BEGIN:VCALENDAR\nSUMMARY:Harvest",
		] {
			IcalComponent::parse(text)
				.unwrap_err()
				.to_string()
				.contains("Harvest")
				.xpect_false();
		}
	}
}
