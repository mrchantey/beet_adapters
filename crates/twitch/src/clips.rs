//! What was kept of a stream: its videos, the clips cut from it and the places
//! marked in it.
use crate::prelude::*;
use beet::exports::futures_lite::StreamExt;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// The videos of a channel, the latest first.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TwitchVideos(
	/// What its address ends with, ie `beetmania`, the account's own by
	/// default.
	#[param]
	channel: Option<SmolStr>,
	/// Only `archive`, ie past streams, `highlight` or `upload`.
	#[param]
	kind: Option<SmolStr>,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let channel = channel.as_deref().map(TwitchLogin::parse).transpose()?;
	let kind = kind.as_deref().map(TwitchVideoKind::parse).transpose()?;
	let videos = ProductMount::own_of::<TwitchClient>(&cx.caller)
		.await?
		.videos(channel.as_ref(), kind, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &videos)
}

/// The clips cut from a channel's streams, the most watched first, a thousand
/// or so at the most.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TwitchClips(
	/// What its address ends with, ie `beetmania`, the account's own by
	/// default.
	#[param]
	channel: Option<SmolStr>,
	/// Those cut after this, ie `2026-12-24`.
	#[param]
	since: Option<PrecisionDate>,
	/// Those cut before this, now by default, which takes a `since`.
	#[param]
	until: Option<PrecisionDate>,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let channel = channel.as_deref().map(TwitchLogin::parse).transpose()?;
	let cut = match (since, until) {
		(Some(since), until) => {
			let until = until.map(|until| until.timestamp()).transpose()?;
			Some((since.timestamp()?, until.unwrap_or_else(Timestamp::now)))
		}
		(None, Some(_)) => bevybail!("give a `since` beside the `until`"),
		(None, None) => None,
	};
	let clips = ProductMount::own_of::<TwitchClient>(&cx.caller)
		.await?
		.clips(channel.as_ref(), cut, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &clips)
}

/// One clip, `null` where there is none, ie while Twitch still makes it.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TwitchGetClip(
	#[param] clip: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let clip = ProductMount::own_of::<TwitchClient>(&cx.caller)
		.await?
		.clip(&clip)
		.await?;
	MediaBytes::serialize(MediaType::Json, &clip)
}

/// Clip what a live channel has just shown, for anybody to watch.
///
/// Twitch goes on to make it, which `twitch/clip` tells the end of. One that is
/// not there a minute later failed.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TwitchCreateClip(
	/// What its address ends with, ie `beetmania`, the account's own by
	/// default.
	#[param]
	channel: Option<SmolStr>,
	/// Twitch gives it one where this is left out.
	#[param]
	title: Option<String>,
	/// How long it is, from `5s` to `60s`, `30s` by default.
	#[param]
	length: Option<Duration>,
	/// Names this act, so asking again clips once. Minted where left out.
	#[param]
	token: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let client = ProductMount::own_of::<TwitchClient>(&cx.caller).await?;
	let clip = client
		.create_clip(
			&client.receipts(&cx.caller),
			TwitchClipCut {
				channel: channel
					.as_deref()
					.map(TwitchLogin::parse)
					.transpose()?,
				title,
				length: length.unwrap_or(TwitchClipCut::LENGTH),
			},
			token.map_or_else(CallToken::mint, CallToken::new),
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &clip)
}

/// The places marked in a video, or in the last stream of the user's own
/// channel.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TwitchMarkers(
	/// The `id` of one, as `twitch/videos` has it.
	#[param]
	video: Option<SmolStr>,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let markers = ProductMount::own_of::<TwitchClient>(&cx.caller)
		.await?
		.markers(video.as_deref(), page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &markers)
}

/// Mark this moment of the user's own stream, to find it in the video later.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TwitchMarkStream(
	/// What it is marked for, in 140 characters at the most.
	#[param]
	about: Option<String>,
	/// Names this act, so asking again marks once. Minted where left out.
	#[param]
	token: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let client = ProductMount::own_of::<TwitchClient>(&cx.caller).await?;
	let marker = client
		.mark_stream(
			&client.receipts(&cx.caller),
			about.unwrap_or_default(),
			token.map_or_else(CallToken::mint, CallToken::new),
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &marker)
}

