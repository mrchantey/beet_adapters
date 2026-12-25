//! [`TwitchSocket`], the connection a user is told what is said on.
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
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

/// Twitch's [EventSub over a WebSocket](https://dev.twitch.tv/docs/eventsub/handling-websocket-events),
/// held open while its tag's `posts` are watched, so no address of this
/// runtime's need be public.
///
/// "There is no replay of events that are lost", so each time it is opened
/// again a [`ChangeEvent::Lost`] says since when.
#[derive(Clone)]
pub(crate) struct TwitchSocket {
	threads: TwitchThreads,
	open: OpenSocket,
	/// When Twitch was last heard, `None` until it is.
	heard: Arc<Mutex<Option<Timestamp>>>,
	/// How late a keepalive may be.
	late: Duration,
}

/// Connects to an address, [`Socket::connect`] but in a test.
type OpenSocket = Arc<
	dyn 'static
		+ Send
		+ Sync
		+ Fn(String) -> LocalBoxedFuture<'static, Result<Socket>>,
>;

/// <https://dev.twitch.tv/docs/eventsub/websocket-reference>
#[derive(Deserialize)]
struct SocketFrame {
	metadata: SocketMetadata,
	#[serde(default)]
	payload: SocketPayload,
}

#[derive(Deserialize)]
struct SocketMetadata {
	message_type: SmolStr,
	#[serde(with = "beet::prelude::timestamp_iso8601")]
	message_timestamp: Timestamp,
}

/// What each kind of frame holds some of.
#[derive(Default, Deserialize)]
struct SocketPayload {
	session: Option<SocketSession>,
	subscription: Option<SocketSubscription>,
	#[serde(default)]
	event: Json,
}

#[derive(Deserialize)]
struct SocketSession {
	id: SmolStr,
	keepalive_timeout_seconds: Option<u64>,
	reconnect_url: Option<String>,
}

#[derive(Deserialize)]
struct SocketSubscription {
	r#type: SmolStr,
	#[serde(default)]
	status: SmolStr,
	condition: SocketCondition,
}

#[derive(Deserialize)]
struct SocketCondition {
	broadcaster_user_id: SmolStr,
}

/// One connection that said its welcome.
struct Session {
	id: SmolStr,
	/// How long it may say nothing.
	patience: Duration,
	write: SocketWrite,
	read: SocketRead,
}

/// Something a subscription told of.
struct Told {
	kind: SmolStr,
	sent: Timestamp,
	event: Json,
}

impl TwitchSocket {
	const URL: &'static str = "wss://eventsub.wss.twitch.tv/ws";
	const SAID: &'static str = "channel.chat.message";
	const REMOVED: &'static str = "channel.chat.message_delete";
	/// How long a new connection may take to say its welcome.
	const WELCOME: Duration = Duration::from_secs(10);
	/// How long Twitch leaves between a [reconnect message](https://dev.twitch.tv/docs/eventsub/handling-websocket-events#reconnect-message)
	/// and closing.
	const RECONNECT: Duration = Duration::from_secs(30);
	/// How often a connection that has nothing to tell says so, asked for.
	const KEEPALIVE: u64 = 30;
	/// As [`late`](Self::late).
	const LATE: Duration = Duration::from_secs(5);
	/// How long to hear one that is to be closed out for.
	const DRAIN: Duration = Duration::from_secs(1);

	pub fn new(threads: TwitchThreads) -> Self {
		Self {
			threads,
			open: Arc::new(|url| {
				Box::pin(async move { Socket::connect(url.as_str()).await })
			}),
			heard: default(),
			late: Self::LATE,
		}
	}

