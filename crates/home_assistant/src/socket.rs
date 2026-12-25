//! [`HomeAssistantSocket`], the connection a home says what changed over.
use crate::feed::*;
use crate::prelude::*;
use beet::exports::SendWrapper;
use beet::exports::futures_lite::StreamExt;
use beet::net::prelude::sockets::Message as Frame;
use beet::net::prelude::sockets::Socket;
use beet::net::prelude::sockets::SocketRead;
use beet::net::prelude::sockets::SocketWrite;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// Lands each change of the things followed as it happens, under the id the
/// feed gives it, so what changes and is back before the feed next asks is told
/// too.
///
/// By `homeassistant/components/websocket_api/{auth,commands,messages}.py`.
#[derive(Clone)]
pub(crate) struct HomeAssistantSocket {
	pub url: Url,
	pub token: StoredSecret,
	pub follow: HomeFollow,
}

/// What a socket sends, whichever it is.
#[derive(Deserialize)]
struct WireFrame {
	#[serde(rename = "type")]
	kind: SmolStr,
	#[serde(default)]
	id: Option<u64>,
	#[serde(default)]
	success: Option<bool>,
	#[serde(default)]
	error: Option<Json>,
	#[serde(default)]
	event: Option<WireStates>,
}

/// By `_state_diff_event` of
/// `homeassistant/components/websocket_api/messages.py`.
#[derive(Default, Deserialize)]
#[serde(default)]
struct WireStates {
	/// Whole, each there is at first and then each that came.
	a: HashMap<SmolStr, WireDiff>,
	/// How each that changed differs.
	c: HashMap<SmolStr, WireChange>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct WireChange {
	#[serde(rename = "+")]
	additions: WireDiff,
}

/// By `COMPRESSED_STATE_STATE` and the rest of `homeassistant/const.py`.
#[derive(Default, Deserialize)]
#[serde(default)]
struct WireDiff {
	/// Its state, where it is another.
	s: Option<SmolStr>,
	/// When it last changed, in seconds, where that is another.
	lc: Option<f64>,
}

impl HomeAssistantSocket {
	/// How long a new connection may say nothing, the time it is itself given
	/// (`AUTH_MESSAGE_TIMEOUT` of
	/// `homeassistant/components/websocket_api/http.py`).
	const HELLO: Duration = Duration::from_secs(10);
	/// How long it may say nothing before it is asked whether it is there.
	const QUIET: Duration = Duration::from_secs(60);
	/// The first command of a connection, each after it having a greater id.
	const SUBSCRIBE: u64 = 1;

	async fn connect(self, feed: ChangeFeed) -> Result {
		let token = self.token.get().await?.ok_or_else(|| {
			bevyhow!("no secret is stored under the name its account gives")
		})?;
		let socket = Socket::connect(self.url.clone()).await?;
		Self::hold(socket, token.expose().trim(), &self.follow.things, &feed)
			.await
	}

	/// Land what `things` become until `socket` closes.
	async fn hold(
		socket: Socket,
		token: &str,
		things: &[SmolStr],
		feed: &ChangeFeed,
	) -> Result {
		let (mut write, mut read) = socket.split();
		Self::sign_in(&mut write, &mut read, token).await?;
		let subscribe = json!({
			"id": Self::SUBSCRIBE, "type": "subscribe_entities",
			"entity_ids": things,
		});
		write.send(Frame::Text(subscribe.to_string())).await?;
		// what each is, since a thing that says the same again tells only when
		let mut states = HashMap::<SmolStr, SmolStr>::default();
		let mut last = Self::SUBSCRIBE;
		let mut is_asked = false;
		loop {
			let Some(frame) = Self::hear(&mut read, Self::QUIET).await? else {
				if is_asked {
					bevybail!("Home Assistant's socket fell silent");
				}
				last += 1;
				is_asked = true;
				let ping = json!({"id": last, "type": "ping"});
				write.send(Frame::Text(ping.to_string())).await?;
				continue;
			};
			is_asked = false;
			let is_ours = frame.id == Some(Self::SUBSCRIBE);
			match (frame.kind.as_str(), frame.event) {
				("result", _) if is_ours && frame.success != Some(true) => {
					bevybail!(
						"Home Assistant tells of no changes: {}",
						Self::said(frame.error)
					);
				}
				("event", Some(event)) if is_ours => {
					Self::land(event, &mut states, feed).await?;
				}
				_ => {}
			}
		}
	}

	async fn sign_in(
		write: &mut SocketWrite,
		read: &mut SocketRead,
		token: &str,
	) -> Result {
		loop {
			let Some(frame) = Self::hear(read, Self::HELLO).await? else {
				bevybail!("Home Assistant's socket said nothing");
			};
			match frame.kind.as_str() {
				"auth_required" => {
					let auth = json!({"type": "auth", "access_token": token});
					write.send(Frame::Text(auth.to_string())).await?;
				}
				"auth_ok" => return OK,
				"auth_invalid" => {
					bevybail!("Home Assistant refused the token at its socket")
				}
				_ => {}
			}
		}
	}

