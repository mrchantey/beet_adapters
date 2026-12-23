//! Rows asked for in Wix's
//! [query language](https://dev.wix.com/docs/api-reference/articles/work-with-wix-apis/data-retrieval/about-the-wix-api-query-language).
use super::site::*;
use serde_json::Value as Json;
use serde_json::json;

/// One of the APIs' listings.
pub struct Queried {
	/// What its answer calls the rows.
	pub name: &'static str,
	/// What it calls where the next page is.
	pub paging: &'static str,
	/// Whether that says if there is one.
	pub tells_next: bool,
	/// What its reference lets a filter name, and which a sort may.
	pub filters: &'static [&'static str],
	pub sorts: &'static [&'static str],
}

/// What a cursor was told with, and the last row told.
#[derive(Clone)]
pub struct SiteCursor {
	name: &'static str,
	filter: Json,
	sort: String,
	after: (String, String),
}

/// The value of a row at a path, ie `email.email`.
fn at<'a>(row: &'a Json, path: &str) -> &'a Json {
	path.split('.').fold(row, |held, name| &held[name])
}

/// How two values stand, a number as one and a time as the text it is.
fn order(held: &Json, asked: &Json) -> Option<std::cmp::Ordering> {
	match (held.as_f64(), asked.as_f64()) {
		(Some(held), Some(asked)) => held.partial_cmp(&asked),
		_ => held.as_str()?.partial_cmp(asked.as_str()?),
	}
}

/// Whether `row` is as `filter` has it, refused for a field not in `fields`.
pub fn matches(
	row: &Json,
	filter: &Json,
	fields: &[&str],
) -> Result<bool, Refused> {
	let mut is_match = true;
	for (field, asked) in filter.as_object().ok_or(INVALID)? {
		if field == "$and" {
			for filter in asked.as_array().ok_or(INVALID)? {
				is_match &= matches(row, filter, fields)?;
			}
			continue;
		}
		if !fields.contains(&field.as_str()) {
			return Err(INVALID);
		}
		let held = at(row, field);
		let Some(asked) = asked.as_object() else {
			is_match &= held == asked;
			continue;
		};
		for (is, asked) in asked {
			let stands = order(held, asked);
			is_match &= match is.as_str() {
				"$eq" => held == asked,
				"$in" => asked.as_array().ok_or(INVALID)?.contains(held),
				"$gt" => stands.is_some_and(|stands| stands.is_gt()),
				"$gte" => stands.is_some_and(|stands| stands.is_ge()),
				"$lt" => stands.is_some_and(|stands| stands.is_lt()),
				_ => return Err(INVALID),
			};
		}
	}
	Ok(is_match)
}

impl Queried {
	/// A page of `rows` as `query` asks.
	pub fn page(
		&self,
		cursors: &mut Vec<SiteCursor>,
		is_circling: bool,
		query: &Json,
		rows: &[Json],
	) -> SiteAnswer {
		// 1. what is asked, a cursor holding all but how many
		let paging = &query["cursorPaging"];
		let limit = paging["limit"].as_u64().unwrap_or(50) as usize;
		if !(1..=100).contains(&limit) {
			return Err(INVALID);
		}
		let asked = match paging["cursor"].as_str() {
			Some(cursor) => {
				let is_alone = query.as_object().is_some_and(|query| {
					query.keys().all(|key| key == "cursorPaging")
				});
				cursor
					.strip_prefix("cursor-")
					.and_then(|index| index.parse::<usize>().ok())
					.and_then(|index| cursors.get(index))
					.filter(|held| held.name == self.name && is_alone)
					.cloned()
					.ok_or(INVALID)?
			}
			None => {
				let sort = query["sort"][0]["fieldName"]
					.as_str()
					.unwrap_or("createdDate");
				if !self.sorts.contains(&sort) {
					return Err(INVALID);
				}
				SiteCursor {
					name: self.name,
					filter: match query["filter"].is_null() {
						true => json!({}),
						false => query["filter"].clone(),
					},
					sort: sort.into(),
					after: Default::default(),
				}
			}
		};
		// 2. the rows after the last told
		let key = |row: &Json| {
			let text = |path: &str| {
				at(row, path).as_str().unwrap_or_default().to_string()
			};
			(text(&asked.sort), text("id"))
		};
		let mut found = Vec::new();
		for row in rows {
			if matches(row, &asked.filter, self.filters)?
				&& key(row) > asked.after
			{
				found.push(row.clone());
			}
		}
		found.sort_by_key(key);
		let has_next = found.len() > limit;
		found.truncate(limit);
		// 3. and where the next are
		let next = has_next.then(|| {
			if is_circling && !cursors.is_empty() {
				return "cursor-0".to_string();
			}
			cursors.push(SiteCursor {
				after: found.last().map(key).unwrap(),
				..asked.clone()
			});
			format!("cursor-{}", cursors.len() - 1)
		});
		let mut paging = json!({
			"count": found.len(),
			"cursors": { "next": next, "prev": null },
		});
		if self.tells_next {
			paging["hasNext"] = has_next.into();
		}
		Ok(json!({ (self.name): found, (self.paging): paging }))
	}
}
