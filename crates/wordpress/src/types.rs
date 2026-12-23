//! What the REST API sends, by its reference of
//! [posts](https://developer.wordpress.org/rest-api/reference/posts/) and
//! [media](https://developer.wordpress.org/rest-api/reference/media/), each
//! asked for as one who may edit it.
use crate::slug::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// A post, its text as it was written.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WirePost {
	pub id: u64,
	/// Empty for a draft that was never given one.
	pub slug: String,
	pub status: SmolStr,
	pub link: String,
	/// When it goes or went out, null where nothing says.
	#[serde(default)]
	pub date_gmt: Option<WireTime>,
	pub modified_gmt: WireTime,
	pub title: WireRaw,
	/// The id of its cover, zero where it has none.
	#[serde(default)]
	pub featured_media: u64,
}

/// A text a page shows as HTML.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireRaw {
	pub raw: String,
}

impl WirePost {
	pub const PUBLISHED: &'static str = "publish";
	pub const SCHEDULED: &'static str = "future";
	pub const DRAFT: &'static str = "draft";
	/// Out, and shown only to who may read private posts.
	pub const PRIVATE: &'static str = "private";
	pub const TRASHED: &'static str = "trash";
	/// Any [status](https://developer.wordpress.org/reference/classes/wp_query/#status-parameters)
	/// but a trashed post's or one an editor never saved.
	pub const ANY: &'static str = "any";

	/// The fields above, by its
	/// [`_fields`](https://developer.wordpress.org/rest-api/using-the-rest-api/global-parameters/#_fields).
	pub const FIELDS: &'static str =
		"id,slug,status,link,date_gmt,modified_gmt,title.raw,featured_media";

	/// Whether somebody may be reading it.
	pub fn is_out(&self) -> bool {
		matches!(self.status.as_str(), Self::PUBLISHED | Self::PRIVATE)
	}

	pub fn entry(self) -> Result<ArticleEntry> {
		ArticleEntry {
			id: ArticleId::parse(&self.id.to_string())?,
			title: html_ext::decode_references(&self.title.raw).into(),
			slug: PostSlug::read(&self.slug),
			// any other is linked by its id, which answers no reader
			url: match self.is_out() {
				true => Url::parse(&self.link)?.xsome(),
				false => None,
			},
			state: match (self.status.as_str(), self.date_gmt) {
				(Self::PUBLISHED, _) => ArticleState::Published,
				(Self::SCHEDULED, Some(WireTime(time))) => {
					ArticleState::Scheduled(time)
				}
				(Self::DRAFT | "pending" | "auto-draft", _) => {
					ArticleState::Unpublished
				}
				(status, _) => ArticleState::Unknown(status.into()),
			},
			updated: self.modified_gmt.0,
		}
		.xok()
	}
}

/// A time in UTC written without saying so, ie `2026-07-01T09:00:00`, by
/// [`mysql_to_rfc3339`](https://developer.wordpress.org/reference/functions/mysql_to_rfc3339/).
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(try_from = "String")]
pub(crate) struct WireTime(pub Timestamp);

impl TryFrom<String> for WireTime {
	type Error = &'static str;
	fn try_from(text: String) -> core::result::Result<Self, Self::Error> {
		Timestamp::parse_iso8601(&format!("{text}Z"))
			.map(Self)
			.ok_or("it is no time")
	}
}

/// An upload, once it is made.
#[derive(Debug, Deserialize)]
pub(crate) struct WireMedia {
	pub id: u64,
	pub source_url: String,
	pub alt_text: String,
}

impl WireMedia {
	pub const FIELDS: &'static str = "id,source_url,alt_text";

	pub fn image(self) -> Result<ArticleImage> {
		ArticleImage {
			id: self.id.to_string().into(),
			url: Url::parse(&self.source_url)?,
			alt_text: html_ext::decode_references(&self.alt_text),
		}
		.xok()
	}
}