	/// The next frame of its protocol, `None` where nothing is heard for
	/// `patience`. One that is of no form known is passed over.
	async fn hear(
		read: &mut SocketRead,
		patience: Duration,
	) -> Result<Option<WireFrame>> {
		loop {
			let Ok(frame) = async_ext::timeout(patience, read.next()).await
			else {
				return None.xok();
			};
			match frame {
				Some(Ok(Frame::Text(text))) => {
					match serde_json::from_str::<WireFrame>(&text) {
						Ok(frame) => return frame.xsome().xok(),
						Err(err) => bevybail!(
							"Home Assistant's socket sent what does not read: \
							 {err}"
						),
					}
				}
				Some(Ok(Frame::Close(_))) | None => {
					bevybail!("Home Assistant closed its socket")
				}
				// a beat of the connection's own
				Some(Ok(_)) => {}
				Some(Err(err)) => return Err(err),
			}
		}
	}

	/// Land each change of `event`. A thing that has come is left to the feed,
	/// which alone knows whether it was told of.
	async fn land(
		event: WireStates,
		states: &mut HashMap<SmolStr, SmolStr>,
		feed: &ChangeFeed,
	) -> Result {
		if !event.a.is_empty() {
			feed.wake();
		}
		for (id, WireDiff { s, .. }) in event.a {
			states.extend(s.map(|state| (id, state)));
		}
		let mut changes = Vec::new();
		for (id, change) in event.c {
			let WireDiff { s, lc } = change.additions;
			states.extend(s.map(|state| (id.clone(), state)));
			// an attribute alone is no change
			let Some(changed) = lc else {
				continue;
			};
			let mut change = Change::changed(
				HomeFollow::RESOURCE,
				id.clone(),
				Self::millis(changed),
			);
			change.body =
				states.get(&id).and_then(|state| HomeFollow::body(state));
			changes.push(change);
		}
		match changes.is_empty() {
			true => OK,
			false => feed.land(changes).await,
		}
	}

	/// The milliseconds of a time told in seconds, as
	/// [`Timestamp::parse_rfc3339`] reads the same time told to the
	/// microsecond: a float is a hair to either side of the one it means.
	fn millis(seconds: f64) -> i64 {
		((seconds * 1e6).round() as i64).div_euclid(1_000)
	}

