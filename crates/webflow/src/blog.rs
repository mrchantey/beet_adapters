//! [`Blog`], the collection whose items are articles, and which of its fields
//! each part of an article goes in.
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// What a tag says of its collection, each by name, id or slug.
#[derive(Debug, Default, Clone)]
pub(crate) struct BlogNames {
	pub collection: Option<SmolStr>,
	pub body: Option<SmolStr>,
	pub summary: Option<SmolStr>,
	pub cover: Option<SmolStr>,
}

/// A collection of articles, and where its site is.
pub(crate) struct Blog {
	pub collection: WireCollection,
	/// What an article's address is under, ie `https://example.com/posts`.
	address: Url,
	names: BlogNames,
}

/// A part of an article that is a field of some collection's own.
#[derive(Debug, Clone, Copy)]
enum BlogPart {
	Body,
	Summary,
	Cover,
}

impl BlogPart {
	/// The [type of field](https://developers.webflow.com/data/reference/field-types-item-values)
	/// that holds it.
	fn field_type(self) -> &'static str {
		match self {
			Self::Body => "RichText",
			Self::Summary => "PlainText",
			Self::Cover => "Image",
		}
	}

	/// The attribute of the tag that names its field.
	fn attribute(self) -> &'static str {
		match self {
			Self::Body => "body",
			Self::Summary => "summary",
			Self::Cover => "cover",
		}
	}
}

impl Blog {
	pub fn new(
		site: &WireSite,
		collection: WireCollection,
		names: BlogNames,
	) -> Result<Self> {
		Self {
			address: Url::parse(site.origin())?.push(collection.slug.as_str()),
			collection,
			names,
		}
		.xok()
	}

	/// Where readers find the article at `slug`, once it is out.
	pub fn address(&self, slug: &str) -> Url { self.address.clone().push(slug) }

	/// The path of its items, or of a part of them.
	pub fn path(&self, segments: &[&str]) -> Url {
		segments.iter().fold(
			Url::coerce("collections")
				.push(self.collection.id.as_str())
				.push("items"),
			|url, segment| url.push(*segment),
		)
	}

	/// The fields of an item that are this article's, each sent whether or not
	/// there is one, so an update replaces them all.
	///
	/// ## Errors
	/// Errors where the collection has no one field for a part of it, or where
	/// Webflow would not keep a part as it is.
	pub fn fields(&self, article: &Article) -> Result<Json> {
		// "Passing code blocks will result in an empty string"
		// (<https://developers.webflow.com/data/reference/field-types-item-values>)
		if article.body_html.contains("<pre") {
			bevybail!(
				"Webflow empties a body holding a code block that comes by its \
				 API: leave the `<pre>` out, or write this one in its editor"
			);
		}
		let mut fields = json!({
			"name": article.meta.title.clone().unwrap_or_default(),
			"slug": Self::slug(&article.slug)?,
		});
		let cover = article
			.cover
			.as_ref()
			.map(|cover| json!({ "url": cover.url, "alt": cover.alt_text }));
		for (part, value) in [
			(BlogPart::Body, Some(json!(article.body_html))),
			(
				BlogPart::Summary,
				article.meta.description.as_ref().map(|text| json!(text)),
			),
			(BlogPart::Cover, cover),
		] {
			match (self.field(part), value) {
				(Ok(field), value) => {
					fields[field.slug.as_str()] = value.unwrap_or(Json::Null);
				}
				// nothing to put in it, nor any place to clear
				(Err(_), None) => {}
				(Err(err), Some(_)) => return Err(err),
			}
		}
		fields.xok()
	}

	/// The field a part goes in: the one named, else the only one that could
	/// hold it.
	fn field(&self, part: BlogPart) -> Result<&WireField> {
		let named = match part {
			BlogPart::Body => &self.names.body,
			BlogPart::Summary => &self.names.summary,
			BlogPart::Cover => &self.names.cover,
		};
		let able = self
			.collection
			.fields
			.iter()
			.filter(|field| {
				field.r#type == part.field_type()
					&& field.is_editable
					&& !matches!(field.slug.as_str(), "name" | "slug")
			})
			.collect::<Vec<_>>();
		let found = match named {
			None => able.as_slice(),
			Some(named) => &able
				.iter()
				.filter(|field| {
					field.slug == *named || field.display_name == *named
				})
				.copied()
				.collect::<Vec<_>>(),
		};
		if let [field] = found {
			return Ok(*field);
		}
		let (collection, kind) =
			(&self.collection.display_name, part.field_type());
		let attribute = part.attribute();
		let named = named
			.as_ref()
			.map(|named| format!(" called `{named}`"))
			.unwrap_or_default();
		let able = able
			.iter()
			.map(|field| format!("`{}`", field.slug))
			.collect::<Vec<_>>();
		match able.is_empty() {
			true => bevybail!(
				"`{collection}` has no {kind} field{named} for the \
				 {attribute} of an article: add one in Webflow"
			),
			false => bevybail!(
				"`{collection}` has no one {kind} field{named} for the \
				 {attribute} of an article: name one as `{attribute}`, of {}",
				able.join(", ")
			),
		}
	}

