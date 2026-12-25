//! What a platform is sent and answers, of what is read
//! ([Video](https://docs.joinpeertube.org/api-rest-reference/api/models/video.html)
//! and the pages it links), every field being optional there.
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// A number and what it means in the platform's words.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Constant {
	pub id: Option<u32>,
	pub label: SmolStr,
}

/// Who sees a video, by
/// [VideoPrivacySet](https://docs.joinpeertube.org/api-rest-reference/api/models/videoprivacyset.html).
pub(crate) struct Privacy;

impl Privacy {
	pub const PUBLIC: u32 = 1;
	pub const PRIVATE: u32 = 3;
}

/// A page of any listing.
#[derive(Deserialize)]
pub(crate) struct PeerTubePage<T> {
	/// How many there are over all its pages.
	pub total: usize,
	pub data: Vec<T>,
}

/// A channel, of what an upload needs.
#[derive(Deserialize)]
pub(crate) struct Channel {
	pub id: u64,
}

/// What the platform says of itself, of what an upload needs.
#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct ServerConfig {
	client: ClientConfig,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct ClientConfig {
	videos: ClientVideosConfig,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct ClientVideosConfig {
	resumable_upload: PieceConfig,
}

/// How large a piece of an upload may be in bytes, 0 being no limit.
#[derive(Debug, Default, Clone, Copy, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct PieceConfig {
	min_chunk_size: usize,
	max_chunk_size: usize,
}

impl ServerConfig {
	pub fn pieces(&self) -> PieceConfig { self.client.videos.resumable_upload }
}

impl PieceConfig {
	/// The size of a piece where the platform leaves it to its uploader.
	const USUAL: usize = 4 * 1024 * 1024;
	/// The most pieces of one file.
	const MOST: usize = 10_000;

	/// The size of each piece of `total` bytes but the last, by
	/// [Send chunk](https://docs.joinpeertube.org/api-rest-reference/api/video.html#operation-api-v1-videos-upload-resumable-put).
	pub fn size(&self, total: usize) -> usize {
		let least = self.min_chunk_size.max(total.div_ceil(Self::MOST)).max(1);
		let most = match self.max_chunk_size {
			0 => usize::MAX,
			most => most,
		};
		Self::USUAL.min(most).max(least)
	}
}

/// A video to be made, by
/// [VideoUploadRequestResumable](https://docs.joinpeertube.org/api-rest-reference/api/models/videouploadrequestresumable.html).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NewVideo {
	pub name: String,
	pub channel_id: u64,
	pub filename: SmolStr,
	#[serde(skip_serializing_if = "Option::is_none")]
	description: Option<String>,
	privacy: u32,
	/// Nobody sees it before it plays, "the video may be unplayable during the
	/// transcoding process"
	/// ([Publish a video](https://docs.joinpeertube.org/use/create-upload-video)).
	wait_transcoding: bool,
	#[serde(skip_serializing_if = "Option::is_none")]
	schedule_update: Option<NewSchedule>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct NewSchedule {
	privacy: u32,
	update_at: String,
}

impl NewVideo {
	/// One everybody sees from `time` on.
	pub fn new(
		name: &str,
		description: &str,
		channel_id: u64,
		filename: SmolStr,
		time: PublishTime,
	) -> Self {
		let (privacy, schedule_update) = match time {
			PublishTime::Now => (Privacy::PUBLIC, None),
			PublishTime::At(at) => (
				Privacy::PRIVATE,
				Some(NewSchedule {
					privacy: Privacy::PUBLIC,
					update_at: at.format_iso8601(),
				}),
			),
		};
		Self {
			name: name.into(),
			channel_id,
			filename,
			description: (!description.is_empty()).then(|| description.into()),
			privacy,
			wait_transcoding: true,
			schedule_update,
		}
	}
}

/// What the last piece of an upload is answered.
#[derive(Deserialize)]
pub(crate) struct Uploaded {
	pub video: UploadedVideo,
}

#[derive(Deserialize)]
pub(crate) struct UploadedVideo {
	pub uuid: SmolStr,
}

