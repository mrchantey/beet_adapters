//! What a user is hearing, and on which of their devices.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// What is playing, where and how, `null` where nothing is.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SpotifyNowPlaying(
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let playing = ProductMount::own_of::<SpotifyClient>(&cx.caller)
		.await?
		.playing()
		.await?;
	MediaBytes::serialize(MediaType::Json, &playing)
}

/// The devices the user has Spotify open on.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SpotifyDevices(
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let devices = ProductMount::own_of::<SpotifyClient>(&cx.caller)
		.await?
		.devices()
		.await?;
	MediaBytes::serialize(MediaType::Json, &devices)
}

/// What is playing and what comes after it.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SpotifyGetQueue(
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let queue = ProductMount::own_of::<SpotifyClient>(&cx.caller)
		.await?
		.queue()
		.await?;
	MediaBytes::serialize(MediaType::Json, &queue)
}

/// Play something, or go on with what was paused where nothing is named.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SpotifyPlay(
	/// An album, artist, playlist or show, or else tracks and episodes, one for
	/// each: a uri, or the address a thing is shared by.
	#[param]
	item: Vec<SmolStr>,
	/// Which item of an album or playlist to begin at.
	#[param]
	first: Option<SmolStr>,
	/// How far into it to begin, ie `90s`.
	#[param]
	progress: Option<Duration>,
	/// The id of a device, as `spotify/devices` has it, the active one by
	/// default.
	#[param]
	device: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let play = SpotifyPlayback::parse(&item, first.as_deref(), progress)?;
	ProductMount::own_of::<SpotifyClient>(&cx.caller)
		.await?
		.play(play, device.as_deref())
		.await?;
	MediaBytes::serialize(MediaType::Json, &())
}

/// Pause what is playing.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SpotifyPause(
	/// As for `spotify/play`.
	#[param]
	device: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	SpotifyPlayerAct::Pause.run(&cx.caller, device).await
}

/// Skip to the next in the queue.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SpotifyNext(
	/// As for `spotify/play`.
	#[param]
	device: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	SpotifyPlayerAct::Next.run(&cx.caller, device).await
}

/// Skip back to the one before, or as Spotify may have it to the start of the
/// one playing.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SpotifyPrevious(
	/// As for `spotify/play`.
	#[param]
	device: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	SpotifyPlayerAct::Previous.run(&cx.caller, device).await
}

/// Go to a time within what is playing. One past its end plays the next.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SpotifySeek(
	/// How far from its start, ie `90s`.
	#[param]
	progress: Duration,
	/// As for `spotify/play`.
	#[param]
	device: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	SpotifyPlayerAct::Seek(progress)
		.run(&cx.caller, device)
		.await
}

/// Set how loud a device is.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SpotifyVolume(
	/// From 0 to 100.
	#[param]
	percent: u8,
	/// As for `spotify/play`.
	#[param]
	device: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	SpotifyPlayerAct::Volume(percent)
		.run(&cx.caller, device)
		.await
}

/// Play in no order, or in order again.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SpotifyShuffle(
	/// In order again.
	#[param]
	off: bool,
	/// As for `spotify/play`.
	#[param]
	device: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	SpotifyPlayerAct::Shuffle(!off)
		.run(&cx.caller, device)
		.await
}

/// Say what is played again.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SpotifySetRepeat(
	/// `off`, `track` for the one playing, or `context` for the album or
	/// playlist it is of.
	#[param]
	repeat: SmolStr,
	/// As for `spotify/play`.
	#[param]
	device: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	SpotifyPlayerAct::Repeat(SpotifyRepeat::parse(&repeat)?)
		.run(&cx.caller, device)
		.await
}

/// Put one more track or episode in the queue.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SpotifyEnqueue(
	/// Its uri, or the address it is shared by.
	#[param]
	item: SmolStr,
	/// As for `spotify/play`.
	#[param]
	device: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	SpotifyPlayerAct::Enqueue(SpotifyUri::parse(&item)?)
		.run(&cx.caller, device)
		.await
}

