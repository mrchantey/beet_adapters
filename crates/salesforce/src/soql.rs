//! [`Soql`], one query written so that nothing in it is read as more of it.
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// A query of Salesforce's
/// [language](https://developer.salesforce.com/docs/atlas.en-us.soql_sosl.meta/soql_sosl/sforce_api_calls_soql_select.htm),
/// whose records come in order of their ids.
#[derive(Debug, Clone)]
pub(crate) struct Soql {
	fields: &'static str,
	object: &'static str,
	conditions: Vec<String>,
	limit: usize,
	/// Whether what is in the recycle bin is found too.
	pub with_deleted: bool,
}

impl Soql {
	/// The most rows a query may answer that asks for
	/// [`FIELDS(CUSTOM)`](https://developer.salesforce.com/docs/atlas.en-us.soql_sosl.meta/soql_sosl/sforce_api_calls_soql_select_fields.htm).
	pub const CUSTOM_ROWS: usize = 200;
	/// The most rows a page of any query holds.
	pub const ROWS: usize = 2_000;

	pub fn new(
		fields: &'static str,
		object: &'static str,
		limit: usize,
	) -> Self {
		Self {
			fields,
			object,
			conditions: Vec::new(),
			limit,
			with_deleted: false,
		}
	}

	pub fn limit(&self) -> usize { self.limit }

	pub fn with_deleted(mut self) -> Self {
		self.with_deleted = true;
		self
	}

	/// Those whose `field` is `text`, in any case.
	pub fn equal(mut self, field: &str, text: &str) -> Self {
		self.conditions
			.push(format!("{field} = '{}'", Self::escape(text)));
		self
	}

	/// Those changed at or after `since`, or in the second it falls in, which
	/// is as finely as a query tells a time.
	pub fn changed_since(mut self, since: Timestamp) -> Self {
		let since = Timestamp::from_secs(since.secs()).format_iso8601_secs();
		self.conditions.push(format!("SystemModstamp >= {since}"));
		self
	}

	/// Those after the one `page` names, the last of the page before.
	///
	/// # Errors
	/// Errors for a page that is no id.
	pub fn after(mut self, page: Option<&PageCursor>) -> Result<Self> {
		if let Some(page) = page {
			let last = page.as_str();
			if !Self::is_id(last) {
				bevybail!("`{last}` is no page of Salesforce's");
			}
			self.conditions.push(format!("Id > '{last}'"));
		}
		self.xok()
	}

	/// "15 characters, or 18 characters with a valid case-insensitive
	/// extension".
	pub fn is_id(text: &str) -> bool {
		[15, 18].contains(&text.len())
			&& text.bytes().all(|byte| byte.is_ascii_alphanumeric())
	}

	/// By its [escape sequences](https://developer.salesforce.com/docs/atlas.en-us.soql_sosl.meta/soql_sosl/sforce_api_calls_soql_select_quotedstringescapes.htm).
	fn escape(text: &str) -> String {
		text.chars()
			.map(|char| match char {
				'\\' | '\'' | '"' => format!("\\{char}"),
				char if char.is_control() => {
					format!("\\u{:04x}", u32::from(char))
				}
				char => char.to_string(),
			})
			.collect()
	}
}

impl core::fmt::Display for Soql {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		write!(f, "SELECT {} FROM {}", self.fields, self.object)?;
		if !self.conditions.is_empty() {
			write!(f, " WHERE {}", self.conditions.join(" AND "))?;
		}
		write!(f, " ORDER BY Id LIMIT {}", self.limit)
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// What somebody typed stays inside its quotes.
	#[beet::test]
	fn quotes_what_was_typed() {
		Soql::new("Id", "Contact", 2)
			.equal("Email", "o'hara\\\n@example.com")
			.to_string()
			.xpect_eq(
				"SELECT Id FROM Contact WHERE Email = \
				 'o\\'hara\\\\\\u000a@example.com' ORDER BY Id LIMIT 2",
			);
	}

	#[beet::test]
	fn goes_on_from_an_id_alone() {
		let after = |page: &str| {
			Soql::new("Id", "Contact", 2).after(Some(&PageCursor::new(page)))
		};
		after("003RO0000035WQgYAM").unwrap().to_string().xpect_eq(
			"SELECT Id FROM Contact WHERE Id > '003RO0000035WQgYAM' ORDER \
			 BY Id LIMIT 2",
		);
		after("' OR Name != ''").xpect_err();
	}
}