	fn heard(&self) -> std::sync::MutexGuard<'_, Option<Timestamp>> {
		self.heard.lock().unwrap_or_else(PoisonError::into_inner)
	}

	/// Land everything said in each room until the connection closes.
	///
	/// Reading goes on while a message is dealt with, so what waits on Twitch
	/// or a table closes no connection.
	async fn hold(self, feed: ChangeFeed) -> Result {
		// 1. whose rooms, asked before connecting since a connection with no
		// subscription is closed in ten seconds
		let rooms = self.rooms().await?;
		let url = format!(
			"{}?keepalive_timeout_seconds={}",
			Self::URL,
			Self::KEEPALIVE
		);
		let session = self.welcomed(url).await?;
		// 2. be told of each
		let watched = self.subscribe(&session.id, &rooms).await?;
		// 3. say what was missed, now that nothing more is
		let since = *self.heard();
		if let Some(since) = since {
			feed.land(vec![Change {
				id: format!("lost@{}", since.millis()).into(),
				resource: self.resource(),
				event: ChangeEvent::Lost { since },
				body: None,
			}])
			.await?;
		}
		*self.heard() = Some(Timestamp::now());
		// 4. hear it
		let (told, telling) = async_channel::unbounded();
		let reading = async {
			// what was told before it closed is still dealt with
			Ok::<_, BevyError>(self.read(session, watched, told).await)
		};
		let (closed, ()) =
			future::try_zip(reading, self.land(telling, &feed)).await?;
		closed
	}

	async fn rooms(&self) -> Result<Vec<TwitchUser>> {
		let mut rooms = Vec::new();
		let mut page = None;
		loop {
			let found = self.threads.rooms(page).await?;
			rooms.extend(found.items);
			page = found.next;
			if page.is_none() {
				return rooms.xok();
			}
		}
	}

	/// Connect to `url`, and hear its welcome.
	async fn welcomed(&self, url: String) -> Result<Session> {
		let welcome = async {
			let (write, mut read) = (self.open)(url).await?.split();
			loop {
				let Some(frame) = Self::next(&mut read).await? else {
					continue;
				};
				match (
					frame.metadata.message_type.as_str(),
					frame.payload.session,
				) {
					("session_welcome", Some(session)) => {
						return Session {
							id: session.id,
							patience: Duration::from_secs(
								session
									.keepalive_timeout_seconds
									.unwrap_or(Self::KEEPALIVE),
							) + self.late,
							write,
							read,
						}
						.xok::<BevyError>();
					}
					_ => continue,
				}
			}
		};
		async_ext::timeout(Self::WELCOME, welcome)
			.await
			.map_err(|_| bevyhow!("Twitch said no welcome"))?
	}

	/// Be told of what is said in each room and taken out of it, answering the
	/// rooms that is so of
	/// ([Create EventSub Subscription](https://dev.twitch.tv/docs/api/reference/eventsub#create-eventsub-subscription)).
	///
	/// # Errors
	/// Errors where it is so of none.
	async fn subscribe(
		&self,
		session: &str,
		rooms: &[TwitchUser],
	) -> Result<HashSet<SmolStr>> {
		let client = &self.threads.client;
		let me = client.me().await?.id;
		let subscribe = async |kind: &str, room: &TwitchUser| -> Result {
			let request = Request::post("eventsub/subscriptions")
				.with_json_body(&json!({
					"type": kind,
					"version": "1",
					"condition": {
						"broadcaster_user_id": room.id,
						"user_id": me,
					},
					"transport": {
						"method": "websocket",
						"session_id": session,
					},
				}))?;
			match client
				.request("subscribe", request, TwitchClient::repeatable())
				.await
			{
				// made by a request whose answer was lost
				Err(err)
					if TwitchClient::kind(&err)
						== Some(ApiFailureKind::Conflict) =>
				{
					OK
				}
				answer => answer.map(drop),
			}
		};
		let mut watched = HashSet::default();
		let mut refused = None;
		for room in rooms {
			let answer = match subscribe(Self::SAID, room).await {
				Ok(()) => {
					watched.insert(room.id.clone());
					subscribe(Self::REMOVED, room).await
				}
				Err(err) => Err(err),
			};
			match answer {
				Ok(()) => {}
				// the user is banned there, or in too many rooms
				Err(err)
					if TwitchClient::kind(&err)
						== Some(ApiFailureKind::Forbidden) =>
				{
					warn!("the chat of `{}` is not told of: {err}", room.login);
					refused = Some(err);
				}
				Err(err) => return Err(err),
			}
		}
		match (watched.is_empty(), refused) {
			(true, Some(err)) => Err(err),
			(true, None) => bevybail!("there is no chat to be told of"),
			(false, _) => watched.xok(),
		}
	}

	/// The next frame, `None` for one that is not Twitch's own to read.
	///
	/// # Errors
	/// Errors once the connection closes.
	async fn next(read: &mut SocketRead) -> Result<Option<SocketFrame>> {
		let text = match read.next().await {
			Some(Ok(Frame::Text(text))) => text,
			Some(Ok(Frame::Close(Some(close)))) => bevybail!(
				"Twitch closed the connection: {} {}",
				close.code,
				close.reason
			),
			Some(Ok(Frame::Close(None))) | None => {
				bevybail!("Twitch closed the connection")
			}
			Some(Ok(_)) => return None.xok(),
			Some(Err(err)) => return Err(err),
		};
		match serde_json::from_str::<SocketFrame>(&text) {
			Ok(frame) => Some(frame).xok(),
			Err(err) => {
				warn!("twitch: a frame was passed over: {err}");
				None.xok()
			}
		}
	}

	/// Hear every frame, `watched` being the rooms told of, until it closes.
	async fn read(
		&self,
		mut session: Session,
		mut watched: HashSet<SmolStr>,
		told: Sender<Told>,
	) -> Result {
		loop {
			let next = Self::next(&mut session.read);
			let Ok(frame) = async_ext::timeout(session.patience, next).await
			else {
				bevybail!(
					"Twitch has said nothing for {} seconds",
					session.patience.as_secs()
				);
			};
			// a control frame resets no timer, and is answered as it is read
			let Some(frame) = frame? else { continue };
			*self.heard() = Some(Timestamp::now());
			if let Some(url) = self.hear(frame, &mut watched, &told).await? {
				let next = self.reopen(url, &mut session, &mut watched, &told);
				session = next.await?;
			}
		}
	}

	/// Deal with one frame, answering the address to go on at where it names
	/// one.
	async fn hear(
		&self,
		frame: SocketFrame,
		watched: &mut HashSet<SmolStr>,
		told: &Sender<Told>,
	) -> Result<Option<String>> {
		let SocketFrame { metadata, payload } = frame;
		match (metadata.message_type.as_str(), payload) {
			// the token is to be validated each hour it is used
			("session_keepalive", _) => {
				self.threads.client.me().await?;
			}
			(
				"notification",
				SocketPayload {
					subscription: Some(subscription),
					event,
					..
				},
			) => {
				told.send(Told {
					kind: subscription.r#type,
					sent: metadata.message_timestamp,
					event,
				})
				.await
				.ok();
			}
			(
				"session_reconnect",
				SocketPayload {
					session: Some(session),
					..
				},
			) => {
				return session.reconnect_url.xok();
			}
			(
				"revocation",
				SocketPayload {
					subscription: Some(subscription),
					..
				},
			) => {
				let room = &subscription.condition.broadcaster_user_id;
				let why = &subscription.status;
				warn!("Twitch tells no more of the chat `{room}`: {why}");
				if subscription.r#type == Self::SAID {
					watched.remove(room);
				}
				if watched.is_empty() {
					bevybail!("Twitch tells of no chat any more: {why}");
				}
			}
			_ => {}
		}
		None.xok()
	}

	/// Go on at `url`, whose connection has the subscriptions of `old`, which
	/// is heard until that says its welcome and then closed.
	async fn reopen(
		&self,
		url: String,
		old: &mut Session,
		watched: &mut HashSet<SmolStr>,
		told: &Sender<Told>,
	) -> Result<Session> {
		// 1. both at once, the old one closing being no end of the new
		let hearing = async {
			while let Ok(frame) = Self::next(&mut old.read).await {
				if let Some(frame) = frame {
					self.hear(frame, watched, told).await?;
				}
			}
			future::pending::<Result<Session>>().await
		};
		let next = future::or(self.welcomed(url), hearing);
		let next = async_ext::timeout(Self::RECONNECT, next)
			.await
			.map_err(|_| bevyhow!("Twitch took too long to reconnect"))??;
		// 2. what the old one had yet to say
		while let Ok(Ok(frame)) =
			async_ext::timeout(Self::DRAIN, Self::next(&mut old.read)).await
		{
			if let Some(frame) = frame {
				self.hear(frame, watched, told).await?;
			}
		}
		old.write.close(None).await.ok();
		next.xok()
	}

	/// Land what is told, in order.
	async fn land(&self, telling: Receiver<Told>, feed: &ChangeFeed) -> Result {
		while let Ok(told) = telling.recv().await {
			let change = match told.kind.as_str() {
				Self::SAID => self.threads.said(told.event, told.sent).await,
				Self::REMOVED => self.threads.removed(told.event).await,
				_ => None.xok(),
			};
			match change {
				Ok(Some(change)) => feed.land(vec![change]).await?,
				Ok(None) => {}
				// one that will not read stops no other
				Err(err) if err.is::<serde_json::Error>() => {
					warn!("something said in a chat was passed over: {err}")
				}
				Err(err) => return Err(err),
			}
		}
		OK
	}
}

