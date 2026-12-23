//! What the API takes and answers
//! ([Post schema](https://learn.microsoft.com/en-us/linkedin/marketing/community-management/shares/post-api-schema)).
use crate::little_text::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Who signed in, by OpenID Connect.
#[derive(Deserialize)]
pub(crate) struct Member {
	pub sub: SmolStr,
	pub name: Option<SmolStr>,
}

// ---- a post that is made ----

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NewPost {
	author: SmolStr,
	commentary: String,
	visibility: &'static str,
	distribution: NewDistribution,
	#[serde(skip_serializing_if = "Option::is_none")]
	content: Option<NewContent>,
	lifecycle_state: &'static str,
	is_reshare_disabled_by_author: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct NewDistribution {
	feed_distribution: &'static str,
	target_entities: [(); 0],
	third_party_distribution_channels: [(); 0],
}

/// What a post holds, under the name of its kind.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum NewContent {
	Article { source: String, title: SmolStr },
	Media(NewMedia),
	MultiImage { images: Vec<NewMedia> },
}

/// A file uploaded before.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NewMedia {
	pub id: SmolStr,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub title: Option<SmolStr>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub alt_text: Option<String>,
}

impl NewPost {
	/// `text` by `author`, for everybody and at once.
	pub fn new(
		author: SmolStr,
		text: &str,
		content: Option<NewContent>,
	) -> Self {
		Self {
			author,
			commentary: LittleText::write(text),
			visibility: "PUBLIC",
			distribution: NewDistribution {
				feed_distribution: "MAIN_FEED",
				target_entities: [],
				third_party_distribution_channels: [],
			},
			content,
			lifecycle_state: "PUBLISHED",
			is_reshare_disabled_by_author: false,
		}
	}
}

// ---- a post that is read ----

#[derive(Deserialize)]
pub(crate) struct PostPage {
	elements: Vec<LinkedInPost>,
	#[serde(default)]
	paging: Paging,
}

#[derive(Default, Deserialize)]
struct Paging {
	#[serde(default)]
	links: Vec<PageLink>,
}

#[derive(Deserialize)]
struct PageLink {
	rel: SmolStr,
	href: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LinkedInPost {
	id: SmolStr,
	#[serde(default)]
	commentary: String,
	lifecycle_state: LifecycleState,
	#[serde(default)]
	lifecycle_state_info: LifecycleStateInfo,
	#[serde(default)]
	distribution: Distribution,
	/// Milliseconds, absent until it is published.
	published_at: Option<i64>,
	created_at: i64,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Distribution {
	#[serde(default)]
	feed_distribution: SmolStr,
}

#[derive(Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
enum LifecycleState {
	Draft,
	Published,
	/// Also `PROCESSING`, as
	/// [Get Posts by URN](https://learn.microsoft.com/en-us/linkedin/marketing/community-management/shares/posts-api#get-posts-by-urn)
	/// calls it.
	#[serde(alias = "PROCESSING")]
	PublishRequested,
	PublishFailed,
	#[serde(other)]
	Other,
}

/// What a post waits on or failed by.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LifecycleStateInfo {
	content_status: Option<SmolStr>,
	review_status: Option<SmolStr>,
}

impl PostPage {
	/// The posts of the page that are public, an advertisement's own being in
	/// no feed. "Receive less than the `count` number of results in a page,
	/// when there are more posts available", so the link alone says whether
	/// there is another.
	pub fn paged(self) -> Result<Paged<SocialPostEntry>> {
		let next = self
			.paging
			.links
			.iter()
			.find(|link| link.rel == "next")
			.and_then(|link| {
				Url::coerce(&link.href)
					.get_param("start")
					.map(PageCursor::new)
			});
		let mut items = self
			.elements
			.into_iter()
			.filter(|post| post.distribution.feed_distribution != "NONE")
			.map(LinkedInPost::entry)
			.collect::<Result<Vec<_>>>()?;
		// one that was processed for long is published after the next is made
		items.sort_by_key(|item| core::cmp::Reverse(item.published_at));
		Paged { items, next }.xok()
	}
}

impl LinkedInPost {
	/// Where a post is seen.
	pub fn url(id: &str) -> Result<Url> {
		Url::parse(format!("https://www.linkedin.com/feed/update/{id}/"))
	}

	fn entry(self) -> Result<SocialPostEntry> {
		SocialPostEntry {
			id: SocialPostId::parse(&self.id)?,
			text: LittleText::read(&self.commentary),
			published_at: Timestamp::from_millis(
				self.published_at.unwrap_or(self.created_at),
			),
			url: Some(Self::url(&self.id)?),
		}
		.xok()
	}

	pub fn state(self) -> Result<SocialPostState> {
		match self.lifecycle_state {
			LifecycleState::Published => SocialPostState::Published {
				url: Some(Self::url(&self.id)?),
			},
			LifecycleState::PublishRequested => SocialPostState::Processing,
			LifecycleState::PublishFailed => {
				let LifecycleStateInfo {
					content_status,
					review_status,
				} = self.lifecycle_state_info;
				let failed = |status: Option<SmolStr>| {
					status.is_some_and(|status| status == "FAILED")
				};
				let said = match (failed(content_status), failed(review_status))
				{
					(true, _) => "LinkedIn could not process what it holds",
					(_, true) => "it did not pass LinkedIn's review",
					_ => "LinkedIn did not publish it, and does not say why",
				};
				SocialPostState::Rejected(said.into())
			}
			LifecycleState::Draft => {
				SocialPostState::Unknown("it is a draft".into())
			}
			LifecycleState::Other => SocialPostState::Unknown(
				"LinkedIn gives it a state unknown here".into(),
			),
		}
		.xok()
	}
}

// ---- files ----

/// The wrapper every action answers in.
#[derive(Deserialize)]
pub(crate) struct Acted<T> {
	pub value: T,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct InitializeUpload<T> {
	pub initialize_upload_request: T,
}

#[derive(Serialize)]
pub(crate) struct NewImage<'a> {
	pub owner: &'a str,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ImageUpload {
	pub upload_url: Url,
	pub image: SmolStr,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NewVideo<'a> {
	pub owner: &'a str,
	pub file_size_bytes: usize,
	pub upload_captions: bool,
	pub upload_thumbnail: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VideoUpload {
	pub video: SmolStr,
	#[serde(default)]
	pub upload_token: SmolStr,
	pub upload_instructions: Vec<UploadInstruction>,
}

/// A part of a video, both ends within it, the last given as if it were whole.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UploadInstruction {
	pub upload_url: Url,
	pub first_byte: usize,
	pub last_byte: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FinalizeUpload<'a> {
	pub finalize_upload_request: VideoParts<'a>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VideoParts<'a> {
	pub video: &'a str,
	pub upload_token: &'a str,
	pub uploaded_part_ids: Vec<SmolStr>,
}

/// How far an image or a video is.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MediaFile {
	pub status: MediaStatus,
	pub processing_failure_reason: Option<SmolStr>,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub(crate) enum MediaStatus {
	Available,
	ProcessingFailed,
	/// `PROCESSING`, `WAITING_UPLOAD` or any other.
	#[serde(other)]
	Processing,
}
