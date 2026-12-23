//! What a Page's edges take and answer.
use crate::graph::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// What `POST /{page-id}/feed` takes
/// ([Page feed](https://developers.facebook.com/docs/graph-api/reference/page/feed/#publish)).
#[derive(Default, Serialize)]
pub(super) struct NewFeedPost {
	#[serde(skip_serializing_if = "String::is_empty")]
	pub message: String,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub link: Option<String>,
	#[serde(skip_serializing_if = "Vec::is_empty")]
	pub attached_media: Vec<AttachedMedia>,
	/// `false` for one that waits, and left out for one that does not.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub published: Option<bool>,
	/// Unix seconds.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub scheduled_publish_time: Option<i64>,
	/// Needed of a scheduled post with photos alone.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub unpublished_content_type: Option<&'static str>,
}

/// A photo uploaded before.
#[derive(Serialize)]
pub(super) struct AttachedMedia {
	pub media_fbid: SmolStr,
}

/// What each edge that makes something answers.
#[derive(Deserialize)]
pub(super) struct Made {
	pub id: SmolStr,
}

/// The fields asked for of a
/// [Page post](https://developers.facebook.com/docs/graph-api/reference/page-post/).
#[derive(Deserialize)]
pub(super) struct PagePost {
	id: SmolStr,
	/// Absent where it says nothing, ie a photo alone.
	#[serde(default)]
	message: String,
	#[serde(deserialize_with = "GraphTime::deserialize")]
	created_time: Timestamp,
	permalink_url: Option<Url>,
}

impl PagePost {
	pub const FIELDS: &'static str = "id,message,created_time,permalink_url";

	pub fn entry(self) -> Result<SocialPostEntry> {
		SocialPostEntry {
			id: SocialPostId::parse(&self.id)?,
			text: self.message,
			published_at: self.created_time,
			url: self.permalink_url,
		}
		.xok()
	}
}

/// How far a Page post is, of the same reference.
#[derive(Deserialize)]
pub(super) struct PagePostStatus {
	/// Whether a scheduled post went out, and `true` for any other.
	is_published: bool,
	/// Unix seconds, a float by the reference.
	scheduled_publish_time: Option<f64>,
	permalink_url: Option<Url>,
}

impl PagePostStatus {
	pub const FIELDS: &'static str =
		"is_published,scheduled_publish_time,permalink_url";

	pub fn state(self) -> SocialPostState {
		match (self.is_published, self.scheduled_publish_time) {
			(true, _) => SocialPostState::Published {
				url: self.permalink_url,
			},
			(false, Some(secs)) => {
				SocialPostState::Scheduled(Timestamp::from_secs(secs as i64))
			}
			(false, None) => SocialPostState::Unknown("unpublished".into()),
		}
	}
}

/// How far a video is.
#[derive(Deserialize)]
pub(super) struct VideoNode {
	status: VideoStatus,
}

/// By
/// [Get the upload status](https://developers.facebook.com/documentation/video-api/guides/reels-publishing),
/// which names more states than the reference of
/// [`VideoStatus`](https://developers.facebook.com/docs/graph-api/reference/video-status/).
#[derive(Deserialize)]
struct VideoStatus {
	/// `ready`, `processing`, `uploading`, `upload_complete`, `upload_failed`,
	/// `expired` or `error`.
	video_status: SmolStr,
	processing_phase: Option<VideoPhase>,
	publishing_phase: Option<VideoPhase>,
}

#[derive(Deserialize)]
struct VideoPhase {
	/// `not_started`, `in_progress`, `error`, or done: `completed` in the
	/// guide's table and `complete` in its samples.
	#[serde(default)]
	status: SmolStr,
	error: Option<VideoPhaseError>,
	/// Of publishing alone: `draft`, `scheduled`, `published` or `error`.
	publish_status: Option<SmolStr>,
	/// Of publishing alone, unix seconds, when it went or goes out.
	publish_time: Option<i64>,
}

#[derive(Deserialize)]
struct VideoPhaseError {
	message: SmolStr,
}

impl VideoPhase {
	/// How far publishing is, of a video that is ready.
	fn published(self) -> SocialPostState {
		let is_done = matches!(self.status.as_str(), "complete" | "completed");
		match (self.publish_status.as_deref(), self.publish_time) {
			(Some("scheduled"), Some(secs)) => {
				SocialPostState::Scheduled(Timestamp::from_secs(secs))
			}
			(Some("published"), _) => SocialPostState::Published { url: None },
			(None, _) if is_done => SocialPostState::Published { url: None },
			_ => SocialPostState::Unknown("ready, and not published".into()),
		}
	}
}

impl VideoNode {
	pub const FIELDS: &'static str = "status";