impl ProductProvider for TwitchSocket {
	fn id(&self) -> &'static str { Twitch::ID }
	fn describe(&self) -> String {
		format!("{} socket", self.threads.describe())
	}
}

impl ChangeSocket for TwitchSocket {
	fn resource(&self) -> SmolStr { "posts".into() }
	fn run(&self, feed: ChangeFeed) -> Reply {
		// a socket is read on the thread that opened it, as its feed's is
		Box::pin(SendWrapper::new(self.clone().hold(feed)))
	}
}

#[cfg(test)]
pub(crate) mod test {
	use super::*;
	use crate::mock::TwitchMock;
	use crate::mock::with_scene;
	use std::collections::VecDeque;

	/// Twitch's end of a connection.
	pub(crate) struct Peer {
		write: Sender<Frame>,
		read: Receiver<Frame>,
	}

	/// <https://dev.twitch.tv/docs/eventsub/websocket-reference>
	fn frame(kind: &str, payload: Json) -> Json {
		json!({
			"metadata": {
				"message_id": "befa7b53-d79d-478f-86b9-120f112b044e",
				"message_type": kind,
				"message_timestamp": "2026-12-25T09:30:10.634234626Z",
			},
			"payload": payload,
		})
	}

	/// A subscription's part of a notification or a revocation.
	fn subscription(kind: &str, room: &str, status: &str) -> Json {
		json!({
			"id": "f1c2a387-161a-49f9-a165-0f21d7a4e1c4",
			"status": status,
			"type": kind,
			"version": "1",
			"cost": 0,
			"condition": {
				"broadcaster_user_id": room, "user_id": TwitchMock::ME,
			},
			"transport": { "method": "websocket", "session_id": "one" },
			"created_at": "2026-12-25T09:30:00Z",
		})
	}