/// Something a channel has to watch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TwitchVideo {
	pub id: SmolStr,
	pub url: Url,
	pub title: String,
	#[serde(alias = "description")]
	pub about: String,
	/// `archive`, `highlight`, `upload` or a kind added since.
	#[serde(alias = "type")]
	pub kind: SmolStr,
	#[serde(alias = "created_at", with = "beet::prelude::timestamp_iso8601")]
	pub created: Timestamp,
	/// As Twitch writes it, ie `1h0m5s`.
	#[serde(alias = "duration")]
	pub length: SmolStr,
	#[serde(alias = "view_count")]
	pub views: u64,
}

/// Which videos to list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TwitchVideoKind {
	/// Of a past stream.
	Archive,
	/// Cut from past streams by the channel's own.
	Highlight,
	/// Made elsewhere.
	Upload,
}

impl TwitchVideoKind {
	/// # Errors
	/// Errors where `kind` is none of the three.
	pub fn parse(kind: &str) -> Result<Self> {
		match kind {
			"archive" => Self::Archive,
			"highlight" => Self::Highlight,
			"upload" => Self::Upload,
			_ => bevybail!(
				"`{kind}` is none of `archive`, `highlight`, `upload`"
			),
		}
		.xok()
	}

	fn as_str(&self) -> &'static str {
		match self {
			Self::Archive => "archive",
			Self::Highlight => "highlight",
			Self::Upload => "upload",
		}
	}
}

/// A minute or less of a stream.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TwitchClip {
	pub id: SmolStr,
	pub url: Url,
	pub title: String,
	/// The name of the channel it is of.
	pub channel: SmolStr,
	/// The name of whoever cut it.
	pub creator: SmolStr,
	#[serde(with = "beet::prelude::timestamp_iso8601")]
	pub created: Timestamp,
	pub seconds: f64,
	pub views: u64,
}

/// <https://dev.twitch.tv/docs/api/reference/clips#get-clips>
#[derive(Deserialize)]
struct WireClip {
	id: SmolStr,
	url: Url,
	title: String,
	broadcaster_name: SmolStr,
	creator_name: SmolStr,
	#[serde(with = "beet::prelude::timestamp_iso8601")]
	created_at: Timestamp,
	duration: f64,
	view_count: u64,
}

impl From<WireClip> for TwitchClip {
	fn from(clip: WireClip) -> Self {
		Self {
			id: clip.id,
			url: clip.url,
			title: clip.title,
			channel: clip.broadcaster_name,
			creator: clip.creator_name,
			created: clip.created_at,
			seconds: clip.duration,
			views: clip.view_count,
		}
	}
}

/// What to clip.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TwitchClipCut {
	/// The user's own for `None`.
	pub channel: Option<TwitchLogin>,
	pub title: Option<String>,
	pub length: Duration,
}

impl TwitchClipCut {
	/// By [Create Clip](https://dev.twitch.tv/docs/api/reference/clips#create-clip).
	pub const LENGTH: Duration = Duration::from_secs(30);
	const SHORTEST: Duration = Duration::from_secs(5);
	const LONGEST: Duration = Duration::from_secs(60);

	/// In seconds and tenths of one, "a precision of 0.1".
	fn seconds(&self) -> Result<String> {
		if self.length < Self::SHORTEST || self.length > Self::LONGEST {
			bevybail!("a clip is of 5 to 60 seconds");
		}
		format!("{:.1}", self.length.as_secs_f64()).xok()
	}
}

/// A clip Twitch has yet to make.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TwitchNewClip {
	/// What `twitch/clip` finds it by, once it is made.
	pub id: SmolStr,
	/// Where its title and its part of the stream are changed, for a day.
	pub edit_url: SmolStr,
}

