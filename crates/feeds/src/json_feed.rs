//! [`JsonFeedFormat`], JSON Feed.
use crate::date::*;
use crate::document::*;
use crate::markup::*;
use crate::prelude::*;
use beet::prelude::*;

/// Reads [JSON Feed 1.1](https://www.jsonfeed.org/version/1.1/) and 1, a field
/// of another type than it should be costing no more than that field.
pub(crate) struct JsonFeedFormat;

impl JsonFeedFormat {
	/// # Errors
	/// Errors where any of it is no json, or it is json of some other kind.
	pub fn read(text: &str, base: Option<Url>) -> Result<FeedDocument> {
		let feed = Value::parse_json(text)
			.map_err(|_| bevyhow!("it is json that does not parse"))?;
		let is_feed = Self::text(&feed, "version")
			.is_some_and(|version| version.contains("jsonfeed.org/version/"));
		let items = feed.get("items").and_then(|items| items.as_list().ok());
		let (true, Some(items)) = (is_feed, items) else {
			bevybail!("it is json of some other kind, and no feed");
		};
		let base = base.as_ref();
		let authors = Self::authors(&feed);
		let mut document = FeedDocument {
			about: FeedAbout {
				title: Self::text(&feed, "title")
					.map(|title| FeedText::one_line(&title))
					.unwrap_or_default(),
				description: Self::text(&feed, "description"),
				home_url: Self::page(&feed, "home_page_url", base),
				language: Self::text(&feed, "language").map(SmolStr::from),
				image: ["icon", "favicon"]
					.into_iter()
					.find_map(|name| Self::address(&feed, name, base)),
				updated: None,
				moved_to: None,
				is_finished: feed
					.get("expired")
					.is_some_and(|expired| expired.as_bool().unwrap_or(false)),
			},
			older: Self::text(&feed, "next_url").map(SmolStr::from),
			hub: Self::list(&feed, "hubs")
				.find(|hub| {
					Self::text(hub, "type").is_some_and(|protocol| {
						protocol.eq_ignore_ascii_case("websub")
					})
				})
				.and_then(|hub| Self::address(hub, "url", base)),
			topic: Self::address(&feed, "feed_url", base),
			..default()
		};
		for item in items {
			match Self::item(item, base, &authors) {
				Some(item) => document.items.push(item),
				// one with no id is not to be shown
				None => document.unread.push(UnreadItem {
					key: digest_ext::stable_id(
						json_ext::to_string(item)?.as_bytes(),
					),
					error: "an item with no `id`, which its format has a \
					        reader discard"
						.into(),
				}),
			}
		}
		document.xok()
	}

	/// An item, `None` for one with no id.
	fn item(
		item: &Value,
		base: Option<&Url>,
		authors: &[String],
	) -> Option<FeedItem> {
		let guid = Self::text(item, "id")?;
		let own_authors = Self::authors(item);
		// its own stand, though they give no name
		let has_authors = Self::list(item, "authors").next().is_some()
			|| item
				.get("author")
				.is_some_and(|author| author.as_map().is_ok());
		let mut read = FeedItem {
			id: default(),
			guid: Some(guid),
			title: Self::text(item, "title")
				.map(|title| FeedText::one_line(&title)),
			url: Self::page(item, "url", base),
			external_url: Self::page(item, "external_url", base),
			comments_url: None,
			summary: Self::text(item, "summary").map(FeedText::Plain),
			content: Self::text(item, "content_html")
				.map(FeedText::Html)
				.or_else(|| {
					Self::text(item, "content_text").map(FeedText::Plain)
				}),
			image: ["image", "banner_image"]
				.into_iter()
				.find_map(|name| Self::address(item, name, base)),
			authors: match has_authors {
				true => own_authors,
				false => authors.to_vec(),
			},
			categories: Self::list(item, "tags")
				.filter_map(|tag| tag.as_str().ok())
				.map(ToString::to_string)
				.collect(),
			published: Self::text(item, "date_published")
				.and_then(|date| FeedDate::rfc3339(&date)),
			updated: Self::text(item, "date_modified")
				.and_then(|date| FeedDate::rfc3339(&date)),
			attachments: default(),
		};
		for file in Self::list(item, "attachments") {
			let Some(url) = Self::address(file, "url", base) else {
				continue;
			};
			let number = |name: &str| {
				file.get(name)
					.and_then(|number| number.as_f64().ok())
					.filter(|number| *number > 0.0)
					.map(|number| number as u64)
			};
			read.attach(FeedAttachment {
				url,
				media_type: Self::text(file, "mime_type").map(SmolStr::from),
				bytes: number("size_in_bytes"),
				seconds: number("duration_in_seconds"),
				title: Self::text(file, "title"),
			});
		}
		Some(read)
	}

	/// The names of `authors`, else of version 1's one `author`.
	fn authors(value: &Value) -> Vec<String> {
		let names = Self::list(value, "authors")
			.filter_map(|author| Self::text(author, "name"))
			.collect::<Vec<_>>();
		match names.is_empty() {
			true => value
				.get("author")
				.and_then(|author| Self::text(author, "name"))
				.into_iter()
				.collect(),
			false => names,
		}
	}

	/// A field that says something, a number taken as its text.
	fn text(value: &Value, name: &str) -> Option<String> {
		let field = value.get(name)?;
		field
			.as_str()
			.map(ToString::to_string)
			.ok()
			.or_else(|| match field {
				// an integer as written, a float losing the ends of a long one
				Value::Int(number) => Some(number.to_string()),
				Value::Uint(number) => Some(number.to_string()),
				Value::Float(number) => Some(number.to_string()),
				_ => None,
			})
			.filter(|text| !text.trim().is_empty())
	}

	fn list<'a>(
		value: &'a Value,
		name: &str,
	) -> impl Iterator<Item = &'a Value> {
		value
			.get(name)
			.and_then(|list| list.as_list().ok())
			.into_iter()
			.flatten()
	}

	fn address(
		value: &Value,
		name: &str,
		base: Option<&Url>,
	) -> Option<SmolStr> {
		FeedAddresses::resolve(base, &Self::text(value, name)?)
	}

	fn page(value: &Value, name: &str, base: Option<&Url>) -> Option<SmolStr> {
		FeedAddresses::page(base, &Self::text(value, name)?)
	}
}