	/// `text`, said in the user's own room by `user` after mentioning them
	/// ([Channel Chat Message Event](https://dev.twitch.tv/docs/eventsub/reference/chat)).
	pub(crate) fn mention(id: &str, user: &str, text: &str) -> Json {
		let mut fragments = vec![json!({
			"type": "mention", "text": "@Beetmania", "cheermote": null,
			"emote": null, "mention": {
				"user_id": TwitchMock::ME,
				"user_name": "Beetmania",
				"user_login": TwitchMock::LOGIN,
			},
		})];
		fragments.push(json!({
			"type": "text", "text": format!(" {text}"), "cheermote": null,
			"emote": null, "mention": null,
		}));
		json!({
			"broadcaster_user_id": TwitchMock::ME,
			"broadcaster_user_login": TwitchMock::LOGIN,
			"broadcaster_user_name": "Beetmania",
			"chatter_user_id": user,
			"chatter_user_login": "billy",
			"chatter_user_name": "Billy",
			"message_id": id,
			"message": {
				"text": format!("@Beetmania {text}"), "fragments": fragments,
			},
			"color": "#00FF7F",
			"badges": [],
			"message_type": "text",
			"cheer": null,
			"reply": null,
			"channel_points_custom_reward_id": null,
			"source_broadcaster_user_id": null,
			"source_message_id": null,
			"source_badges": null,
		})
	}

