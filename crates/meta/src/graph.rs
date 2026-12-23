//! What every edge of the Graph API answers in the same shape.
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde::Deserializer;
use serde::de::Error;

/// A page of an edge
/// ([Paged results](https://developers.facebook.com/docs/graph-api/results)).
#[derive(Deserialize)]
pub(crate) struct GraphPage<T> {
	data: Vec<T>,
	paging: Option<GraphPaging>,
}

#[derive(Deserialize)]
struct GraphPaging {
	cursors: Option<GraphCursors>,
	/// The url of the next page, absent on the last. A page may be empty and
	/// not be it.
	next: Option<String>,
}

#[derive(Deserialize)]
struct GraphCursors {
	after: Option<SmolStr>,
}

impl<T> GraphPage<T> {
	/// Its items through `func`, and the cursor of the next. The url that names
	/// it too holds the token, and is not kept.
	pub fn paged<O>(
		self,
		func: impl FnMut(T) -> Result<O>,
	) -> Result<Paged<O>> {
		Paged {
			items: self
				.data
				.into_iter()
				.map(func)
				.collect::<Result<Vec<_>>>()?,
			next: self
				.paging
				.filter(|paging| paging.next.is_some())
				.and_then(|paging| paging.cursors?.after)
				.map(PageCursor::new),
		}
		.xok()
	}
}

/// A time as the Graph API writes one, ie `2019-01-02T18:31:28+0000`, or as
/// seconds, which the pages of Instagram's conversations have a placeholder
/// for, for serde's `deserialize_with`.
pub(crate) struct GraphTime;

impl GraphTime {
	pub fn deserialize<'de, D: Deserializer<'de>>(
		deserializer: D,
	) -> Result<Timestamp, D::Error> {
		let text = SmolStr::deserialize(deserializer)?;
		Self::parse(&text)
			.ok_or_else(|| D::Error::custom("no time as the Graph API has one"))
	}

	/// Seconds, or RFC 3339 but for the colon of its offset.
	fn parse(text: &str) -> Option<Timestamp> {
		if let Ok(secs) = text.parse::<i64>() {
			return Timestamp::from_secs(secs).xsome();
		}
		let (time, minutes) =
			text.split_at_checked(text.len().checked_sub(2)?)?;
		Timestamp::parse_rfc3339(&format!("{time}:{minutes}"))
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn reads_a_time() {
		GraphTime::parse("2019-01-02T18:31:28+0000")
			.unwrap()
			.format_iso8601_secs()
			.xpect_eq("2019-01-02T18:31:28Z");
		GraphTime::parse("2019-01-02T18:31:28-0730")
			.unwrap()
			.format_iso8601_secs()
			.xpect_eq("2019-01-03T02:01:28Z");
		GraphTime::parse("1546453888")
			.unwrap()
			.format_iso8601_secs()
			.xpect_eq("2019-01-02T18:31:28Z");
		for text in ["", "yesterday", "2019-01-02"] {
			GraphTime::parse(text).xpect_none();
		}
	}

	/// The last page still has a cursor, so its missing `next` is what ends it.
	#[beet::test]
	fn ends_where_no_next_is_named() {
		let read = |paging: serde_json::Value| {
			serde_json::from_value::<GraphPage<u32>>(serde_json::json!({
				"data": [1, 2], "paging": paging,
			}))
			.unwrap()
			.paged(|item| item.xok())
			.unwrap()
		};
		let cursors = serde_json::json!({"before": "QVFI", "after": "QVFJ"});
		read(serde_json::json!({
			"cursors": cursors, "next": "https://graph.facebook.com/v27.0/1/feed",
		}))
		.xpect_eq(Paged {
			items: vec![1, 2],
			next: Some(PageCursor::new("QVFJ")),
		});
		read(serde_json::json!({ "cursors": cursors }))
			.next
			.xpect_none();
		read(serde_json::Value::Null).next.xpect_none();
	}
}