/// Move what is playing to another device.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SpotifyTransfer(
	/// The id of a device, as `spotify/devices` has it.
	#[param]
	device: SmolStr,
	/// Play there though it was paused.
	#[param]
	play: bool,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	ProductMount::own_of::<SpotifyClient>(&cx.caller)
		.await?
		.transfer(&device, play)
		.await?;
	MediaBytes::serialize(MediaType::Json, &())
}

/// What a user is hearing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpotifyPlaying {
	pub is_playing: bool,
	/// `track`, `episode`, `ad` or `unknown`.
	pub kind: SmolStr,
	pub item: Option<SpotifyItem>,
	pub progress_ms: Option<u64>,
	/// The uri of what it is played from, ie an album's.
	pub context: Option<SmolStr>,
	pub device: Option<SpotifyDevice>,
	pub is_shuffled: bool,
	/// `None` where Spotify says another word than it documents.
	pub repeat: Option<SpotifyRepeat>,
}

/// Something a user has Spotify open on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpotifyDevice {
	/// `None` where Spotify gives none. It may change, so is not to be kept for
	/// long.
	pub id: Option<SmolStr>,
	pub name: String,
	/// Ie `computer`, `smartphone` or `speaker`.
	pub kind: SmolStr,
	pub is_active: bool,
	/// Whether it does nothing that is asked of it here.
	pub is_restricted: bool,
	/// In percent, `None` where it does not say.
	pub volume: Option<u8>,
	/// Whether its volume may be set.
	pub sets_volume: bool,
}

/// What is playing and what is to come.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpotifyQueue {
	pub playing: Option<SpotifyItem>,
	pub next: Vec<SpotifyItem>,
}

/// What is played again once it ends.
#[derive(
	Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum SpotifyRepeat {
	#[default]
	Off,
	/// The one that is playing.
	Track,
	/// The album, playlist or other thing it is played from.
	Context,
}

impl SpotifyRepeat {
	/// # Errors
	/// Errors where `repeat` is none of the three.
	pub fn parse(repeat: &str) -> Result<Self> {
		match repeat {
			"off" => Self::Off,
			"track" => Self::Track,
			"context" => Self::Context,
			_ => bevybail!("`{repeat}` is none of `off`, `track`, `context`"),
		}
		.xok()
	}

	fn as_str(&self) -> &'static str {
		match self {
			Self::Off => "off",
			Self::Track => "track",
			Self::Context => "context",
		}
	}
}

/// What to play, and from where.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct SpotifyPlayback {
	what: SpotifyPlayed,
	progress: Option<Duration>,
}

#[derive(Debug, Default, Clone, PartialEq)]
enum SpotifyPlayed {
	/// What was paused.
	#[default]
	Resumed,
	Items(Vec<SpotifyUri>),
	From {
		context: SpotifyUri,
		first: Option<SpotifyUri>,
	},
}

impl SpotifyPlayback {
	/// More than anybody picks by hand, Spotify naming no limit.
	const MOST: usize = 100;

	/// # Errors
	/// Errors where `items` are neither tracks and episodes nor one thing that
	/// holds some, and where `first` is not of an album or a playlist.
	pub fn parse(
		items: &[SmolStr],
		first: Option<&str>,
		progress: Option<Duration>,
	) -> Result<Self> {
		const HELD: [SpotifyKind; 2] =
			[SpotifyKind::Album, SpotifyKind::Playlist];
		let uris = items
			.iter()
			.map(|item| SpotifyUri::parse(item))
			.collect::<Result<Vec<_>>>()?;
		let holds = |uri: &SpotifyUri| {
			uri.kind()
				.is_some_and(|kind| !SpotifyClient::PLAYED.contains(&kind))
		};
		let what = match uris.as_slice() {
			[] => SpotifyPlayed::Resumed,
			[context] if holds(context) => {
				context.among(&[
					SpotifyKind::Album,
					SpotifyKind::Artist,
					SpotifyKind::Playlist,
					SpotifyKind::Show,
				])?;
				let first = first.map(SpotifyUri::parse).transpose()?;
				if let Some(first) = &first {
					context.among(&HELD)?;
					first.among(&SpotifyClient::PLAYED)?;
				}
				return Self {
					what: SpotifyPlayed::From {
						context: context.clone(),
						first,
					},
					progress,
				}
				.xok();
			}
			_ => SpotifyPlayed::Items(SpotifyClient::uris(
				items,
				&SpotifyClient::PLAYED,
				Self::MOST,
			)?),
		};
		if first.is_some() {
			bevybail!("only an album or a playlist has a `first` to begin at");
		}
		Self { what, progress }.xok()
	}