	impl Peer {
		async fn send(&self, frame: Json) {
			self.write.send(Frame::Text(frame.to_string())).await.ok();
		}

		pub(crate) async fn welcome(&self, id: &str, keepalive: u64) {
			self.send(frame(
				"session_welcome",
				json!({ "session": {
					"id": id,
					"status": "connected",
					"connected_at": "2026-12-25T09:30:00Z",
					"keepalive_timeout_seconds": keepalive,
					"reconnect_url": null,
				}}),
			))
			.await;
		}

		pub(crate) async fn tell(&self, kind: &str, event: Json) {
			let mut told = frame(
				"notification",
				json!({
					"subscription": subscription(
						kind, TwitchMock::ME, "enabled",
					),
					"event": event,
				}),
			);
			told["metadata"]["subscription_type"] = kind.into();
			told["metadata"]["subscription_version"] = "1".into();
			self.send(told).await;
		}

		pub(crate) async fn say(&self, event: Json) {
			self.tell(TwitchSocket::SAID, event).await;
		}
	}

	pub(crate) struct Setup {
		twitch: TwitchMock,
		socket: TwitchSocket,
		feed: ChangeFeed,
		/// Each address connected to.
		urls: Arc<Mutex<Vec<String>>>,
		/// The ends of the connections to come, the next first.
		coming: Arc<Mutex<VecDeque<Socket>>>,
	}

	impl Setup {
		pub(crate) fn new(
			twitch: TwitchMock,
			client: TwitchClient,
			feed: ChangeFeed,
		) -> Result<Self> {
			let urls = Arc::<Mutex<Vec<String>>>::default();
			let coming = Arc::<Mutex<VecDeque<Socket>>>::default();
			let threads = TwitchThreads::new(client, &["Robin_Reed".into()])?;
			let mut socket = TwitchSocket::new(threads);
			let (asked, ends) = (urls.clone(), coming.clone());
			socket.open = Arc::new(move |url| {
				asked.lock().unwrap().push(url);
				let end = ends.lock().unwrap().pop_front();
				Box::pin(async move {
					end.ok_or_else(|| bevyhow!("nobody is there"))
				})
			});
			Self {
				twitch,
				socket,
				feed,
				urls,
				coming,
			}
			.xok()
		}

		/// The other end of the next connection.
		fn peer(&self) -> Peer {
			let (write, inbound) = async_channel::unbounded();
			let (outbound, read) = async_channel::unbounded();
			self.coming
				.lock()
				.unwrap()
				.push_back(Socket::channel(outbound, inbound));
			Peer { write, read }
		}

		/// Hold a connection whose other end is `peer`, answering how it ended.
		pub(crate) async fn hold(
			&self,
			peer: impl AsyncFnOnce(&Peer),
		) -> Result {
			let end = self.peer();
			let held = self.socket.clone().hold(self.feed.clone());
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

		/// Wait until `count` changes have landed.
		async fn lands(&self, count: u64) {
			for _ in 0..500 {
				if self.landed().await.unwrap() >= count {
					return;
				}
				time_ext::sleep_millis(5).await;
			}
			panic!("{count} changes never landed");
		}
	}

	async fn run(test: impl 'static + AsyncFnOnce(Setup) -> Result) {
		let twitch = TwitchMock::new();
		let watch = r#"watch=["posts"]"#;
		with_scene(&twitch.clone(), watch, |scene| async move {
			let feed = scene.feed("posts").await?;
			let client = scene.own::<TwitchClient>().await?;
			test(Setup::new(twitch, client, feed)?).await
		})
		.await;
	}

