//! What an account's media answer.
use crate::graph::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// What was made, a container or the media published from it.
#[derive(Deserialize)]
pub(super) struct Made {
	pub id: SmolStr,
	/// What the media went without, though it was published
	/// ([Media publish](https://developers.facebook.com/documentation/instagram-platform/instagram-graph-api/reference/ig-user/media_publish#creating)).
	pub config_issue: Option<SmolStr>,
}

/// What a post is made of until it is published
/// ([IG container](https://developers.facebook.com/documentation/instagram-platform/instagram-graph-api/reference/ig-container)).
#[derive(Deserialize)]
pub(super) struct Container {
	pub status_code: ContainerStatus,
	/// An error's subcode, or a sentence.
	pub status: Option<SmolStr>,
}

impl Container {
	pub const FIELDS: &'static str = "status_code,status";
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub(super) enum ContainerStatus {
	/// Not published within a day.
	Expired,
	Error,
	/// Ready to be published.
	Finished,
	InProgress,
	Published,
}

/// A container to be made
/// ([Media](https://developers.facebook.com/documentation/instagram-platform/instagram-graph-api/reference/ig-user/media#creating)).
#[derive(Default, Serialize)]
pub(super) struct NewContainer {
	/// Left out for an image alone.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub media_type: Option<&'static str>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub image_url: Option<String>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub video_url: Option<String>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub alt_text: Option<String>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub caption: Option<String>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub is_carousel_item: Option<bool>,
	/// The ids of a carousel's own containers, between commas.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub children: Option<String>,
}

/// One of an account's posts
/// ([IG media](https://developers.facebook.com/documentation/instagram-platform/instagram-graph-api/reference/ig-media#fields)).
#[derive(Deserialize)]
pub(super) struct Media {
	pub id: SmolStr,
	#[serde(default)]
	pub caption: String,
	#[serde(deserialize_with = "GraphTime::deserialize")]
	pub timestamp: Timestamp,
	pub permalink: Option<Url>,
}

impl Media {
	pub const FIELDS: &'static str = "id,caption,timestamp,permalink";

	pub fn entry(self) -> Result<SocialPostEntry> {
		SocialPostEntry {
			id: SocialPostId::parse(&self.id)?,
			text: self.caption,
			published_at: self.timestamp,
			url: self.permalink,
		}
		.xok()
	}

	/// Whether this is captioned `text`. A caption is answered without its `@`
	/// ([IG media](https://developers.facebook.com/documentation/instagram-platform/instagram-graph-api/reference/ig-media#limitations)).
	pub fn says(&self, text: &str) -> bool {
		let plain = |text: &str| text.trim().replace('@', "");
		plain(&self.caption) == plain(text)
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// A caption is known by its words, answered without its `@`.
	#[beet::test]
	fn knows_a_caption() {
		let media = serde_json::from_str::<Media>(
			r#"{ "id": "1", "caption": "with robin", "timestamp": "2019-09-26T22:36:43+0000" }"#,
		)
		.unwrap();
		media.says("with @robin\n").xpect_true();
		media.says("with lee").xpect_false();
	}
}
