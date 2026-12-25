//! The shapes of Pinterest's
//! [reference](https://developers.pinterest.com/docs/api/v5/), as far as they
//! are read and written here.
use beet::prelude::*;
use std::collections::BTreeMap;

// ---- read ----

/// A page of a listing
/// ([Pagination](https://developers.pinterest.com/docs/reference/pagination/)).
#[derive(Deserialize)]
pub(crate) struct WirePage<T> {
	pub items: Vec<T>,
	/// Null at the end of the listing.
	pub bookmark: Option<SmolStr>,
}

#[derive(Deserialize)]
pub(crate) struct WireUser {
	pub id: Option<SmolStr>,
	pub username: Option<SmolStr>,
}

#[derive(Deserialize)]
pub(crate) struct WirePin {
	pub id: SmolStr,
	pub title: Option<String>,
	pub description: Option<String>,
	pub alt_text: Option<String>,
	pub link: Option<String>,
	pub board_id: Option<SmolStr>,
	pub board_section_id: Option<SmolStr>,
	pub created_at: Option<SmolStr>,
	pub parent_pin_id: Option<SmolStr>,
	pub is_owner: Option<bool>,
}

impl WirePin {
	/// When it was made, taken to be UTC where no zone is said, as the
	/// [guide's example](https://developers.pinterest.com/docs/work-with-organic-content-and-users/create-boards-and-pins/)
	/// says none and every date of analytics is UTC.
	pub fn created(&self) -> Option<Timestamp> {
		let text = self.created_at.as_ref()?;
		Timestamp::parse_rfc3339(text)
			.or_else(|| Timestamp::parse_iso8601(&format!("{text}Z")))
	}
}

#[derive(Deserialize)]
pub(crate) struct WireBoard {
	pub id: SmolStr,
	pub name: String,
	pub description: Option<String>,
	pub privacy: Option<SmolStr>,
	pub pin_count: Option<u64>,
	pub follower_count: Option<u64>,
	pub owner: Option<WireBoardOwner>,
}

#[derive(Deserialize)]
pub(crate) struct WireBoardOwner {
	pub username: Option<SmolStr>,
}

#[derive(Deserialize)]
pub(crate) struct WireSection {
	pub id: SmolStr,
	pub name: String,
}

/// Where a video is to go
/// ([Register media upload](https://developers.pinterest.com/docs/api/v5/media-create/)).
#[derive(Deserialize)]
pub(crate) struct WireUpload {
	pub media_id: SmolStr,
	pub upload_url: SmolStr,
	pub upload_parameters: BTreeMap<SmolStr, String>,
}

/// How far a video is
/// ([Get media upload details](https://developers.pinterest.com/docs/api/v5/media-get/)).
#[derive(Deserialize)]
pub(crate) struct WireMedia {
	pub status: MediaStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MediaStatus {
	Registered,
	Processing,
	Succeeded,
	Failed,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct WireMetrics {
	pub summary_metrics: Option<BTreeMap<SmolStr, Option<f64>>>,
	pub lifetime_metrics: Option<BTreeMap<SmolStr, Option<f64>>>,
}

// ---- written ----

/// A pin to make
/// ([Create Pin](https://developers.pinterest.com/docs/api/v5/pins-create/)).
#[derive(Serialize)]
pub(crate) struct NewPin {
	pub board_id: SmolStr,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub board_section_id: Option<SmolStr>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub title: Option<String>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub description: Option<String>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub alt_text: Option<String>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub link: Option<String>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub ai_disclosures: Option<AiDisclosures>,
	pub media_source: MediaSource,
}

#[derive(Serialize)]
pub(crate) struct AiDisclosures {
	pub values: Vec<&'static str>,
}

/// What a pin shows.
#[derive(Serialize)]
#[serde(tag = "source_type", rename_all = "snake_case")]
pub(crate) enum MediaSource {
	ImageBase64(ImageData),
	ImageUrl {
		url: String,
	},
	/// Two to five.
	MultipleImageBase64 {
		items: Vec<ImageData>,
	},
	VideoId {
		media_id: SmolStr,
		/// The second of the video its cover is taken from.
		cover_image_key_frame_time: u32,
	},
}

#[derive(Serialize)]
pub(crate) struct ImageData {
	pub content_type: &'static str,
	pub data: String,
}