	/// Each thing said and taken out lands once, and the user's own words do
	/// not.
	#[beet::test(timeout_ms = 30_000)]
	async fn what_it_is_told_lands_once() {
		run(async |setup| {
			setup
				.hold(async |peer| {
					peer.welcome("one", 30).await;
					peer.say(mention("a", TwitchMock::BILLY, "hello")).await;
					// "Twitch sends messages at least once"
					peer.say(mention("a", TwitchMock::BILLY, "hello")).await;
					// nor in a room that shares its chat
					let mut shared = mention("z", TwitchMock::BILLY, "hello");
					shared["broadcaster_user_id"] = TwitchMock::ROBIN.into();
					shared["source_broadcaster_user_id"] =
						TwitchMock::ME.into();
					shared["source_message_id"] = "a".into();
					peer.say(shared).await;
					peer.say(mention("b", TwitchMock::ME, "hello")).await;
					peer.send(frame("session_keepalive", json!({}))).await;
					// what is not Twitch's own, or not known, ends nothing
					peer.write.send(Frame::Text("{}".into())).await.ok();
					peer.send(frame("session_party", json!({}))).await;
					peer.say(json!({ "message_id": "c" })).await;
					peer.tell(
						TwitchSocket::REMOVED,
						json!({
							"broadcaster_user_id": TwitchMock::ME,
							"broadcaster_user_name": "Beetmania",
							"broadcaster_user_login": TwitchMock::LOGIN,
							"target_user_id": TwitchMock::BILLY,
							"target_user_name": "Billy",
							"target_user_login": "billy",
							"message_id": "a",
						}),
					)
					.await;
				})
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("closed the connection");
			setup.landed().await?.xpect_eq(2);
			// both kinds, of both rooms, in the one session
			let subscriptions = setup.twitch.state().subscriptions.clone();
			subscriptions.len().xpect_eq(4);
			subscriptions
				.iter()
				.all(|(session, ..)| session == "one")
				.xpect_true();
			setup.urls.lock().unwrap()[0].as_str().xpect_eq(
				"wss://eventsub.wss.twitch.tv/ws?keepalive_timeout_seconds=30",
			);
			OK
		})
		.await;
	}

	/// A mention and a reply are to the user, and nothing else in any room.
	#[beet::test]
	async fn tells_whom_it_is_said_to() {
		run(async |setup| {
			let threads = &setup.socket.threads;
			let sent = Timestamp::from_secs(1_790_000_000);
			let reply = |user: &str| {
				let mut said = mention("a", TwitchMock::BILLY, "hello");
				said["message"]["fragments"] = json!([]);
				said["reply"] = json!({
					"parent_message_id": "parent",
					"parent_message_body": "hi",
					"parent_user_id": user,
					"parent_user_name": "Somebody",
					"parent_user_login": "somebody",
					"thread_message_id": "parent",
					"thread_user_id": user,
					"thread_user_name": "Somebody",
					"thread_user_login": "somebody",
				});
				said
			};
			let mut to_nobody = reply(TwitchMock::ME);
			to_nobody["reply"] = Json::Null;
			for (said, is_addressed, reply_to) in [
				(mention("a", TwitchMock::BILLY, "hello"), true, None),
				(reply(TwitchMock::ME), true, Some("parent")),
				(reply(TwitchMock::ROBIN), false, Some("parent")),
				(to_nobody, false, None),
			] {
				let change = threads.said(said, sent).await?.unwrap();
				let arrival = PostArrival::from_change(&change)?;
				arrival.addressed.xpect_eq(is_addressed);
				let PostEvent::Posted(post) = arrival.event else {
					bevybail!("it was said");
				};
				post.reply_to
					.as_ref()
					.map(VendorPostId::as_str)
					.xpect_eq(reply_to);
			}
			OK
		})
		.await;
	}

	/// What was said while it was closed is gone, which is said once it is
	/// open again and never the first time.
	#[beet::test(timeout_ms = 30_000)]
	async fn says_what_was_lost() {
		run(async |setup| {
			let welcomed = async |peer: &Peer| peer.welcome("one", 30).await;
			setup.hold(welcomed).await.xpect_err();
			setup.landed().await?.xpect_eq(0);
			setup
				.hold(async |peer| {
					peer.welcome("two", 30).await;
					peer.say(mention("a", TwitchMock::BILLY, "hello")).await;
				})
				.await
				.xpect_err();
			setup.landed().await?.xpect_eq(2);
			OK
		})
		.await;
	}

