//! What a feed holds, the same whichever format it is written in.
use beet::prelude::*;

/// One feed of a [`Feeds`](crate::prelude::Feeds), as it was just read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeedListing {
	/// What the scene calls it.
	pub name: SmolStr,
	/// `None` where it could not be read.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub about: Option<FeedAbout>,
	/// Why it could not be read.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub error: Option<String>,
}

/// What a feed says of itself.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FeedAbout {
	pub title: String,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub description: Option<String>,
	/// The page it is the feed of.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub home_url: Option<SmolStr>,
	/// ie `en-au`.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub language: Option<SmolStr>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub image: Option<SmolStr>,
	#[serde(
		with = "timestamp_iso8601::option",
		skip_serializing_if = "Option::is_none"
	)]
	pub updated: Option<Timestamp>,
	/// Where the publisher says the feed has moved, which is not followed.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub moved_to: Option<SmolStr>,
	/// Whether its publisher says nothing will be added to it.
	#[serde(skip_serializing_if = "core::ops::Not::not")]
	pub is_finished: bool,
}

/// An item as a listing shows it, its text shortened.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FeedEntry {
	/// What [`FeedsItem`](crate::prelude::FeedsItem) reads it by.
	pub id: SmolStr,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub title: Option<String>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub url: Option<SmolStr>,
	/// How its summary begins, else its content, as plain text.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub excerpt: Option<String>,
	#[serde(skip_serializing_if = "Vec::is_empty")]
	pub authors: Vec<String>,
	#[serde(
		with = "timestamp_iso8601::option",
		skip_serializing_if = "Option::is_none"
	)]
	pub published: Option<Timestamp>,
	#[serde(
		with = "timestamp_iso8601::option",
		skip_serializing_if = "Option::is_none"
	)]
	pub updated: Option<Timestamp>,
	#[serde(skip_serializing_if = "Vec::is_empty")]
	pub attachments: Vec<FeedAttachment>,
}

/// An item whole. A field is empty where its publisher left it out, any of
/// which it may.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FeedItem {
	/// The feed's name and a digest of what the publisher knows it by, ie
	/// `news:3jzfcijpj2z2a`.
	pub id: SmolStr,
	/// The publisher's own id, often but not always an address.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub guid: Option<String>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub title: Option<String>,
	/// Its own page.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub url: Option<SmolStr>,
	/// The page it is about, where that is another.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub external_url: Option<SmolStr>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub comments_url: Option<SmolStr>,
	/// What the publisher gives as its short text, which some make the whole.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub summary: Option<FeedText>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub content: Option<FeedText>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub image: Option<SmolStr>,
	#[serde(skip_serializing_if = "Vec::is_empty")]
	pub authors: Vec<String>,
	#[serde(skip_serializing_if = "Vec::is_empty")]
	pub categories: Vec<String>,
	#[serde(
		with = "timestamp_iso8601::option",
		skip_serializing_if = "Option::is_none"
	)]
	pub published: Option<Timestamp>,
	#[serde(
		with = "timestamp_iso8601::option",
		skip_serializing_if = "Option::is_none"
	)]
	pub updated: Option<Timestamp>,
	#[serde(skip_serializing_if = "Vec::is_empty")]
	pub attachments: Vec<FeedAttachment>,
}

/// Text as its publisher wrote it. The html is a stranger's and is not made
/// safe to show.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FeedText {
	Plain(String),
	Html(String),
}

/// A file beside an item, ie the sound of a podcast's episode. Only its
/// address is read.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FeedAttachment {
	pub url: SmolStr,
	/// ie `audio/mpeg`.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub media_type: Option<SmolStr>,
	/// Its size, where the publisher knows it.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub bytes: Option<u64>,
	/// How long it plays.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub seconds: Option<u64>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub title: Option<String>,
}

impl FeedItem {
	/// The most characters of an excerpt.
	const EXCERPT: usize = 400;

	/// This item as a listing shows it.
	pub fn entry(&self) -> FeedEntry {
		FeedEntry {
			id: self.id.clone(),
			title: self.title.clone(),
			url: self.url.clone(),
			excerpt: self
				.summary
				.as_ref()
				.or(self.content.as_ref())
				.map(|text| text.excerpt(Self::EXCERPT))
				.filter(|text| !text.is_empty()),
			authors: self.authors.clone(),
			published: self.published,
			updated: self.updated,
			attachments: self.attachments.clone(),
		}
	}
}
