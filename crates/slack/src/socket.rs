//! [`SlackSocket`], the connection an app is told everything on.
use crate::prelude::*;
use beet::exports::SendWrapper;
use beet::exports::async_channel;
use beet::exports::async_channel::Receiver;
use beet::exports::async_channel::Sender;
use beet::exports::futures_lite::StreamExt;
use beet::exports::futures_lite::future;
use beet::net::prelude::sockets::Message as Frame;
use beet::net::prelude::sockets::Socket;
use beet::net::prelude::sockets::SocketRead;
use beet::net::prelude::sockets::SocketWrite;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

/// Slack's [Socket Mode](https://docs.slack.dev/apis/events-api/using-socket-mode),
/// held open while its tag's `posts` are watched, so no address of this
/// runtime's need be public.
///
/// Each message, edit and deletion lands in the feed and is then acknowledged.
/// One that is not is told again.
#[derive(Clone)]
pub(crate) struct SlackSocket {
	link: SlackLink,
	/// The Web API by the app-level token, which this alone takes.
	opener: SlackClient,
}

/// <https://docs.slack.dev/apis/events-api/using-socket-mode#events>
#[derive(Deserialize)]
struct SocketFrame {
	#[serde(rename = "type")]
	kind: SmolStr,
	/// What an acknowledgment names.
	#[serde(default)]
	envelope_id: Option<SmolStr>,
	#[serde(default)]
	payload: Option<Json>,
	/// Why it is to close.
	#[serde(default)]
	reason: Option<SmolStr>,
}

/// <https://docs.slack.dev/reference/events/message>, and `app_mention`, which
/// tells of a message a second time.
#[derive(Deserialize)]
struct SocketEvent {
	channel: SmolStr,
	#[serde(default)]
	channel_type: Option<SmolStr>,
	#[serde(default)]
	subtype: Option<SmolStr>,
	/// What an edited one is now.
	#[serde(default)]
	message: Option<SlackMessage>,
	/// What an edited or deleted one was.
	#[serde(default)]
	previous_message: Option<SlackMessage>,
	#[serde(default)]
	deleted_ts: Option<SmolStr>,
}

impl SlackSocket {
	/// How long a new connection may say nothing.
	const HELLO: Duration = Duration::from_secs(30);
	/// How long one that spoke may say nothing before another is opened, a
	/// quiet workspace looking the same as a dead connection.
	const QUIET: Duration = Duration::from_secs(30 * 60);

	pub fn new(link: SlackLink, opener: SlackClient) -> Self {
		Self { link, opener }
	}

	/// Where to connect, once and soon, from
	/// <https://docs.slack.dev/reference/methods/apps.connections.open>.
	async fn open(&self) -> Result<String> {
		#[derive(Deserialize)]
		struct Answer {
			url: String,
		}
		self.opener
			.submit::<Answer>("apps.connections.open", &[], Resend::Safe)
			.await?
			.url
			.xok()
	}

	async fn connect(self, feed: ChangeFeed) -> Result {
		let url = self.open().await?;
		let socket = Socket::connect(url.as_str()).await?;
		self.hold(socket, feed).await
	}

	/// Land everything `socket` tells until it closes.
	///
	/// Reading goes on while an event is dealt with, so a wait on Slack's pace
	/// closes no connection.
	async fn hold(&self, socket: Socket, feed: ChangeFeed) -> Result {
		let (told, frames) = async_channel::unbounded::<SocketFrame>();
		let (write, read) = socket.split();
		let reading = async {
			// what was told before it closed is still dealt with
			Ok::<_, BevyError>(Self::read(read, told).await)
		};
		let (closed, ()) =
			future::try_zip(reading, self.answer(frames, write, &feed)).await?;
		closed
	}

	/// Hear every frame, `Ok` where another connection is to take its place.
	async fn read(mut read: SocketRead, told: Sender<SocketFrame>) -> Result {
		let mut is_heard = false;
		loop {
			let patience = match is_heard {
				true => Self::QUIET,
				false => Self::HELLO,
			};
			let Ok(frame) = async_ext::timeout(patience, read.next()).await
			else {
				match is_heard {
					true => return OK,
					false => bevybail!("Slack said no hello"),
				}
			};
			let text = match frame {
				Some(Ok(Frame::Text(text))) => text,
				Some(Ok(Frame::Close(_))) | None => {
					bevybail!("Slack closed the connection")
				}
				Some(Ok(_)) => continue,
				Some(Err(err)) => return Err(err),
			};
			is_heard = true;
			let frame = match serde_json::from_str::<SocketFrame>(&text) {
				Ok(frame) => frame,
				Err(err) => {
					debug!("slack: a frame was passed over: {err}");
					continue;
				}
			};
			match (frame.kind.as_str(), frame.reason.as_deref()) {
				("disconnect", Some("link_disabled")) => {
					return Err(WatchEnded(
						"Socket Mode is off: turn it on in the app's settings"
							.into(),
					)
					.into());
				}
				// every few hours, and about to close
				("disconnect", _) => return OK,
				_ => {
					told.send(frame).await.ok();
				}
			}
		}
	}