	/// A slug that is surely kept as it is given, so an article saved at one is
	/// found there again. What Webflow makes of any other its reference does
	/// not say.
	fn slug(slug: &str) -> Result<&str> {
		const MOST: usize = 255;
		let is_kept = !slug.is_empty()
			&& slug.len() <= MOST
			&& !slug.starts_with('-')
			&& slug
				.chars()
				.all(|char| matches!(char, 'a'..='z' | '0'..='9' | '-' | '_'));
		match is_kept {
			true => slug.xok(),
			false => bevybail!(
				"`{slug}` is no slug of Webflow's, which is lowercase letters, \
				 digits, `-` and `_`, {MOST} at most: give another, ie \
				 `open-day`"
			),
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn blog(fields: Json, names: BlogNames) -> Blog {
		Blog {
			collection: serde_json::from_value(json!({
				"id": "1",
				"displayName": "Blog Posts",
				"slug": "posts",
				"fields": fields,
			}))
			.unwrap(),
			address: Url::parse("https://example.com/posts").unwrap(),
			names,
		}
	}

	fn field(slug: &str, kind: &str) -> Json {
		json!({
			"id": slug, "slug": slug, "type": kind,
			"displayName": slug.replace('-', " "),
		})
	}

	fn article() -> Article {
		Article {
			slug: "open-day".into(),
			meta: DocMeta {
				title: Some("Open day".into()),
				..default()
			},
			body_html: "<p>Come</p>".into(),
			cover: None,
		}
	}

	/// The fields Webflow's own blog template has, two of them images.
	fn template() -> Json {
		json!([
			field("name", "PlainText"),
			field("slug", "PlainText"),
			field("post-body", "RichText"),
			field("post-summary", "PlainText"),
			field("main-image", "Image"),
			field("thumbnail-image", "Image"),
			field("featured", "Switch"),
		])
	}

	#[beet::test]
	fn finds_a_field_for_each_part() {
		let plain = blog(template(), default());
		plain.fields(&article()).unwrap().xpect_eq(json!({
			"name": "Open day",
			"slug": "open-day",
			"post-body": "<p>Come</p>",
			"post-summary": null,
		}));
		// two that could hold a cover, until one is named
		let covered = Article {
			cover: Some(ArticleImage {
				id: "2".into(),
				url: Url::parse("https://example.com/rose.png").unwrap(),
				alt_text: "A rose".into(),
			}),
			..article()
		};
		plain
			.fields(&covered)
			.unwrap_err()
			.to_string()
			.xpect_contains("`main-image`, `thumbnail-image`");
		blog(template(), BlogNames {
			cover: Some("main image".into()),
			..default()
		})
		.fields(&covered)
		.unwrap()["main-image"]
			.xpect_eq(json!({
				"url": "https://example.com/rose.png", "alt": "A rose",
			}));
	}

	#[beet::test]
	fn refuses_what_would_be_lost() {
		blog(json!([field("name", "PlainText")]), default())
			.fields(&article())
			.unwrap_err()
			.to_string()
			.xpect_contains("no RichText field");
		blog(template(), default())
			.fields(&Article {
				body_html: "<pre><code>let</code></pre>".into(),
				..article()
			})
			.unwrap_err()
			.to_string()
			.xpect_contains("code block");
	}

	#[beet::test]
	fn takes_only_a_plain_slug() {
		for slug in ["open-day", "day_2", "2027"] {
			Blog::slug(slug).unwrap().xpect_eq(slug);
		}
		for slug in ["", "Open", "open day", "-open", "caf\u{e9}", "a/b"] {
			Blog::slug(slug).xpect_err();
		}
		Blog::slug(&"a".repeat(256)).xpect_err();
	}
}