	/// ([Start or resume playback](https://developer.spotify.com/personal/documentation/web-api/reference/start-a-users-playback))
	fn body(&self) -> serde_json::Value {
		let mut body = match &self.what {
			SpotifyPlayed::Resumed => json!({}),
			SpotifyPlayed::Items(uris) => json!({ "uris": uris }),
			SpotifyPlayed::From { context, first } => {
				let mut body = json!({ "context_uri": context });
				if let Some(first) = first {
					body["offset"] = json!({ "uri": first });
				}
				body
			}
		};
		if let Some(progress) = self.progress {
			body["position_ms"] = SpotifyClient::millis(progress).into();
		}
		body
	}
}

/// What is asked of a player that takes no body.
#[derive(Debug, Clone, PartialEq)]
pub enum SpotifyPlayerAct {
	Pause,
	Next,
	Previous,
	Seek(Duration),
	/// In percent.
	Volume(u8),
	Shuffle(bool),
	Repeat(SpotifyRepeat),
	Enqueue(SpotifyUri),
}

impl SpotifyPlayerAct {
	async fn run(
		self,
		caller: &AsyncEntity,
		device: Option<SmolStr>,
	) -> Result<MediaBytes> {
		ProductMount::own_of::<SpotifyClient>(caller)
			.await?
			.player(self, device.as_deref())
			.await?;
		MediaBytes::serialize(MediaType::Json, &())
	}
}

impl SpotifyClient {
	/// What is played by itself.
	pub(crate) const PLAYED: [SpotifyKind; 2] =
		[SpotifyKind::Track, SpotifyKind::Episode];

	/// What the user is hearing, `None` where nothing is playing nor paused
	/// ([Get playback state](https://developer.spotify.com/personal/documentation/web-api/reference/get-information-about-the-users-current-playback)).
	pub async fn playing(&self) -> Result<Option<SpotifyPlaying>> {
		let (name, types) = Self::TYPES;
		let request = Request::get("me/player").with_param(name, types);
		self.send::<Option<WirePlaying>>("get playback", request, Resend::Safe)
			.await?
			.map(|playing| SpotifyPlaying {
				is_playing: playing.is_playing,
				kind: playing
					.currently_playing_type
					.unwrap_or_else(|| "unknown".into()),
				item: playing.item.map(SpotifyItem::from),
				progress_ms: playing.progress_ms,
				context: playing.context.map(|context| context.uri),
				device: playing.device.map(SpotifyDevice::from),
				is_shuffled: playing.shuffle_state,
				repeat: playing
					.repeat_state
					.and_then(|repeat| SpotifyRepeat::parse(&repeat).ok()),
			})
			.xok()
	}

	/// The user's devices, some of which Spotify may leave out
	/// ([Get available devices](https://developer.spotify.com/personal/documentation/web-api/reference/get-a-users-available-devices)).
	pub async fn devices(&self) -> Result<Vec<SpotifyDevice>> {
		let request = Request::get("me/player/devices");
		self.send::<WireDevices>("list devices", request, Resend::Safe)
			.await?
			.devices
			.into_iter()
			.map(SpotifyDevice::from)
			.collect::<Vec<_>>()
			.xok()
	}

	/// ([Get the user's queue](https://developer.spotify.com/personal/documentation/web-api/reference/get-queue))
	pub async fn queue(&self) -> Result<SpotifyQueue> {
		let request = Request::get("me/player/queue");
		let queue = self
			.send::<WireQueue>("get queue", request, Resend::Safe)
			.await?;
		SpotifyQueue {
			playing: queue.currently_playing.map(SpotifyItem::from),
			next: queue
				.queue
				.into_iter()
				.flatten()
				.map(SpotifyItem::from)
				.collect(),
		}
		.xok()
	}