/// The file a video was made of, as its owner sees it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VideoSource {
	pub input_filename: Option<SmolStr>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Video {
	/// Known by it on every platform.
	pub uuid: SmolStr,
	#[serde(default)]
	pub name: String,
	/// Of 250 characters at most.
	truncated_description: Option<String>,
	/// When it was "ready for playback".
	published_at: Option<String>,
	/// Where it is watched.
	url: Option<String>,
	#[serde(default)]
	privacy: Constant,
	#[serde(default)]
	state: Constant,
	scheduled_update: Option<ScheduledUpdate>,
	/// Whether a moderator, or the platform's own rule, keeps it from others.
	blacklisted: Option<bool>,
	blacklisted_reason: Option<SmolStr>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ScheduledUpdate {
	privacy: Option<u32>,
	update_at: String,
}

impl Video {
	pub fn state(&self) -> SocialPostState {
		// 1. what became of it, by
		// https://docs.joinpeertube.org/api-rest-reference/api/models/videostateconstant.html
		if self.blacklisted == Some(true) {
			return match self.blacklisted_reason.as_deref() {
				Some(reason) => format!("blocked by the platform: {reason}"),
				None => "blocked by the platform, for good or until a \
					moderator has seen it"
					.into(),
			}
			.xmap(|why| SocialPostState::Rejected(why.into()));
		}
		let state = self.state.id;
		if matches!(state, Some(7 | 8 | 11 | 12 | 14 | 15)) {
			return SocialPostState::Rejected(self.state.label.clone());
		}
		// 2. who sees it, and from when
		let public_at = self
			.scheduled_update
			.as_ref()
			.filter(|update| update.privacy == Some(Privacy::PUBLIC))
			.and_then(|update| Timestamp::parse_rfc3339(&update.update_at));
		match (self.privacy.id, public_at) {
			(Some(Privacy::PUBLIC), _) => {}
			(_, Some(at)) => return SocialPostState::Scheduled(at),
			_ => return SocialPostState::Unknown(self.privacy.label.clone()),
		}
		// 3. whether it can be watched yet
		match state {
			Some(1) => SocialPostState::Published { url: self.url() },
			Some(2 | 3 | 6 | 9 | 10 | 13) => SocialPostState::Processing,
			_ => SocialPostState::Unknown(self.state.label.clone()),
		}
	}

	fn url(&self) -> Option<Url> {
		self.url.as_deref().and_then(|url| Url::parse(url).ok())
	}

	/// `None` for one not everybody may see.
	pub fn entry(self) -> Result<Option<SocialPostEntry>> {
		if self.privacy.id != Some(Privacy::PUBLIC)
			|| self.blacklisted == Some(true)
		{
			return None.xok();
		}
		let published = self.published_at.as_deref().unwrap_or_default();
		SocialPostEntry {
			id: SocialPostId::parse(&self.uuid)?,
			url: self.url(),
			published_at: Timestamp::parse_rfc3339(published)
				.ok_or_else(|| bevyhow!("`{published}` is no time"))?,
			text: self
				.truncated_description
				.filter(|text| !text.is_empty())
				.unwrap_or(self.name),
		}
		.xsome()
		.xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::json;

	/// Whatever a platform says of a video, by the constants of its reference.
	#[beet::test]
	fn reads_what_became_of_a_video() {
		let url = "https://videos.example.org/w/2y84q2MQUMWPbiEcxNXMgC";
		let at = "2027-03-01T09:00:00.000Z";
		let video = |privacy: u32, state: u32, more: serde_json::Value| {
			let mut video = json!({
				"uuid": "9c9de5e8-0a1e-484a-b099-e80766180a6d", "url": url,
				"privacy": {"id": privacy, "label": format!("privacy {privacy}")},
				"state": {"id": state, "label": format!("state {state}")},
			});
			for (name, value) in more.as_object().unwrap() {
				video[name] = value.clone();
			}
			serde_json::from_value::<Video>(video).unwrap()
		};
		let waits = json!({"scheduledUpdate": {"privacy": 1, "updateAt": at}});
		let scheduled =
			SocialPostState::Scheduled(Timestamp::parse_rfc3339(at).unwrap());
		for (privacy, state, more, expected) in [
			(1, 1, json!({}), SocialPostState::Published {
				url: Some(Url::parse(url).unwrap()),
			}),
			// null as much as absent
			(
				1,
				1,
				json!({
					"url": null, "scheduledUpdate": null, "blacklisted": null,
					"blacklistedReason": null, "publishedAt": null,
					"truncatedDescription": null,
				}),
				SocialPostState::Published { url: None },
			),
			(1, 2, json!({}), SocialPostState::Processing),
			(1, 13, json!({}), SocialPostState::Processing),
			(1, 5, json!({}), SocialPostState::Unknown("state 5".into())),
			(
				1,
				99,
				json!({}),
				SocialPostState::Unknown("state 99".into()),
			),
			(1, 7, json!({}), SocialPostState::Rejected("state 7".into())),
			(3, 1, waits.clone(), scheduled.clone()),
			(3, 2, waits.clone(), scheduled),
			(3, 7, waits, SocialPostState::Rejected("state 7".into())),
			(
				3,
				1,
				json!({}),
				SocialPostState::Unknown("privacy 3".into()),
			),
			// out for the platform's own members alone
			(
				3,
				1,
				json!({"scheduledUpdate": {"privacy": 4, "updateAt": at}}),
				SocialPostState::Unknown("privacy 3".into()),
			),
			(
				1,
				1,
				json!({"blacklisted": true, "blacklistedReason": "Not yours"}),
				SocialPostState::Rejected(
					"blocked by the platform: Not yours".into(),
				),
			),
		] {
			video(privacy, state, more).state().xpect_eq(expected);
		}
	}

	#[beet::test]
	fn sizes_pieces_as_the_platform_allows() {
		let size = |min_chunk_size, max_chunk_size, total| {
			PieceConfig {
				min_chunk_size,
				max_chunk_size,
			}
			.size(total)
		};
		const USUAL: usize = PieceConfig::USUAL;
		size(0, 0, 100).xpect_eq(USUAL);
		size(0, 1_000, 100).xpect_eq(1_000);
		size(2 * USUAL, 0, 100).xpect_eq(2 * USUAL);
		// no file is of more than 10,000
		size(0, 1_000, 20_000_001).xpect_eq(2_001);
	}
}