/// A place in a video, or in the stream it is made of.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TwitchMarker {
	pub id: SmolStr,
	#[serde(alias = "description", default)]
	pub about: String,
	#[serde(alias = "created_at", with = "beet::prelude::timestamp_iso8601")]
	pub created: Timestamp,
	/// How many seconds in.
	#[serde(alias = "position_seconds")]
	pub seconds: u64,
}

/// <https://dev.twitch.tv/docs/api/reference/streams#get-stream-markers>, by
/// whoever made them and then by video.
#[derive(Deserialize)]
struct WireMarked {
	videos: Vec<WireMarkedVideo>,
}

#[derive(Deserialize)]
struct WireMarkedVideo {
	markers: Vec<TwitchMarker>,
}

/// The line shown to whoever is asked to consent.
impl TwitchClient {
	pub(crate) async fn describe_create_clip(
		cx: ActionContext<Request>,
	) -> Result<String> {
		let channel = match Verb::find_argument(&cx.input, "channel")? {
			Some(channel) => TwitchLogin::parse(&channel)?.as_str().into(),
			None => {
				ProductMount::own_of::<Self>(&cx.caller)
					.await?
					.me()
					.await?
					.login
			}
		};
		let title = Verb::find_argument(&cx.input, "title")?;
		format!(
			"a clip of what `{channel}` is showing{}",
			title
				.map(|title| format!(", called `{title}`"))
				.unwrap_or_default()
		)
		.xok()
	}
}

impl TwitchClient {
	/// A page of a channel's videos, nothing where the request comes from
	/// somewhere Twitch shows none
	/// ([Get Videos](https://dev.twitch.tv/docs/api/reference/videos#get-videos)).
	pub async fn videos(
		&self,
		channel: Option<&TwitchLogin>,
		kind: Option<TwitchVideoKind>,
		page: Option<PageCursor>,
	) -> Result<Paged<TwitchVideo>> {
		let request = Request::get("videos")
			.with_param("user_id", &self.channel_id(channel).await?)
			.with_param("sort", "time")
			.with_param("type", kind.map_or("all", |kind| kind.as_str()));
		self.page("list videos", request, page.as_ref()).await
	}

	/// A page of the clips of a channel, cut between the two times where they
	/// are given
	/// ([Get Clips](https://dev.twitch.tv/docs/api/reference/clips#get-clips)).
	pub async fn clips(
		&self,
		channel: Option<&TwitchLogin>,
		cut: Option<(Timestamp, Timestamp)>,
		page: Option<PageCursor>,
	) -> Result<Paged<TwitchClip>> {
		let mut request = Request::get("clips")
			.with_param("broadcaster_id", &self.channel_id(channel).await?);
		if let Some((since, until)) = cut {
			// both, the second being a week after the first where it is not said
			request = request
				.with_param("started_at", &since.format_iso8601_secs())
				.with_param("ended_at", &until.format_iso8601_secs());
		}
		self.page::<WireClip>("list clips", request, page.as_ref())
			.await?
			.map(TwitchClip::from)
			.xok()
	}

	/// `None` where there is none, whether it was never made or is not yet.
	pub async fn clip(&self, id: &str) -> Result<Option<TwitchClip>> {
		let request = Request::get("clips").with_param("id", id);
		self.read::<WireClip>("get clip", request)
			.await?
			.data
			.into_iter()
			.next()
			.map(TwitchClip::from)
			.xok()
	}