	/// Deal with each event in order, acknowledging it once it has landed.
	async fn answer(
		&self,
		frames: Receiver<SocketFrame>,
		mut write: SocketWrite,
		feed: &ChangeFeed,
	) -> Result {
		while let Ok(frame) = frames.recv().await {
			if frame.kind == "events_api"
				&& let Some(mut payload) = frame.payload
			{
				self.told(payload["event"].take(), feed).await?;
			}
			let Some(envelope) = frame.envelope_id else {
				continue;
			};
			let ack = serde_json::json!({ "envelope_id": envelope });
			// where it closed meanwhile, the event is told again
			if let Err(err) = write.send(Frame::Text(ack.to_string())).await {
				debug!("slack: an event was not acknowledged: {err}");
			}
		}
		write.close(None).await.ok();
		OK
	}

	async fn told(&self, event: Json, feed: &ChangeFeed) -> Result {
		if !matches!(event["type"].as_str(), Some("message" | "app_mention")) {
			return OK;
		}
		let change = match self.change(event).await {
			Ok(change) => change,
			// Slack will not tell of the channel, ie one gone since, which
			// would otherwise be asked after for good
			Err(err) if SlackLink::is_closed(&err) => {
				warn!("something said in a channel was passed over: {err}");
				return OK;
			}
			Err(err) => return Err(err),
		};
		match change {
			Some(change) => feed.land(vec![change]).await,
			None => OK,
		}
	}

	/// What `event` tells of, `None` for what no person did.
	async fn change(&self, event: Json) -> Result<Option<Change>> {
		let read = |err: serde_json::Error| {
			debug!("slack: an event was passed over: {err}");
		};
		let Ok(told) =
			serde_json::from_value::<SocketEvent>(event.clone()).map_err(read)
		else {
			return None.xok();
		};
		let link = &self.link;
		let channel = link
			.channel(&told.channel, told.channel_type.as_deref())
			.await?;
		// 1. gone, one with a thread beneath it leaving a stone in its place
		let is_person = |was: &SlackMessage| was.is_said() && !was.is_by_bot();
		let gone = match (told.subtype.as_deref(), &told.message) {
			(Some("message_deleted"), _) => told.deleted_ts.clone(),
			(Some("message_changed"), Some(message))
				if message.is_tombstone() =>
			{
				Some(message.ts.clone())
			}
			_ => None,
		};
		let was = told.previous_message.as_ref();
		if let Some(gone) = gone {
			return match was.is_none_or(is_person) {
				true => {
					link.deletion(&channel, &gone, was).await?.xsome().xok()
				}
				false => None.xok(),
			};
		}
		// 2. edited, one with no such time being Slack's own change, ie a
		// link's preview
		if told.subtype.as_deref() == Some("message_changed") {
			return match &told.message {
				Some(message) if message.edited.is_some() => {
					link.change(&channel, message, PostEvent::Edited).await
				}
				_ => None.xok(),
			};
		}
		// 3. said
		match serde_json::from_value::<SlackMessage>(event).map_err(read) {
			Ok(message) => {
				link.change(&channel, &message, PostEvent::Posted).await
			}
			Err(()) => None.xok(),
		}
	}
}

impl ProductProvider for SlackSocket {
	fn id(&self) -> &'static str { Slack::ID }
	fn describe(&self) -> String {
		format!("slack `{}` socket", self.link.account())
	}
}