	/// Play `playback` on `device`, the active one for `None`.
	pub async fn play(
		&self,
		playback: SpotifyPlayback,
		device: Option<&str>,
	) -> Result {
		let request =
			Request::put("me/player/play").with_json_body(&playback.body())?;
		self.act("play", request, device, Self::repeatable()).await
	}

	/// Move what is playing to `device`, playing there though it was paused
	/// where `play`
	/// ([Transfer playback](https://developer.spotify.com/personal/documentation/web-api/reference/transfer-a-users-playback)).
	pub async fn transfer(&self, device: &str, play: bool) -> Result {
		let request = Request::put("me/player").with_json_body(&json!({
			"device_ids": [device],
			"play": play,
		}))?;
		self.act("transfer playback", request, None, Self::repeatable())
			.await
	}

	/// Ask `act` of `device`, the active one for `None`.
	///
	/// # Errors
	/// Errors where a volume is past 100 or what is queued is neither a track
	/// nor an episode.
	pub async fn player(
		&self,
		act: SpotifyPlayerAct,
		device: Option<&str>,
	) -> Result {
		let path = |part: &str| Url::coerce("me/player").push(part);
		let playing = Resend::Once {
			look: "see `spotify/playing`",
		};
		let queued = Resend::Once {
			look: "see `spotify/queue`",
		};
		let (action, request, resend) = match act {
			SpotifyPlayerAct::Pause => {
				("pause", Request::put(path("pause")), Self::repeatable())
			}
			// these "can run twice", by
			// https://developer.spotify.com/personal/documentation/web-api/concepts/api-calls
			SpotifyPlayerAct::Next => {
				("skip to next", Request::post(path("next")), playing)
			}
			SpotifyPlayerAct::Previous => {
				("skip to previous", Request::post(path("previous")), playing)
			}
			SpotifyPlayerAct::Enqueue(uri) => {
				uri.among(&Self::PLAYED)?;
				let request = Request::post(path("queue"))
					.with_param("uri", uri.as_str());
				("add to queue", request, queued)
			}
			SpotifyPlayerAct::Seek(progress) => {
				let progress = Self::millis(progress).to_string();
				let request = Request::put(path("seek"))
					.with_param("position_ms", &progress);
				("seek", request, Self::repeatable())
			}
			SpotifyPlayerAct::Volume(percent) => {
				if percent > 100 {
					bevybail!("a volume is from 0 to 100, not {percent}");
				}
				let request = Request::put(path("volume"))
					.with_param("volume_percent", &percent.to_string());
				("set volume", request, Self::repeatable())
			}
			SpotifyPlayerAct::Shuffle(on) => {
				let request = Request::put(path("shuffle"))
					.with_param("state", &on.to_string());
				("shuffle", request, Self::repeatable())
			}
			SpotifyPlayerAct::Repeat(repeat) => {
				let request = Request::put(path("repeat"))
					.with_param("state", repeat.as_str());
				("repeat", request, Self::repeatable())
			}
		};
		self.act(action, request, device, resend).await
	}

	async fn act(
		&self,
		action: &'static str,
		mut request: Request,
		device: Option<&str>,
		resend: Resend,
	) -> Result {
		if let Some(device) = device {
			request = request.with_param("device_id", device);
		}
		// answered by a `204`, which holds nothing to read
		self.api.send(action, request, resend).await?;
		OK
	}

	fn millis(progress: Duration) -> u64 { progress.as_millis() as u64 }
}

impl From<WireDevice> for SpotifyDevice {
	fn from(device: WireDevice) -> Self {
		Self {
			id: device.id,
			name: device.name,
			kind: device.r#type,
			is_active: device.is_active,
			is_restricted: device.is_restricted,
			volume: device.volume_percent,
			sets_volume: device.supports_volume,
		}
	}
}
