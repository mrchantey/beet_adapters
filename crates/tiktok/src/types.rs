//! What TikTok answers and is sent, of what is used.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Any answer, a refusal having been read before
/// ([`TikTokReader`]).
#[derive(Deserialize)]
pub(crate) struct TikTokAnswer<T> {
	pub data: T,
}

/// ([Get User Info](https://developers.tiktok.com/doc/tiktok-api-v2-get-user-info))
#[derive(Deserialize)]
pub(crate) struct UserInfo {
	pub user: User,
}

#[derive(Deserialize)]
pub(crate) struct User {
	/// The account's id for this app alone.
	pub open_id: SmolStr,
	pub display_name: Option<SmolStr>,
}

impl User {
	pub const FIELDS: &'static str = "open_id,display_name";
}

// ---- posts ----

/// A post of the account's
/// ([Video object](https://developers.tiktok.com/doc/tiktok-api-v2-video-object)).
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Video {
	pub id: SmolStr,
	/// Unix seconds.
	create_time: i64,
	share_url: Option<String>,
	/// Its caption, cut at 150 characters as `title` is.
	#[serde(default)]
	video_description: String,
	#[serde(default)]
	title: String,
}

impl Video {
	pub const FIELDS: &'static str =
		"id,create_time,share_url,video_description,title";

	pub fn created(&self) -> Timestamp {
		Timestamp::from_secs(self.create_time)
	}

	pub fn url(&self) -> Result<Option<Url>> {
		self.share_url
			.as_deref()
			.filter(|url| !url.is_empty())
			.map(Url::parse_absolute)
			.transpose()
	}

	/// Its caption, or its title where it has none.
	fn text(&self) -> &str {
		match self.video_description.trim().is_empty() {
			true => &self.title,
			false => &self.video_description,
		}
	}

	/// Whether it was captioned `text`, a long one being listed cut short.
	pub fn says(&self, text: &str) -> bool {
		/// Less than TikTok cuts at, leaving room for what may mark the cut.
		const CUT: usize = 140;
		let (listed, text) = (self.text().trim(), text.trim());
		let is_cut = listed.chars().count() >= CUT
			&& text.starts_with(listed.trim_end_matches(['.', '…', ' ']));
		!text.is_empty() && (listed == text || is_cut)
	}

	pub fn entry(self) -> Result<SocialPostEntry> {
		SocialPostEntry {
			id: SocialPostId::parse(&self.id)?,
			text: self.text().to_string(),
			published_at: self.created(),
			url: self.url()?,
		}
		.xok()
	}
}

/// ([List Videos](https://developers.tiktok.com/doc/tiktok-api-v2-video-list))
#[derive(Deserialize)]
pub(crate) struct VideoPage {
	#[serde(default)]
	pub videos: Vec<Video>,
	/// Unix milliseconds, given whether or not there is more.
	pub cursor: i64,
	pub has_more: bool,
}

/// ([Query Videos](https://developers.tiktok.com/doc/tiktok-api-v2-video-query))
#[derive(Deserialize)]
pub(crate) struct FoundVideos {
	#[serde(default)]
	pub videos: Vec<Video>,
}

// ---- publishing ----

/// What the account may post
/// ([Query Creator Info](https://developers.tiktok.com/doc/content-posting-api-reference-query-creator-info)).
#[derive(Deserialize)]
pub(crate) struct CreatorInfo {
	pub creator_username: SmolStr,
	pub privacy_level_options: Vec<SmolStr>,
}

/// A post TikTok is told of
/// ([Post a Video Directly](https://developers.tiktok.com/doc/content-posting-api-reference-direct-post)).
#[derive(Serialize)]
pub(crate) struct NewVideo<'a> {
	pub post_info: NewVideoInfo<'a>,
	pub source_info: NewVideoSource,
}

#[derive(Serialize)]
pub(crate) struct NewVideoInfo<'a> {
	/// Its caption.
	pub title: &'a str,
	pub privacy_level: &'static str,
	pub disable_comment: bool,
	pub disable_duet: bool,
	pub disable_stitch: bool,
	pub brand_content_toggle: bool,
	pub brand_organic_toggle: bool,
	pub is_aigc: bool,
}

#[derive(Serialize)]
pub(crate) struct NewVideoSource {
	pub source: &'static str,
	pub video_size: usize,
	pub chunk_size: usize,
	pub total_chunk_count: usize,
}

/// ([Post or Upload Photos](https://developers.tiktok.com/doc/content-posting-api-reference-photo-post))
#[derive(Serialize)]
pub(crate) struct NewPhotos<'a> {
	pub media_type: &'static str,
	pub post_mode: &'static str,
	pub post_info: NewPhotosInfo<'a>,
	pub source_info: NewPhotosSource<'a>,
	pub is_aigc: bool,
}