	/// The `message` of an error.
	fn said(error: Option<Json>) -> String {
		error
			.as_ref()
			.and_then(|error| error["message"].as_str())
			.unwrap_or("it does not say why")
			.to_string()
	}
}

impl ProductProvider for HomeAssistantSocket {
	fn id(&self) -> &'static str { HomeAssistant::ID }
	fn describe(&self) -> String {
		format!("socket of {}", self.follow.client.describe())
	}
}

impl ChangeSocket for HomeAssistantSocket {
	fn resource(&self) -> SmolStr { HomeFollow::RESOURCE.into() }
	fn run(&self, feed: ChangeFeed) -> Reply {
		// a socket is read on the thread that opened it, as its feed's is
		Box::pin(SendWrapper::new(self.clone().connect(feed)))
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use crate::mock::*;
	use beet::exports::async_channel;
	use beet::exports::async_channel::Receiver;
	use beet::exports::async_channel::Sender;
	use beet::exports::futures_lite::future;

	const TOKEN: &str = "t0ken";

	/// Home Assistant's end of a connection.
	struct Peer {
		write: Sender<Frame>,
		read: Receiver<Frame>,
	}

	impl Peer {
		async fn tell(&self, frame: Json) {
			self.write
				.send(Frame::Text(frame.to_string()))
				.await
				.unwrap();
		}

		async fn heard(&self) -> Json {
			match self.read.recv().await.unwrap() {
				Frame::Text(text) => serde_json::from_str(&text).unwrap(),
				other => panic!("it sent {other:?}"),
			}
		}

		/// `homeassistant/components/websocket_api/auth.py`, then what
		/// `handle_subscribe_entities` answers of the door.
		async fn welcome(&self, since: f64) {
			let version = "2026.12.3";
			self.tell(json!({"type": "auth_required", "ha_version": version}))
				.await;
			self.heard()
				.await
				.xpect_eq(json!({"type": "auth", "access_token": TOKEN}));
			self.tell(json!({"type": "auth_ok", "ha_version": version}))
				.await;
			self.heard().await.xpect_eq(json!({
				"id": 1, "type": "subscribe_entities",
				"entity_ids": [HomeAssistantMock::DOOR],
			}));
			self.tell(json!({
				"id": 1, "type": "result", "success": true, "result": null,
			}))
			.await;
			self.event(json!({"a": {HomeAssistantMock::DOOR: {
				"s": "off", "a": {"device_class": "door"}, "c": "01KQG0",
				"lc": since, "lu": since + 1.0,
			}}}))
			.await;
		}

		async fn event(&self, event: Json) {
			self.tell(json!({"id": 1, "type": "event", "event": event}))
				.await;
		}
	}

	/// Hold a connection to the house whose other end is `peer`, then see what
	/// came of it.
	async fn hold(
		peer: impl 'static + AsyncFnOnce(&Peer, &HomeAssistantMock),
		then: impl 'static + AsyncFnOnce(Result, &ChangeFeed) -> Result,
	) {
		let house = HomeAssistantMock::new();
		let more = r#"watch=["things"] follow=["binary_sensor.front_door"]"#;
		with_scene(&house.clone(), more, |scene| async move {
			let feed = scene.feed("things").await?;
			feed.pass().await?;
			let (write, inbound) = async_channel::unbounded();
			let (outbound, read) = async_channel::unbounded();
			let end = Peer { write, read };
			let things = [HomeAssistantMock::DOOR.into()];
			let held = HomeAssistantSocket::hold(
				Socket::channel(outbound, inbound),
				TOKEN,
				&things,
				&feed,
			);
			let (held, ()) = future::zip(held, async {
				peer(&end, &house).await;
				// its end is dropped with it, which closes the connection
				drop(end);
			})
			.await;
			then(held, &feed).await
		})
		.await;
	}

	/// What it lands and what the feed finds after it are one change.
	#[beet::test(timeout_ms = 30_000)]
	async fn a_change_is_told_once() {
		hold(
			async |peer, house| {
				peer.welcome(house.seconds(HomeAssistantMock::DOOR)).await;
				house.use_door();
				let changed = house.seconds(HomeAssistantMock::DOOR);
				peer.event(json!({"c": {HomeAssistantMock::DOOR: {"+": {
					"s": "on", "lc": changed, "c": {"id": "01KQG1"},
				}}}}))
				.await;
				// an attribute alone, one taken away, and one gone
				peer.event(json!({"c": {HomeAssistantMock::DOOR: {
					"+": {"lu": changed + 1.0, "a": {"battery": 90}},
					"-": {"a": ["tamper"]},
				}}}))
				.await;
				peer.event(json!({"r": ["light.gone"]})).await;
			},
			async |held, feed| {
				held.unwrap_err().to_string().xpect_contains("closed");
				feed.state().await?.landed.xpect_eq(1);
				feed.pass().await?.landed.xpect_eq(1);
				OK
			},
		)
		.await;
	}

	/// A door opened and shut between two polls is two changes, and one that
	/// says the same again tells of the state it has.
	#[beet::test(timeout_ms = 30_000)]
	async fn nothing_between_polls_is_lost() {
		hold(
			async |peer, house| {
				peer.welcome(house.seconds(HomeAssistantMock::DOOR)).await;
				for (state, seconds) in
					[(Some("on"), 1.0), (Some("off"), 2.0), (None, 3.0)]
				{
					let mut more = json!({"lc": 1_777_700_000.25 + seconds});
					if let Some(state) = state {
						more["s"] = state.into();
					}
					let change = json!({HomeAssistantMock::DOOR: {"+": more}});
					peer.event(json!({ "c": change })).await;
				}
			},
			async |_, feed| {
				feed.state().await?.landed.xpect_eq(3);
				OK
			},
		)
		.await;
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn says_why_it_is_refused() {
		hold(
			async |peer, _| {
				peer.tell(json!({"type": "auth_required"})).await;
				peer.heard().await;
				peer.tell(json!({
					"type": "auth_invalid",
					"message": "Invalid access token or password",
				}))
				.await;
			},
			async |held, _| {
				let said = held.unwrap_err().to_string();
				said.as_str().xpect_contains("refused the token");
				said.as_str().xnot().xpect_contains(TOKEN);
				OK
			},
		)
		.await;
		hold(
			async |peer, _| {
				peer.tell(json!({"type": "auth_required"})).await;
				peer.heard().await;
				peer.tell(json!({"type": "auth_ok"})).await;
				peer.heard().await;
				peer.tell(json!({
					"id": 1, "type": "result", "success": false,
					"error": {"code": "invalid_format",
						"message": "extra keys not allowed"},
				}))
				.await;
			},
			async |held, _| {
				held.unwrap_err()
					.to_string()
					.xpect_contains("extra keys not allowed");
				OK
			},
		)
		.await;
	}

	/// A time told to the microsecond as text and as a float is the same
	/// millisecond.
	#[beet::test]
	fn reads_one_time_one_way() {
		for micros in [0, 999, 1_000, 7_999, 8_000, 123_456, 999_999] {
			let text = format!("2026-05-01T03:04:05.{micros:06}+00:00");
			let millis = Timestamp::parse_rfc3339(&text).unwrap().millis();
			let seconds = (1_777_604_645.0_f64 * 1e6 + f64::from(micros)) / 1e6;
			HomeAssistantSocket::millis(seconds).xpect_eq(millis);
		}
	}
}