	/// ([Create Clip](https://dev.twitch.tv/docs/api/reference/clips#create-clip))
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::NotFound`] where the channel is not live.
	pub fn create_clip(
		&self,
		receipts: &CallReceipts,
		cut: TwitchClipCut,
		token: CallToken,
	) -> Reply<TwitchNewClip> {
		let client = self.clone();
		let arguments = cut.clone();
		CallReceipts::once(
			Some(receipts),
			"twitch/create-clip",
			token,
			arguments,
			move |_| {
				Box::pin(async move {
					let length = cut.seconds()?;
					let channel =
						client.channel_id(cut.channel.as_ref()).await?;
					let mut request = Request::post("clips")
						.with_param("broadcaster_id", &channel)
						.with_param("duration", &length);
					if let Some(title) = &cut.title {
						request = request.with_param("title", title);
					}
					client
						.made("create clip", request, Resend::Once {
							look: "look for it in `twitch/clips`",
						})
						.await
				})
			},
			|made| vec![made.id.clone(), made.edit_url.clone()],
			|made| {
				Box::pin(async move {
					let [id, edit_url] = made.as_slice() else {
						bevybail!("its receipt names no clip");
					};
					TwitchNewClip {
						id: id.clone(),
						edit_url: edit_url.clone(),
					}
					.xok()
				})
			},
		)
	}

	/// A page of what is marked in a video, by default that of the last stream
	/// of the user's own, and nothing where that has none
	/// ([Get Stream Markers](https://dev.twitch.tv/docs/api/reference/streams#get-stream-markers)).
	pub async fn markers(
		&self,
		video: Option<&str>,
		page: Option<PageCursor>,
	) -> Result<Paged<TwitchMarker>> {
		let request = Request::get("streams/markers");
		let request = match video {
			Some(video) => request.with_param("video_id", video),
			None => request.with_param("user_id", &self.me().await?.id),
		};
		match self
			.page::<WireMarked>("list markers", request, page.as_ref())
			.await
		{
			Ok(marked) => Paged {
				items: marked
					.items
					.into_iter()
					.flat_map(|marked| marked.videos)
					.flat_map(|video| video.markers)
					.collect(),
				next: marked.next,
			}
			.xok(),
			// they have streamed nothing that was kept
			Err(err)
				if video.is_none()
					&& Self::kind(&err) == Some(ApiFailureKind::NotFound) =>
			{
				Paged::whole(Vec::new()).xok()
			}
			Err(err) => Err(err),
		}
	}

	/// ([Create Stream Marker](https://dev.twitch.tv/docs/api/reference/streams#create-stream-marker))
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::NotFound`] where the user is not live, or
	/// has been for a few seconds, or keeps no video of their streams.
	pub fn mark_stream(
		&self,
		receipts: &CallReceipts,
		about: String,
		token: CallToken,
	) -> Reply<TwitchMarker> {
		const LONGEST: usize = 140;
		let (client, again) = (self.clone(), self.clone());
		let arguments = about.clone();
		CallReceipts::once(
			Some(receipts),
			"twitch/mark-stream",
			token,
			arguments,
			move |_| {
				Box::pin(async move {
					let length = about.chars().count();
					if length > LONGEST {
						bevybail!(
							"a marker is about {LONGEST} characters at the \
							 most, and not {length}"
						);
					}
					let request = Request::post("streams/markers")
						.with_json_body(&json!({
							"user_id": client.me().await?.id,
							"description": about,
						}))?;
					client
						.made("mark stream", request, Resend::Once {
							look: "look for it in `twitch/markers`",
						})
						.await
				})
			},
			|made| vec![made.id.clone()],
			move |made| {
				Box::pin(async move {
					let mut markers = Box::pin(Paged::stream(move |page| {
						let again = again.clone();
						Box::pin(async move { again.markers(None, page).await })
					}));
					while let Some(marker) = markers.next().await {
						let marker = marker?;
						if made.contains(&marker.id) {
							return marker.xok();
						}
					}
					bevybail!(
						"it was marked, in a stream that is no longer the last"
					)
				})
			},
		)
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn cuts_to_a_tenth() {
		let cut = |millis: u64| TwitchClipCut {
			channel: None,
			title: None,
			length: Duration::from_millis(millis),
		};
		cut(5_000).seconds().unwrap().as_str().xpect_eq("5.0");
		cut(12_340).seconds().unwrap().as_str().xpect_eq("12.3");
		cut(4_900).seconds().xpect_err();
		cut(60_001).seconds().xpect_err();
	}
}