#[derive(Serialize)]
pub(crate) struct NewPhotosInfo<'a> {
	#[serde(skip_serializing_if = "Option::is_none")]
	pub title: Option<&'a str>,
	/// Its caption.
	pub description: &'a str,
	pub privacy_level: &'static str,
	pub disable_comment: bool,
	pub auto_add_music: bool,
	pub brand_content_toggle: bool,
	pub brand_organic_toggle: bool,
}

#[derive(Serialize)]
pub(crate) struct NewPhotosSource<'a> {
	pub source: &'static str,
	pub photo_images: &'a [SmolStr],
	pub photo_cover_index: usize,
}

/// A post begun.
#[derive(Deserialize)]
pub(crate) struct Begun {
	pub publish_id: SmolStr,
	/// Where a video's bytes go, for an hour.
	pub upload_url: Option<SmolStr>,
}

/// What became of a post begun
/// ([Get Post Status](https://developers.tiktok.com/doc/content-posting-api-reference-get-video-status)).
#[derive(Debug, Deserialize)]
pub(crate) struct PublishStatus {
	status: SmolStr,
	fail_reason: Option<SmolStr>,
	/// Its ids once it is public and moderated, spelled so by TikTok.
	#[serde(default)]
	publicaly_available_post_id: Vec<u64>,
	#[serde(default)]
	uploaded_bytes: usize,
}

impl PublishStatus {
	/// Whether TikTok has every one of a video's `total` bytes, and so posts
	/// it.
	pub fn holds(&self, total: usize) -> bool {
		self.status != "PROCESSING_UPLOAD" || self.uploaded_bytes >= total
	}

	/// The id of the post, once there is one.
	pub fn post_id(&self) -> Option<SmolStr> {
		self.publicaly_available_post_id
			.first()
			.map(|id| id.to_string().into())
	}

	/// Where it is, a post of its own being asked for its address.
	pub fn state(
		&self,
		visibility: Option<TikTokVisibility>,
	) -> SocialPostState {
		match self.status.as_str() {
			"PROCESSING_UPLOAD" | "PROCESSING_DOWNLOAD" => {
				SocialPostState::Processing
			}
			"PUBLISH_COMPLETE" if self.post_id().is_some() => {
				SocialPostState::Published { url: None }
			}
			// one not everybody may see is never given an id
			"PUBLISH_COMPLETE" => match visibility {
				None | Some(TikTokVisibility::Everyone) => {
					SocialPostState::Processing
				}
				Some(visibility) => {
					SocialPostState::Unknown(visibility.level().into())
				}
			},
			"FAILED" => SocialPostState::Rejected(
				self.fail_reason
					.clone()
					.unwrap_or_else(|| "no reason given".into()),
			),
			other => SocialPostState::Unknown(other.into()),
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::json;

	/// Each status of [Get Post Status](https://developers.tiktok.com/doc/content-posting-api-reference-get-video-status).
	#[beet::test]
	fn reads_what_became_of_a_post() {
		let state = |status: serde_json::Value, visibility| {
			serde_json::from_value::<PublishStatus>(status)
				.unwrap()
				.state(Some(visibility))
		};
		let everyone = TikTokVisibility::Everyone;
		for (status, visibility, expected) in [
			(
				json!({"status": "PROCESSING_DOWNLOAD", "downloaded_bytes": 10}),
				everyone,
				SocialPostState::Processing,
			),
			// not moderated yet
			(
				json!({"status": "PUBLISH_COMPLETE"}),
				everyone,
				SocialPostState::Processing,
			),
			(
				json!({"status": "PUBLISH_COMPLETE"}),
				TikTokVisibility::Creator,
				SocialPostState::Unknown("SELF_ONLY".into()),
			),
			(
				json!({
					"status": "PUBLISH_COMPLETE",
					"publicaly_available_post_id": [7_300_000_000_000_000_001_u64],
				}),
				everyone,
				SocialPostState::Published { url: None },
			),
			(
				json!({
					"status": "FAILED", "publicaly_available_post_id": [],
					"fail_reason": "picture_size_check_failed",
					"uploaded_bytes": 10000,
				}),
				everyone,
				SocialPostState::Rejected("picture_size_check_failed".into()),
			),
			(
				json!({"status": "SEND_TO_USER_INBOX"}),
				everyone,
				SocialPostState::Unknown("SEND_TO_USER_INBOX".into()),
			),
		] {
			state(status, visibility).xpect_eq(expected);
		}
	}

	/// A caption is listed cut short, and an empty one is nobody's.
	#[beet::test]
	fn knows_a_caption_cut_short() {
		let video = |description: &str| {
			serde_json::from_value::<Video>(json!({
				"id": "1", "create_time": 1, "video_description": description,
			}))
			.unwrap()
		};
		let caption = "What we sowed ".repeat(20);
		let cut = caption.chars().take(150).collect::<String>();
		video(&cut).says(&caption).xpect_true();
		video(&format!("{}...", &cut[..147]))
			.says(&caption)
			.xpect_true();
		video("What we sowed").says(&caption).xpect_false();
		video("Week 1.").says("Week 12.").xpect_false();
		video("").says("").xpect_false();
	}
}
