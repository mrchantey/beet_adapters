//! [`Query`], one statement of QuickBooks'
//! [query language](https://developer.intuit.com/app/developer/qbo/docs/learn/explore-the-quickbooks-online-api/data-queries).
use crate::prelude::*;
use crate::product::QuickBooksCompany;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

/// Every record of an entity its clauses hold of.
#[derive(Debug, Clone)]
pub(crate) struct Query {
	entity: &'static str,
	clauses: Vec<String>,
}

/// Records beneath their entity's name, none at all where there are none.
#[derive(Deserialize)]
struct QueryReply {
	#[serde(rename = "QueryResponse")]
	response: serde_json::Map<String, Json>,
}

impl Query {
	/// How many records a page a caller turns holds.
	pub const PAGE: usize = 100;
	/// The most one answers.
	const MOST: usize = 1_000;

	/// Those active alone, for an entity that is made inactive.
	pub fn new(entity: &'static str) -> Self {
		Self {
			entity,
			clauses: default(),
		}
	}

	/// The inactive too.
	pub fn with_inactive(self) -> Self {
		self.with("Active IN (true, false)".into())
	}

	pub fn with(mut self, clause: String) -> Self {
		self.clauses.push(clause);
		self
	}

	/// Those changed at or after the second of `since`, times being kept by
	/// the second.
	pub fn since(self, since: Option<Timestamp>) -> Self {
		match since {
			Some(since) => self.with(format!(
				"MetaData.LastUpdatedTime >= '{}'",
				since.format_iso8601_secs()
			)),
			None => self,
		}
	}

	/// `field` being `value`, in either case.
	pub fn equals(self, field: &str, value: &str) -> Self {
		self.with(format!("{field} = '{}'", Self::escape(value)))
	}

	/// `field` holding `part`, in either case, or more where `part` has a `%`
	/// of its own.
	pub fn contains(self, field: &str, part: &str) -> Self {
		self.with(format!("{field} LIKE '%{}%'", Self::escape(part)))
	}

	fn escape(text: &str) -> String {
		text.replace('\\', "\\\\").replace('\'', "\\'")
	}

	/// The statement of `count` records from the one at `position`, the first
	/// being 1.
	fn statement(&self, position: usize, count: usize) -> String {
		let clauses = match self.clauses.is_empty() {
			true => String::new(),
			false => format!(" WHERE {}", self.clauses.join(" AND ")),
		};
		format!(
			"SELECT * FROM {}{clauses} ORDERBY Id STARTPOSITION {position} \
			 MAXRESULTS {count}",
			self.entity
		)
	}
}

impl QuickBooksCompany {
	/// The page of `query` that `page` names.
	pub(crate) async fn query<T: DeserializeOwned>(
		&self,
		action: &'static str,
		query: &Query,
		page: Option<PageCursor>,
	) -> Result<Paged<T>> {
		let position = match &page {
			None => 1,
			Some(page) => page
				.as_str()
				.parse::<usize>()
				.map_err(|_| bevyhow!("`{}` is no position", page.as_str()))?,
		};
		let items = self
			.query_at::<T>(action, query, position, Query::PAGE)
			.await?;
		Paged {
			// one is told of its end by a page that is not full
			next: (items.len() == Query::PAGE)
				.then(|| PageCursor::new((position + Query::PAGE).to_string())),
			items,
		}
		.xok()
	}

	/// Every record of `query`.
	pub(crate) async fn query_all<T: DeserializeOwned>(
		&self,
		action: &'static str,
		query: &Query,
	) -> Result<Vec<T>> {
		let mut found = Vec::new();
		loop {
			let position = found.len() + 1;
			let items = self
				.query_at::<T>(action, query, position, Query::MOST)
				.await?;
			let is_last = items.len() < Query::MOST;
			found.extend(items);
			if is_last {
				return found.xok();
			}
		}
	}

	async fn query_at<T: DeserializeOwned>(
		&self,
		action: &'static str,
		query: &Query,
		position: usize,
		count: usize,
	) -> Result<Vec<T>> {
		let request = Request::get("query")
			.with_param("query", &query.statement(position, count))
			.with_param("minorversion", QuickBooks::MINOR_VERSION);
		let mut reply = self
			.api
			.send(action, request, Resend::Safe)
			.await?
			.json::<QueryReply>()?;
		match reply.response.remove(query.entity) {
			Some(records) => serde_json::from_value(records)?,
			None => Vec::new(),
		}
		.xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// The apostrophe of the documentation's own example.
	#[beet::test]
	fn writes_a_statement() {
		Query::new("Customer")
			.with_inactive()
			.equals("CompanyName", "Adam's Candy Shop")
			.since(Some(Timestamp::from_millis(1_436_383_024_500)))
			.statement(101, 100)
			.xpect_eq(
				"SELECT * FROM Customer WHERE Active IN (true, false) AND \
				 CompanyName = 'Adam\\'s Candy Shop' AND \
				 MetaData.LastUpdatedTime >= '2015-07-08T19:17:04Z' ORDERBY Id \
				 STARTPOSITION 101 MAXRESULTS 100",
			);
	}
}