	pub fn state(self) -> SocialPostState {
		let VideoStatus {
			video_status,
			processing_phase,
			publishing_phase,
		} = self.status;
		let mut publishing = publishing_phase;
		// an error may be told while the whole is still `processing`
		let error =
			processing_phase.and_then(|phase| phase.error).or_else(|| {
				publishing.as_mut().and_then(|phase| phase.error.take())
			});
		if let Some(error) = error {
			return SocialPostState::Rejected(error.message);
		}
		match video_status.as_str() {
			"processing" | "uploading" | "upload_complete" => {
				SocialPostState::Processing
			}
			"error" => {
				SocialPostState::Rejected("the video did not process".into())
			}
			"upload_failed" => {
				SocialPostState::Rejected("the video did not upload".into())
			}
			"expired" => {
				SocialPostState::Rejected("the video has expired".into())
			}
			// a status with no phases is the whole of what is told
			"ready" => publishing.map_or(
				SocialPostState::Published { url: None },
				VideoPhase::published,
			),
			_ => SocialPostState::Unknown(video_status),
		}
	}
}

/// What each phase of a chunked upload answers
/// ([Page videos](https://developers.facebook.com/docs/graph-api/reference/page/videos/#return-type)).
#[derive(Deserialize)]
pub(super) struct UploadStarted {
	pub upload_session_id: SmolStr,
	pub video_id: SmolStr,
	#[serde(flatten)]
	pub next: UploadRange,
}

/// The bytes the upload wants next, its ends equal once it has them all.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(super) struct UploadRange {
	/// Digits, a numeric string by the reference.
	start_offset: SmolStr,
	end_offset: SmolStr,
}

#[derive(Deserialize)]
pub(super) struct UploadDone {
	pub success: bool,
}

impl UploadRange {
	/// The bytes of a file of `size` it names, `None` once there are none.
	///
	/// # Errors
	/// Errors where it is no range of the file, which would be asked for
	/// forever.
	pub fn of(&self, size: usize) -> Result<Option<core::ops::Range<usize>>> {
		let start = self.start_offset.parse::<usize>()?;
		let end = self.end_offset.parse::<usize>()?;
		match start == end {
			true => None.xok(),
			false if start < end && end <= size => Some(start..end).xok(),
			false => bevybail!(
				"Facebook asked for bytes {start} to {end} of a video of {size}"
			),
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::json;

	/// As each is written in the documentation, the trailing commas mended.
	#[beet::test]
	fn reads_how_far_a_video_is() {
		let state = |status| {
			serde_json::from_value::<VideoNode>(json!({ "status": status }))
				.unwrap()
				.state()
		};
		state(json!({
			"video_status": "processing",
			"uploading_phase": {"status": "complete"},
			"processing_phase": {"status": "not_started", "error": {
				"message": "Resolution too low. Video must have a minimum resolution of 540p.",
			}},
			"publishing_phase": {"status": "not_started"},
		}))
		.xpect_eq(SocialPostState::Rejected(
			"Resolution too low. Video must have a minimum resolution of 540p."
				.into(),
		));
		state(json!({
			"video_status": "processing",
			"uploading_phase": {
				"status": "in_progress", "bytes_transfered": 50002,
			},
			"processing_phase": {"status": "not_started"},
			"publishing_phase": {"status": "not_started"},
		}))
		.xpect_eq(SocialPostState::Processing);
		// a status with no phases, as its own reference has it
		state(json!({"video_status": "ready"}))
			.xpect_eq(SocialPostState::Published { url: None });
		matches!(
			state(json!({"video_status": "error"})),
			SocialPostState::Rejected(_)
		)
		.xpect_true();
		matches!(
			state(json!({
				"video_status": "ready",
				"publishing_phase": {"status": "not_started"},
			})),
			SocialPostState::Unknown(_)
		)
		.xpect_true();
		// done, by either spelling
		for status in ["complete", "completed"] {
			state(json!({
				"video_status": "ready",
				"publishing_phase": {"status": status},
			}))
			.xpect_eq(SocialPostState::Published { url: None });
		}
		state(json!({
			"video_status": "ready",
			"publishing_phase": {
				"status": "not_started",
				"publish_status": "scheduled",
				"publish_time": 1_700_000_000,
			},
		}))
		.xpect_eq(SocialPostState::Scheduled(Timestamp::from_secs(
			1_700_000_000,
		)));
		for status in ["uploading", "upload_complete"] {
			state(json!({ "video_status": status }))
				.xpect_eq(SocialPostState::Processing);
		}
		for status in ["upload_failed", "expired"] {
			matches!(
				state(json!({ "video_status": status })),
				SocialPostState::Rejected(_)
			)
			.xpect_true();
		}
		state(json!({
			"video_status": "ready",
			"publishing_phase": {
				"status": "error",
				"error": {"message": "Publishing failed."},
			},
		}))
		.xpect_eq(SocialPostState::Rejected("Publishing failed.".into()));
	}

	#[beet::test]
	fn wants_only_bytes_there_are() {
		let range = |start: &str, end: &str| {
			UploadRange {
				start_offset: start.into(),
				end_offset: end.into(),
			}
			.of(10)
		};
		range("0", "10").unwrap().xpect_eq(Some(0..10));
		range("10", "10").unwrap().xpect_none();
		range("4", "2").unwrap_err();
		range("0", "11").unwrap_err();
	}
}