	/// A connection told to go elsewhere is heard to its end, and nothing is
	/// lost, said twice or subscribed to again.
	#[beet::test(timeout_ms = 30_000)]
	async fn goes_on_elsewhere() {
		const ELSEWHERE: &str = "wss://eventsub.wss.twitch.tv/ws?reconnect=1";
		run(async |setup| {
			setup
				.hold(async |old| {
					let new = setup.peer();
					old.welcome("one", 30).await;
					old.send(frame(
						"session_reconnect",
						json!({ "session": {
							"id": "one",
							"status": "reconnecting",
							"connected_at": "2026-12-25T09:30:00Z",
							"keepalive_timeout_seconds": null,
							"reconnect_url": ELSEWHERE,
						}}),
					))
					.await;
					// said before the new one says its welcome
					old.say(mention("a", TwitchMock::BILLY, "hello")).await;
					setup.lands(1).await;
					new.welcome("one", 30).await;
					new.say(mention("b", TwitchMock::BILLY, "hello")).await;
					setup.lands(2).await;
					// and the old one is closed
					matches!(old.read.recv().await.unwrap(), Frame::Close(_))
						.xpect_true();
				})
				.await
				.xpect_err();
			setup.landed().await?.xpect_eq(2);
			setup.twitch.state().subscriptions.len().xpect_eq(4);
			setup.urls.lock().unwrap()[1].as_str().xpect_eq(ELSEWHERE);
			OK
		})
		.await;
	}

	/// "If your client doesn't receive an event or keepalive message for longer
	/// than keepalive_timeout_seconds", the connection is lost.
	#[beet::test(timeout_ms = 30_000)]
	async fn hears_a_silence() {
		run(async |mut setup| {
			setup.socket.late = Duration::from_millis(50);
			setup
				.hold(async |peer| {
					peer.welcome("one", 0).await;
					peer.read.recv().await.ok();
				})
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("said nothing");
			OK
		})
		.await;
	}

	/// A room Twitch tells no more of ends nothing while there is another, and
	/// the code it closed for is said.
	#[beet::test(timeout_ms = 30_000)]
	async fn a_room_may_end() {
		run(async |setup| {
			let revoked = |room: &str| {
				frame(
					"revocation",
					json!({ "subscription": subscription(
						TwitchSocket::SAID, room, "user_removed",
					)}),
				)
			};
			setup
				.hold(async |peer| {
					peer.welcome("one", 30).await;
					peer.send(revoked(TwitchMock::ROBIN)).await;
					peer.say(mention("a", TwitchMock::BILLY, "hello")).await;
					setup.lands(1).await;
					peer.send(revoked(TwitchMock::ME)).await;
					peer.read.recv().await.ok();
				})
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("no chat any more: user_removed");
			OK
		})
		.await;
	}

	/// A room the user is banned from is left out, and where every one is the
	/// reason is Twitch's.
	#[beet::test(timeout_ms = 30_000)]
	async fn leaves_out_a_ban() {
		run(async |setup| {
			setup.twitch.state().banned = vec![TwitchMock::ROBIN.into()];
			setup
				.hold(async |peer| {
					peer.welcome("one", 30).await;
					peer.say(mention("a", TwitchMock::BILLY, "hello")).await;
				})
				.await
				.xpect_err();
			setup.landed().await?.xpect_eq(1);
			setup.twitch.state().banned.push(TwitchMock::ME.into());
			let err = setup
				.hold(async |peer| {
					peer.welcome("two", 30).await;
					peer.read.recv().await.ok();
				})
				.await
				.unwrap_err();
			TwitchClient::kind(&err).xpect_eq(Some(ApiFailureKind::Forbidden));
			OK
		})
		.await;
	}
}