impl ChangeSocket for SlackSocket {
	fn resource(&self) -> SmolStr { SlackPosts::RESOURCE.into() }
	fn run(&self, feed: ChangeFeed) -> Reply {
		// a socket is read on the thread that opened it, as its feed's is
		Box::pin(SendWrapper::new(self.clone().connect(feed)))
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use crate::mock::SlackMock;
	use beet_adapters_core::testing::MockTransport;
	use serde_json::json;

	/// Slack's end of a connection.
	struct Peer {
		write: Sender<Frame>,
		read: Receiver<Frame>,
	}

	impl Peer {
		async fn send(&self, frame: Json) {
			self.write.send(Frame::Text(frame.to_string())).await.ok();
		}

		/// <https://docs.slack.dev/apis/events-api/using-socket-mode#connect>
		async fn hello(&self) {
			self.send(json!({
				"type": "hello",
				"connection_info": { "app_id": "A1234" },
				"num_connections": 1,
				"debug_info": {
					"host": "applink-111-222",
					"started": "2020-10-11 12:12:12.120",
					"build_number": 10,
					"approximate_connection_time": 18060,
				},
			}))
			.await;
		}

		/// Tell of `event` as the envelope `id`, and hear it acknowledged.
		async fn tell(&self, id: &str, event: Json) {
			// https://docs.slack.dev/apis/events-api#event-type-structure
			self.send(json!({
				"envelope_id": id,
				"type": "events_api",
				"payload": {
					"team_id": SlackMock::TEAM,
					"api_app_id": "A1234",
					"event": event,
					"type": "event_callback",
					"event_id": format!("Ev{id}"),
					"event_time": 1234567890,
				},
				"accepts_response_payload": false,
			}))
			.await;
			self.acknowledged().await.xpect_eq(id);
		}

		async fn acknowledged(&self) -> String {
			match self.read.recv().await.unwrap() {
				Frame::Text(text) => serde_json::from_str::<Json>(&text)
					.unwrap()["envelope_id"]
					.as_str()
					.unwrap()
					.to_string(),
				other => panic!("it sent {other:?}"),
			}
		}
	}

	/// <https://docs.slack.dev/reference/events/message.channels>
	fn message(ts: &str, user: &str, text: &str) -> Json {
		json!({
			"type": "message",
			"channel": SlackMock::GENERAL,
			"channel_type": "channel",
			"user": user,
			"text": text,
			"ts": ts,
			"event_ts": ts,
		})
	}

	struct Setup {
		slack: SlackMock,
		socket: SlackSocket,
		feed: ChangeFeed,
	}

	impl Setup {
		/// Hold a connection whose other end is `peer`, answering how it
		/// ended.
		async fn hold(&self, peer: impl AsyncFnOnce(&Peer)) -> Result {
			let (write, inbound) = async_channel::unbounded();
			let (outbound, read) = async_channel::unbounded();
			let end = Peer { write, read };
			let socket = Socket::channel(outbound, inbound);
			let held = self.socket.hold(socket, self.feed.clone());
			// its end is dropped with it, which closes the connection
			future::zip(held, async {
				peer(&end).await;
				drop(end);
			})
			.await
			.0
		}

		async fn landed(&self) -> Result<u64> {
			self.feed.state().await?.landed.xok()
		}
	}

	async fn run(test: impl 'static + AsyncFnOnce(Setup) -> Result) {
		let slack = SlackMock::default();
		MockTransport::new(slack.clone())
			.run(crate::mock::SCENE, |scene| async move {
				let feed = scene.feed("posts").await?;
				let client = feed.tag().get_cloned::<SlackClient>().await?;
				let link = SlackLink::new(client.clone(), "work");
				let socket = SlackSocket::new(link, client);
				test(Setup {
					slack,
					socket,
					feed,
				})
				.await
			})
			.await
			.unwrap();
	}

	/// Each thing said, edited and deleted lands once, whichever event told of
	/// it, and is acknowledged.
	#[beet::test(timeout_ms = 30_000)]
	async fn what_it_is_told_lands_once() {
		run(async |setup| {
			let said =
				message("1700000001.000100", SlackMock::BILLY, "<@UBOT> hi");
			setup
				.hold(async |peer| {
					peer.hello().await;
					peer.tell("1", said.clone()).await;
					// told again, and as a mention
					peer.tell("2", said.clone()).await;
					let mut mention = said.clone();
					mention["type"] = json!("app_mention");
					mention.as_object_mut().unwrap().remove("channel_type");
					peer.tell("3", mention).await;
					// its own words, another bot's and a notice are nothing
					peer.tell(
						"4",
						message("1700000002.0", SlackMock::BOT, "hi"),
					)
					.await;
					let mut joined =
						message("1700000003.0", SlackMock::BILLY, "has joined");
					joined["subtype"] = json!("channel_join");
					peer.tell("5", joined).await;
					peer.tell("6", json!({ "type": "team_join" })).await;
					// a request to close, taken at once
					peer.send(json!({
						"type": "disconnect",
						"reason": "warning",
						"debug_info": { "host": "wss-111.slack.com" },
					}))
					.await;
					matches!(peer.read.recv().await.unwrap(), Frame::Close(_))
						.xpect_true();
				})
				.await?;
			setup.landed().await?.xpect_eq(1);

			// https://docs.slack.dev/reference/events/message/message_changed
			let changed = |message: Json| {
				json!({
					"type": "message",
					"subtype": "message_changed",
					"channel": SlackMock::GENERAL,
					"channel_type": "channel",
					"ts": "1700000009.0",
					"message": message,
					"previous_message": said,
				})
			};
			let mut edited = said.clone();
			edited["text"] = json!("<@UBOT> hello");
			edited["edited"] =
				json!({ "user": SlackMock::BILLY, "ts": "1700000008.0" });
			// https://docs.slack.dev/reference/events/message/message_deleted
			let deleted = json!({
				"type": "message",
				"subtype": "message_deleted",
				"channel": SlackMock::GENERAL,
				"channel_type": "channel",
				"ts": "1700000010.0",
				"deleted_ts": "1700000001.000100",
				"previous_message": edited,
			});
			setup
				.hold(async |peer| {
					peer.hello().await;
					// a link's preview, which nobody edited
					peer.tell("7", changed(said.clone())).await;
					peer.tell("8", changed(edited.clone())).await;
					peer.tell("9", changed(edited.clone())).await;
					peer.tell("10", deleted).await;
				})
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("closed");
			setup.landed().await?.xpect_eq(3);
			OK
		})
		.await;
	}

	/// What is said in a channel named after it is to it, and nobody else's
	/// words are.
	#[beet::test(timeout_ms = 30_000)]
	async fn its_own_channel_needs_no_mention() {
		run(async |setup| {
			setup
				.hold(async |peer| {
					peer.hello().await;
					for (index, channel) in [SlackMock::OWN, SlackMock::GENERAL]
						.into_iter()
						.enumerate()
					{
						let ts = format!("170000000{index}.000100");
						let mut said = message(&ts, SlackMock::BILLY, "hi");
						said["channel"] = json!(channel);
						peer.tell(&index.to_string(), said).await;
					}
				})
				.await
				.xpect_err();
			setup.landed().await?.xpect_eq(1);
			OK
		})
		.await;
	}

	/// An answer beneath the account's words is to it, though the event does
	/// not say whose they are.
	#[beet::test(timeout_ms = 30_000)]
	async fn an_answer_beneath_it_lands() {
		run(async |setup| {
			let own = setup.slack.answers("a question");
			let other = SlackMock::ts(200);
			setup
				.hold(async |peer| {
					peer.hello().await;
					for (index, parent) in
						[&own, &other].into_iter().enumerate()
					{
						let ts = format!("170000000{index}.000100");
						let mut reply = message(&ts, SlackMock::BILLY, "yes");
						reply["thread_ts"] = json!(parent);
						peer.tell(&index.to_string(), reply).await;
					}
				})
				.await
				.xpect_err();
			setup.landed().await?.xpect_eq(1);
			OK
		})
		.await;
	}

	#[beet::test]
	async fn a_refusal_is_explained() {
		run(async |setup| {
			let closed = setup
				.hold(async |peer| {
					peer.send(json!({
						"type": "disconnect",
						"reason": "link_disabled",
					}))
					.await;
				})
				.await
				.unwrap_err();
			WatchEnded::is(&closed).xpect_true();
			closed.to_string().xpect_contains("Socket Mode is off");
			OK
		})
		.await;
	}

	/// The app's token opens it, never the bot's.
	#[beet::test]
	async fn it_opens_with_the_app_token() {
		const WITH_APP: &str = r#"
<SlackAccount bx:ref="work" name="work" secret="BOT_SLACK" app_token="APP_SLACK"/>
<Router>
	<Slack account=$entity:work watch=["posts"] {PostArrivals}/>
</Router>
"#;
		let mock = SlackMock::default();
		let slack = mock.clone();
		MockTransport::new(mock)
			.with_secret("APP_SLACK", SlackMock::APP_TOKEN)
			.run(WITH_APP, |scene| async move {
				let feed = scene.feed("posts").await?;
				let socket = scene
					.world()
					.with(|world: &mut World| {
						world
							.query::<&ProductSocket>()
							.single(world)
							.unwrap()
							.clone()
					})
					.await;
				// the mock's address is nobody's, so it goes no further
				socket.socket.run(feed).await.xpect_err();
				slack.opened().xpect_eq(1);
				OK
			})
			.await
			.unwrap();
	}
}
