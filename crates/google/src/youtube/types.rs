//! What YouTube answers, of what is read
//! ([Videos](https://developers.google.com/youtube/v3/docs/videos),
//! [PlaylistItems](https://developers.google.com/youtube/v3/docs/playlistItems)).
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// A page of any listing, an empty one leaving its items out.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct YouTubePage<T> {
	#[serde(default = "Vec::new")]
	pub items: Vec<T>,
	pub next_page_token: Option<SmolStr>,
}

/// A video to be made, sent before its file is.
#[derive(Serialize)]
pub(super) struct NewVideo {
	snippet: NewVideoSnippet,
	status: NewVideoStatus,
}

#[derive(Serialize)]
struct NewVideoSnippet {
	title: String,
	description: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct NewVideoStatus {
	privacy_status: &'static str,
	#[serde(skip_serializing_if = "Option::is_none")]
	publish_at: Option<String>,
}

impl NewVideo {
	/// The parts it sets, which are those answered too.
	pub const PARTS: &'static str = "snippet,status";

	/// One to come out at `time`, private until then as "It can be set only if
	/// the privacy status of the video is private" has it.
	pub fn new(title: &str, description: &str, time: PublishTime) -> Self {
		let (privacy_status, publish_at) = match time {
			PublishTime::Now => ("public", None),
			PublishTime::At(at) => ("private", Some(at.format_iso8601())),
		};
		Self {
			snippet: NewVideoSnippet {
				title: title.into(),
				description: description.into(),
			},
			status: NewVideoStatus {
				privacy_status,
				publish_at,
			},
		}
	}
}

#[derive(Deserialize)]
pub(super) struct Video {
	pub id: SmolStr,
	status: VideoStatus,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct VideoStatus {
	upload_status: SmolStr,
	privacy_status: SmolStr,
	publish_at: Option<String>,
	/// Why it "failed to upload".
	failure_reason: Option<SmolStr>,
	/// Why "YouTube rejected" it.
	rejection_reason: Option<SmolStr>,
}

impl Video {
	pub fn state(&self) -> SocialPostState {
		let status = &self.status;
		let why = |verb: &str, reason: &Option<SmolStr>| {
			let reason = reason.as_deref().unwrap_or("no reason given");
			SocialPostState::Rejected(format!("{verb}: {reason}").into())
		};
		// 1. what became of the file
		match status.upload_status.as_str() {
			"rejected" => return why("rejected", &status.rejection_reason),
			"failed" => return why("failed", &status.failure_reason),
			"uploaded" | "processed" => {}
			other => return SocialPostState::Unknown(other.into()),
		}
		// 2. who sees it, one that waits being private
		let publish_at = status
			.publish_at
			.as_deref()
			.and_then(Timestamp::parse_iso8601);
		match (status.privacy_status.as_str(), publish_at) {
			("private", Some(at)) => SocialPostState::Scheduled(at),
			("public", _) if status.upload_status == "uploaded" => {
				SocialPostState::Processing
			}
			("public", _) => SocialPostState::Published {
				url: Some(Self::url(&self.id)),
			},
			(privacy, _) => SocialPostState::Unknown(privacy.into()),
		}
	}

	/// Where a video is watched.
	fn url(id: &str) -> Url {
		Url::coerce("https://www.youtube.com/watch").with_param("v", id)
	}
}

/// The account's own channel.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Channel {
	pub content_details: ChannelContent,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ChannelContent {
	pub related_playlists: RelatedPlaylists,
}

#[derive(Deserialize)]
pub(super) struct RelatedPlaylists {
	/// The playlist holding every video of the channel's.
	pub uploads: SmolStr,
}

/// A video as a playlist holds it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PlaylistItem {
	snippet: PlaylistItemSnippet,
	content_details: PlaylistItemContent,
	status: PlaylistItemStatus,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlaylistItemSnippet {
	published_at: String,
	#[serde(default)]
	description: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlaylistItemContent {
	video_id: SmolStr,
	/// When it became public, where the one above is when it joined the
	/// playlist.
	video_published_at: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlaylistItemStatus {
	#[serde(default)]
	privacy_status: SmolStr,
}

impl PlaylistItem {
	pub const PARTS: &'static str = "snippet,contentDetails,status";

	/// `None` for one not everybody may see.
	pub fn entry(self) -> Result<Option<SocialPostEntry>> {
		if self.status.privacy_status != "public" {
			return None.xok();
		}
		let time = self
			.content_details
			.video_published_at
			.unwrap_or(self.snippet.published_at);
		let id = self.content_details.video_id;
		SocialPostEntry {
			url: Some(Video::url(&id)),
			id: SocialPostId::parse(&id)?,
			text: self.snippet.description,
			published_at: Timestamp::parse_iso8601(&time)
				.ok_or_else(|| bevyhow!("`{time}` is no time"))?,
		}
		.xsome()
		.xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::json;

	/// Whatever YouTube says of a video, by the enums of its reference.
	#[beet::test]
	fn reads_what_became_of_a_video() {
		let state = |status: serde_json::Value| {
			serde_json::from_value::<Video>(json!({
				"id": "aQ7dK2", "status": status,
			}))
			.unwrap()
			.state()
		};
		let at = "2027-03-01T09:00:00Z";
		for (status, expected) in [
			(
				json!({"uploadStatus": "uploaded", "privacyStatus": "public"}),
				SocialPostState::Processing,
			),
			(
				json!({"uploadStatus": "processed", "privacyStatus": "public"}),
				SocialPostState::Published {
					url: Some(Url::coerce(
						"https://www.youtube.com/watch?v=aQ7dK2",
					)),
				},
			),
			(
				json!({
					"uploadStatus": "uploaded", "privacyStatus": "private",
					"publishAt": at,
				}),
				SocialPostState::Scheduled(
					Timestamp::parse_iso8601(at).unwrap(),
				),
			),
			(
				json!({
					"uploadStatus": "processed", "privacyStatus": "unlisted",
				}),
				SocialPostState::Unknown("unlisted".into()),
			),
			(
				json!({
					"uploadStatus": "rejected", "privacyStatus": "public",
					"rejectionReason": "copyright",
				}),
				SocialPostState::Rejected("rejected: copyright".into()),
			),
			(
				json!({
					"uploadStatus": "failed", "privacyStatus": "private",
					"publishAt": at, "failureReason": "codec",
				}),
				SocialPostState::Rejected("failed: codec".into()),
			),
		] {
			state(status).xpect_eq(expected);
		}
	}
}
