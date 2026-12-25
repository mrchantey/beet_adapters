//! [`DiscordGateway`], the one connection a bot is told everything on.
use crate::prelude::*;
use beet::exports::SendWrapper;
use beet::exports::async_channel;
use beet::exports::async_channel::Receiver;
use beet::exports::async_channel::Sender;
use beet::exports::futures_lite::StreamExt;
use beet::exports::futures_lite::future;
use beet::net::prelude::sockets::CloseFrame;
use beet::net::prelude::sockets::Message as Frame;
use beet::net::prelude::sockets::Socket;
use beet::net::prelude::sockets::SocketRead;
use beet::net::prelude::sockets::SocketWrite;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use twilight_model::gateway::Intents;
use twilight_model::gateway::OpCode;
use twilight_model::gateway::event::DispatchEvent;
use twilight_model::gateway::event::GatewayEvent;
use twilight_model::gateway::payload::incoming::GuildCreate;
use twilight_model::id::marker::MessageMarker;

/// Discord's gateway, <https://docs.discord.com/developers/events/gateway>,
/// held open while its tag's `posts` are watched.
///
/// Each message, edit and deletion lands in the feed, and with a
/// [`DiscordCommands`] beside it each command is answered. A connection that
/// drops is taken up where it left off, Discord sending what it missed.
#[derive(Clone)]
pub(crate) struct DiscordGateway {
	link: DiscordLink,
	tag: AsyncEntity,
	token: StoredSecret,
}

/// An event and its place in the session, a resumed one going on after it.
type Numbered = (u64, DispatchEvent);

impl DiscordGateway {
	const URL: &'static str = "wss://gateway.discord.gg";
	/// The version and encoding, which a resumed connection gives again.
	const QUERY: &'static str = "/?v=10&encoding=json";
	/// How long a new connection may say nothing.
	const HELLO: Duration = Duration::from_secs(30);

	pub fn new(
		link: DiscordLink,
		tag: AsyncEntity,
		token: StoredSecret,
	) -> Self {
		Self { link, tag, token }
	}

	/// The gateway events read: guilds and their channels, messages and their
	/// content. Interactions need no intent.
	pub fn intents() -> Intents {
		Intents::GUILDS
			| Intents::GUILD_MESSAGES
			| Intents::DIRECT_MESSAGES
			| Intents::MESSAGE_CONTENT
	}

	async fn connect(self, feed: ChangeFeed) -> Result {
		let socket = self.open(|url| Socket::connect(url)).await?;
		self.hold(socket, feed).await
	}

	/// A socket by `connect` to where the session resumes, else to
	/// [`Self::URL`], where a new one starts.
	///
	/// A session whose own address cannot be reached is given up only once the
	/// other can be, so losing the network for a while loses no session.
	async fn open<Fut: Future<Output = Result<Socket>>>(
		&self,
		connect: impl Fn(String) -> Fut,
	) -> Result<Socket> {
		let address = |base: &str| {
			format!("{}{}", base.trim_end_matches('/'), Self::QUERY)
		};
		let Some(session) = self.link.session() else {
			return connect(address(Self::URL)).await;
		};
		match connect(address(&session.url)).await {
			Ok(socket) => socket.xok(),
			Err(err) => {
				let socket = connect(address(Self::URL)).await?;
				debug!("the session cannot be resumed, starting anew: {err}");
				self.link.set_session(None);
				socket.xok()
			}
		}
	}

	/// Answer everything `socket` tells until it closes.
	///
	/// Reading and beating go on while an event is dealt with, since Discord
	/// closes a connection that misses a beat.
	async fn hold(self, socket: Socket, feed: ChangeFeed) -> Result {
		let (told, events) = async_channel::unbounded::<Numbered>();
		let (write, read) = socket.split();
		let reading = async {
			let connection = GatewayConnection {
				gateway: &self,
				write,
				read,
				told,
				sequence: None,
			};
			// what was told before it closed is still dealt with
			Ok::<_, BevyError>(connection.run().await)
		};
		let (closed, ()) =
			future::try_zip(reading, self.answer(events, &feed)).await?;
		closed
	}

	/// Deal with each event in order, so a session is never resumed past one
	/// that did not land.
	async fn answer(
		&self,
		events: Receiver<Numbered>,
		feed: &ChangeFeed,
	) -> Result {
		while let Ok((sequence, event)) = events.recv().await {
			self.told(sequence, event, feed).await?;
			self.link.set_sequence(sequence);
		}
		OK
	}

	async fn told(
		&self,
		sequence: u64,
		event: DispatchEvent,
		feed: &ChangeFeed,
	) -> Result {
		let link = &self.link;
		match event {
			DispatchEvent::Ready(ready) => {
				let bot = DiscordBot::new(&ready.user);
				info!("discord bot ready: {}", bot.name());
				link.set_me(bot.clone());
				self.tag.insert(bot).await?;
				DiscordCommands::register(&self.tag, ready.application.id)
					.await?;
				link.set_session(Some(GatewaySession {
					session: Session::new(sequence, ready.session_id.clone()),
					url: ready.resume_gateway_url.clone(),
				}));
			}
			// ---- the channels there are ----
			DispatchEvent::GuildCreate(guild) => {
				if let GuildCreate::Available(guild) = *guild {
					link.remember(
						Some(guild.id),
						guild.channels.into_iter().chain(guild.threads),
					);
				}
			}
			DispatchEvent::ChannelCreate(channel) => {
				link.remember(None, [channel.0]);
			}
			DispatchEvent::ChannelUpdate(channel) => {
				link.remember(None, [channel.0]);
			}
			DispatchEvent::ThreadCreate(thread) => {
				link.remember(None, [thread.0]);
			}
			DispatchEvent::ThreadUpdate(thread) => {
				link.remember(None, [thread.0]);
			}
			DispatchEvent::ThreadListSync(sync) => {
				link.remember(Some(sync.guild_id), sync.threads);
			}
			DispatchEvent::ChannelDelete(channel) => link.forget(channel.id),
			DispatchEvent::ThreadDelete(thread) => link.forget(thread.id),
			// ---- what is said ----
			DispatchEvent::MessageCreate(message) => {
				let prefix = DiscordCommands::prefix(&self.tag).await;
				let prefix = prefix.as_deref();
				let said = link.said(&message, prefix, PostEvent::Posted).await;
				match Self::readable(said)? {
					Some(DiscordSaid::Command(line)) => {
						DiscordCommands::answer_message(
							&self.tag, line, message.0,
						)
						.await?
					}
					Some(DiscordSaid::Post(arrival)) => {
						let id = message.id.to_string();
						feed.land(vec![arrival.into_change(id.into())]).await?;
					}
					_ => {}
				}
			}
			// with no such time it is Discord's own change, ie a link's embed
			DispatchEvent::MessageUpdate(message)
				if message.edited_timestamp.is_some() =>
			{
				let prefix = DiscordCommands::prefix(&self.tag).await;
				let change = link
					.change(&message, prefix.as_deref(), PostEvent::Edited)
					.await;
				if let Some(change) = Self::readable(change)?.flatten() {
					feed.land(vec![change]).await?;
				}
			}
			DispatchEvent::MessageDelete(gone) => {
				self.gone(gone.channel_id, &[gone.id], feed).await?;
			}
			DispatchEvent::MessageDeleteBulk(gone) => {
				self.gone(gone.channel_id, &gone.ids, feed).await?;
			}
			DispatchEvent::InteractionCreate(interaction) => {
				DiscordCommands::answer_interaction(&self.tag, interaction.0)
					.await?;
			}
			_ => {}
		}
		OK
	}

	/// Land the deletion of `posts`, by whom Discord does not say.
	async fn gone(
		&self,
		channel: Id<ChannelMarker>,
		posts: &[Id<MessageMarker>],
		feed: &ChangeFeed,
	) -> Result {
		let channel = self.link.channel(channel).await;
		let Some(channel) = Self::readable(channel)? else {
			return OK;
		};
		let thread = self.link.thread_of(&channel)?;
		let changes = posts
			.iter()
			.map(|post| {
				PostArrival {
					product: Discord::ID.into(),
					account: self.link.account().clone(),
					thread: thread.clone(),
					event: PostEvent::Deleted {
						author: None,
						post: DiscordIds::post(*post)?,
					},
					addressed: false,
				}
				.into_change(format!("{post}@deleted").into())
				.xok()
			})
			.collect::<Result<_>>()?;
		feed.land(changes).await
	}

	/// `None` where Discord will not tell of the channel something was said
	/// in, ie one gone since, which would otherwise be asked after for good.
	fn readable<T>(answer: Result<T>) -> Result<Option<T>> {
		match answer {
			Ok(answer) => answer.xsome().xok(),
			Err(err) if DiscordPosts::is_closed(&err) => {
				warn!("something said in a channel was passed over: {err}");
				None.xok()
			}
			Err(err) => Err(err),
		}
	}
}

impl ProductProvider for DiscordGateway {
	fn id(&self) -> &'static str { Discord::ID }
	fn describe(&self) -> String {
		format!("discord `{}` gateway", self.link.account())
	}
}

impl ChangeSocket for DiscordGateway {
	fn resource(&self) -> SmolStr { DiscordPosts::RESOURCE.into() }
	fn run(&self, feed: ChangeFeed) -> Reply {
		// a socket is read on the thread that opened it, as its feed's is
		Box::pin(SendWrapper::new(self.clone().connect(feed)))
	}
}

/// One connection, from its hello to its close.
struct GatewayConnection<'a> {
	gateway: &'a DiscordGateway,
	write: SocketWrite,
	read: SocketRead,
	told: Sender<Numbered>,
	/// The last event heard, which each beat says.
	sequence: Option<u64>,
}

/// What a frame leaves to do.
enum Heard {
	/// Nothing.
	Read,
	/// Discord wants a beat now.
	Beat,
	/// Discord heard the last one.
	Beaten,
	/// Close, and take the session up again.
	Leave,
}

impl GatewayConnection<'_> {
	/// Any code but 1000 and 1001 leaves the session to be resumed, as
	/// <https://docs.discord.com/developers/events/gateway#initiating-a-disconnect>
	/// has it.
	const LEAVING: u16 = 4_000;

	/// Read and beat until it closes.
	async fn run(mut self) -> Result {
		// 1. how often it wants to hear from us
		let interval = async_ext::timeout(DiscordGateway::HELLO, self.hello())
			.await
			.map_err(|_| bevyhow!("the gateway said no hello"))??;
		// 2. who this is, or which session goes on
		self.introduce().await?;
		// 3. a first beat somewhere within the interval, then one each
		let first = interval.mul_f64(rand::random::<f64>());
		let mut beat_at = Instant::now() + first;
		let mut is_heard = true;
		loop {
			let left = beat_at.saturating_duration_since(Instant::now());
			let frame = match left.is_zero() {
				true => None,
				false => {
					future::or(async { Some(self.read.next().await) }, async {
						time_ext::sleep(left).await;
						None
					})
					.await
				}
			};
			let heard = match frame {
				Some(frame) => self.hear(frame).await?,
				// a connection that answers no beat is dead
				None if !is_heard => {
					debug!("discord: a heartbeat was not answered");
					Heard::Leave
				}
				None => {
					is_heard = false;
					beat_at = Instant::now() + interval;
					Heard::Beat
				}
			};
			match heard {
				Heard::Read => {}
				Heard::Beaten => is_heard = true,
				Heard::Beat => {
					self.send(OpCode::Heartbeat, self.sequence).await?;
				}
				Heard::Leave => {
					self.write
						.close(Some(CloseFrame {
							code: Self::LEAVING,
							reason: "resuming".into(),
						}))
						.await
						.ok();
					return OK;
				}
			}
		}
	}

	async fn hello(&mut self) -> Result<Duration> {
		loop {
			let frame = self.read.next().await;
			if let Some(GatewayEvent::Hello(hello)) = self.event(frame)? {
				return Duration::from_millis(hello.heartbeat_interval).xok();
			}
		}
	}

	/// Resume the session there was, else identify.
	async fn introduce(&mut self) -> Result {
		let token = self.gateway.token.get().await?.ok_or_else(|| {
			bevyhow!("{} holds no key", self.gateway.token.describe())
		})?;
		let token = token.expose().trim();
		match self.gateway.link.session() {
			Some(GatewaySession { session, .. }) => {
				self.sequence = Some(session.sequence());
				self.send(
					OpCode::Resume,
					serde_json::json!({
						"token": token,
						"session_id": session.id(),
						"seq": session.sequence(),
					}),
				)
				.await
			}
			None => {
				self.send(
					OpCode::Identify,
					serde_json::json!({
						"token": token,
						"intents": DiscordGateway::intents(),
						"properties": {
							"os": "linux",
							"browser": "beet",
							"device": "beet",
						},
					}),
				)
				.await
			}
		}
	}

	async fn send(&mut self, op: OpCode, data: impl Serialize) -> Result {
		let frame = serde_json::json!({ "op": op, "d": data }).to_string();
		self.write.send(Frame::Text(frame)).await
	}

	async fn hear(&mut self, frame: Option<Result<Frame>>) -> Result<Heard> {
		match self.event(frame)? {
			Some(GatewayEvent::Dispatch(sequence, event)) => {
				self.sequence = Some(sequence);
				self.told.send((sequence, event)).await.ok();
				Heard::Read
			}
			Some(GatewayEvent::Heartbeat) => Heard::Beat,
			Some(GatewayEvent::HeartbeatAck) => Heard::Beaten,
			Some(GatewayEvent::Reconnect) => Heard::Leave,
			Some(GatewayEvent::InvalidateSession(can_resume)) => {
				if !can_resume {
					self.gateway.link.set_session(None);
				}
				bevybail!("discord ended the session")
			}
			Some(GatewayEvent::Hello(_)) | None => Heard::Read,
		}
		.xok()
	}

	/// The event `frame` holds, `None` for one of a kind not known, and an
	/// error where the connection is over.
	fn event(
		&mut self,
		frame: Option<Result<Frame>>,
	) -> Result<Option<GatewayEvent>> {
		let text = match frame {
			Some(Ok(Frame::Text(text))) => text,
			Some(Ok(Frame::Close(close))) => return Err(self.closed(close)),
			Some(Ok(_)) => return None.xok(),
			Some(Err(err)) => return Err(err),
			None => bevybail!("the gateway closed"),
		};
		match parse_gateway_event(&text) {
			Ok(event) => event.xsome().xok(),
			// its place in the session is still taken
			Err(err) => {
				let payload = serde_json::from_str::<GatewayPayload>(&text);
				if let Ok(GatewayPayload { s: Some(at), t, .. }) = payload {
					self.sequence = Some(at);
					debug!("discord: an event `{t:?}` was passed over: {err}");
				}
				None.xok()
			}
		}
	}

	/// What a close means for the session, and to whoever reads the log.
	fn closed(&self, close: Option<CloseFrame>) -> BevyError {
		let Some(CloseFrame { code, reason }) = close else {
			return bevyhow!("the gateway closed");
		};
		let action = CloseAction::from_code(code);
		if action != CloseAction::Resume {
			self.gateway.link.set_session(None);
		}
		let why = match code {
			4_004 => ": the bot's token was refused",
			4_014 => {
				": turn on the message content intent, under Bot in Discord's \
				 developer portal"
			}
			_ => "",
		};
		let closed = format!("the gateway closed with {code} {reason}{why}");
		match action {
			// one Discord says not to reconnect after
			CloseAction::Fatal => WatchEnded(closed).into(),
			_ => bevyhow!("{closed}"),
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use crate::mock::DiscordMock;
	use beet_adapters_core::testing::MockScene;
	use beet_adapters_core::testing::MockTransport;
	use serde_json::Value as Json;
	use serde_json::json;

	/// Discord's end of a connection.
	struct Peer {
		write: Sender<Frame>,
		read: Receiver<Frame>,
		sequence: u64,
	}

	impl Peer {
		async fn send(&self, frame: Json) {
			self.write.send(Frame::Text(frame.to_string())).await.ok();
		}

		/// <https://docs.discord.com/developers/events/gateway-events#hello>
		async fn hello(&self, interval: u64) {
			self.send(json!({
				"op": 10,
				"d": { "heartbeat_interval": interval },
				"s": null,
				"t": null,
			}))
			.await;
		}

		/// <https://docs.discord.com/developers/events/gateway-events#payload-structure>
		async fn tell(&mut self, name: &str, data: Json) {
			self.sequence += 1;
			let sequence = self.sequence;
			self.send(json!({ "op": 0, "d": data, "s": sequence, "t": name }))
				.await;
		}

		/// <https://docs.discord.com/developers/events/gateway-events#ready>
		async fn ready(&mut self) {
			let application = DiscordMock::APPLICATION.to_string();
			self.tell(
				"READY",
				json!({
					"v": 10,
					"user": DiscordMock::user(DiscordMock::BOT),
					"guilds": [],
					"session_id": "a-session",
					"resume_gateway_url": "wss://resume.example.com",
					"application": { "id": application, "flags": 0 },
				}),
			)
			.await;
		}

		/// <https://docs.discord.com/developers/events/gateway-events#message-create>
		async fn message(&mut self, id: u64, author: u64, content: &str) {
			let mut message =
				DiscordMock::message(id, DiscordMock::GENERAL, author, content);
			message["guild_id"] = json!(DiscordMock::GUILD.to_string());
			self.tell("MESSAGE_CREATE", message).await;
		}

		/// The next frame of the bot's that is not a beat.
		async fn heard(&self) -> Json {
			loop {
				match self.read.recv().await.unwrap() {
					Frame::Text(text) => {
						let frame =
							serde_json::from_str::<Json>(&text).unwrap();
						if frame["op"] != 1 {
							return frame;
						}
					}
					other => panic!("it sent {other:?}"),
				}
			}
		}

		async fn close(&self, code: u16) {
			let reason = String::new();
			let close = CloseFrame { code, reason };
			self.write.send(Frame::Close(Some(close))).await.ok();
		}
	}

	/// A bot whose router also answers commands.
	const COMMANDS: &str = r#"
<DiscordAccount bx:ref="bot" name="bot" secret="BOT_DISCORD"/>
<Router>
	<Discord account=$entity:bot watch=["posts"] {(PostArrivals, DiscordCommands)}/>
	<Route path="whoami" {WhoAmI}/>
	<Route path="uptime" {Uptime}/>
</Router>
"#;

	struct Setup {
		gateway: DiscordGateway,
		feed: ChangeFeed,
	}

	impl Setup {
		async fn new(scene: &MockScene) -> Result<Self> {
			let feed = scene.feed("posts").await?;
			let tag = feed.tag().clone();
			let http = tag.get_cloned::<DiscordHttpClient>().await?;
			let account = tag.get_cloned::<Discord>().await?.account;
			let account = scene
				.world()
				.entity(account)
				.get_cloned::<VendorAccount>()
				.await?;
			let link = DiscordLink::new(http, account.name());
			let gateway =
				DiscordGateway::new(link, tag, account.secret().clone());
			Self { gateway, feed }.xok()
		}

		/// Hold a connection whose other end is `peer`, answering how it
		/// ended.
		async fn hold(&self, peer: impl AsyncFnOnce(&mut Peer)) -> Result {
			let (write, inbound) = async_channel::unbounded();
			let (outbound, read) = async_channel::unbounded();
			let mut end = Peer {
				write,
				read,
				sequence: 0,
			};
			let socket = Socket::channel(outbound, inbound);
			let held = self.gateway.clone().hold(socket, self.feed.clone());
			future::zip(held, peer(&mut end)).await.0
		}

		async fn landed(&self) -> Result<u64> {
			self.feed.state().await?.landed.xok()
		}
	}

	async fn run(
		scene: &str,
		mock: DiscordMock,
		test: impl 'static + AsyncFnOnce(Setup) -> Result,
	) {
		MockTransport::new(mock)
			.run(scene, |scene| async move {
				test(Setup::new(&scene).await?).await
			})
			.await
			.unwrap();
	}

	/// Until `done`, a command being answered in a task of its own.
	async fn until(done: impl Fn() -> bool) {
		for _ in 0..500 {
			if done() {
				return;
			}
			time_ext::sleep_millis(10).await;
		}
		panic!("it was never done");
	}

	/// It identifies, lands what it is told once, and resumes after the last
	/// event it dealt with.
	#[beet::test(timeout_ms = 30_000)]
	async fn a_dropped_session_goes_on() {
		run(crate::mock::SCENE, default(), async |setup| {
			let ended = setup
				.hold(async |peer| {
					peer.hello(45_000).await;
					let identify = peer.heard().await;
					identify["op"].xpect_eq(2);
					identify["d"]["intents"].xpect_eq(37_377);
					peer.ready().await;
					peer.message(77, DiscordMock::BILLY, "<@42> hi").await;
					// Discord's own change, and a bot's words, are nothing
					peer.message(78, DiscordMock::BOT, "<@42> hi").await;
					peer.tell("AN_EVENT_OF_TOMORROW", json!({})).await;
					peer.close(4_000).await;
				})
				.await;
			ended.unwrap_err().to_string().xpect_contains("4000");
			setup.landed().await?.xpect_eq(1);
			let session = setup.gateway.link.session().unwrap();
			session.url.as_str().xpect_eq("wss://resume.example.com");
			// it takes the session up, told of an edit and a deletion
			setup
				.hold(async |peer| {
					peer.hello(45_000).await;
					let resume = peer.heard().await;
					resume["op"].xpect_eq(6);
					resume["d"]["session_id"].xpect_eq("a-session");
					resume["d"]["seq"].xpect_eq(3);
					peer.sequence = 3;
					// told again, which lands nothing
					peer.message(77, DiscordMock::BILLY, "<@42> hi").await;
					let mut edit = DiscordMock::message(
						77,
						DiscordMock::GENERAL,
						DiscordMock::BILLY,
						"<@42> hello",
					);
					edit["guild_id"] = json!(DiscordMock::GUILD.to_string());
					// a link's embed, which nobody edited
					peer.tell("MESSAGE_UPDATE", edit.clone()).await;
					edit["edited_timestamp"] =
						json!("2026-01-01T00:00:00.000000+00:00");
					peer.tell("MESSAGE_UPDATE", edit).await;
					peer.tell(
						"MESSAGE_DELETE",
						json!({
							"id": "77",
							"channel_id": DiscordMock::GENERAL.to_string(),
							"guild_id": DiscordMock::GUILD.to_string(),
						}),
					)
					.await;
					peer.close(1_006).await;
				})
				.await
				.xpect_err();
			setup.landed().await?.xpect_eq(3);
			setup
				.gateway
				.link
				.session()
				.unwrap()
				.session
				.sequence()
				.xpect_eq(7);
			OK
		})
		.await;
	}

	/// A session outlasts a network that is gone, and not an address of its own
	/// that is
	/// (<https://docs.discord.com/developers/events/gateway#handling-a-disconnect>).
	#[beet::test]
	async fn gives_up_a_session_that_cannot_resume() {
		run(crate::mock::SCENE, default(), async |setup| {
			let gateway = setup.gateway.clone();
			gateway.link.set_session(Some(GatewaySession {
				session: Session::new(1, "a-session".to_string()),
				url: "wss://resume.example.com".to_string(),
			}));
			// one that reaches only the addresses holding `reached`
			let connect = |reached: &'static str| {
				move |url: String| async move {
					if !url.contains(reached) {
						bevybail!("`{url}` cannot be reached");
					}
					let (outbound, _) = async_channel::unbounded();
					let (_, inbound) = async_channel::unbounded();
					Socket::channel(outbound, inbound).xok()
				}
			};
			gateway.open(connect("nowhere")).await.xpect_err();
			gateway.link.session().xpect_some();
			gateway.open(connect("resume.example.com")).await?;
			gateway.link.session().xpect_some();
			gateway.open(connect("gateway.discord.gg")).await?;
			gateway.link.session().xpect_none();
			OK
		})
		.await;
	}

	/// A connection that answers no beat is closed, its session kept.
	#[beet::test(timeout_ms = 30_000)]
	async fn a_silent_gateway_is_left() {
		run(crate::mock::SCENE, default(), async |setup| {
			setup
				.hold(async |peer| {
					peer.hello(20).await;
					peer.heard().await["op"].xpect_eq(2);
					let mut beats = 0;
					loop {
						match peer.read.recv().await.unwrap() {
							Frame::Text(text) => {
								beats += 1;
								text.xpect_contains("\"op\":1");
							}
							Frame::Close(close) => {
								close.unwrap().code.xpect_eq(4_000);
								break;
							}
							other => panic!("it sent {other:?}"),
						}
					}
					beats.xpect_eq(1);
				})
				.await
		})
		.await;
	}

	/// A close that ends the session says what to do, and never the token, and
	/// one not to be reconnected after ends the watch.
	#[beet::test]
	async fn a_refusal_is_explained() {
		run(crate::mock::SCENE, default(), async |setup| {
			for (code, why, is_final) in [
				(4_004, "token was refused", true),
				(4_014, "message content intent", true),
				(4_000, "closed with 4000", false),
			] {
				let closed = setup
					.hold(async |peer| {
						peer.hello(45_000).await;
						peer.heard().await;
						peer.ready().await;
						peer.close(code).await;
					})
					.await
					.unwrap_err();
				WatchEnded::is(&closed).xpect_eq(is_final);
				closed
					.to_string()
					.xpect_contains(why)
					.contains(MockTransport::CREDENTIAL)
					.xpect_false();
			}
			OK
		})
		.await;
	}

	/// A `!` command is answered in the channel and lands as no post.
	#[beet::test(timeout_ms = 30_000)]
	async fn a_command_is_answered() {
		let mock = DiscordMock::default();
		let discord = mock.clone();
		run(COMMANDS, mock, async move |setup| {
			setup
				.hold(async |peer| {
					peer.hello(45_000).await;
					peer.heard().await;
					peer.ready().await;
					let id = DiscordMock::message_id(230);
					peer.message(id, DiscordMock::BILLY, "!whoami").await;
					until(|| !discord.sent().is_empty()).await;
					peer.message(id, DiscordMock::BILLY, "!uptime").await;
					until(|| discord.sent().len() == 2).await;
					let sent = discord.sent();
					sent[0]["message_reference"]["message_id"]
						.xpect_eq(id.to_string());
					sent[0]["content"].as_str().unwrap().xpect_contains("4004");
					sent[1]["content"]
						.as_str()
						.unwrap()
						.xpect_contains("up 0h");
					peer.close(4_000).await;
				})
				.await
				.xpect_err();
			setup.landed().await?.xpect_eq(0);
			OK
		})
		.await;
	}

	/// A slash command is deferred at once, then answered.
	#[beet::test(timeout_ms = 30_000)]
	async fn an_interaction_is_answered() {
		let mock = DiscordMock::default();
		let discord = mock.clone();
		run(COMMANDS, mock, async move |setup| {
			setup
				.hold(async |peer| {
					peer.hello(45_000).await;
					peer.heard().await;
					peer.ready().await;
					// https://docs.discord.com/developers/interactions/receiving-and-responding#interaction-object
					peer.tell(
						"INTERACTION_CREATE",
						json!({
							"id": "6001",
							"application_id": DiscordMock::APPLICATION.to_string(),
							"type": 2,
							"token": "an-interaction",
							"version": 1,
							"user": DiscordMock::user(DiscordMock::BILLY),
							"channel": {
								"id": DiscordMock::GENERAL.to_string(),
								"type": 0,
								"name": "general",
							},
							"entitlements": [],
							"authorizing_integration_owners": {},
							"attachment_size_limit": 10_485_760,
							"data": {
								"id": "6002",
								"name": "whoami",
								"type": 1,
							},
						}),
					)
					.await;
					until(|| discord.answers().len() == 2).await;
					let answers = discord.answers();
					// `DEFERRED_CHANNEL_MESSAGE_WITH_SOURCE`
					answers[0]["type"].xpect_eq(5);
					answers[1]["content"]
						.as_str()
						.unwrap()
						.xpect_contains("4004");
					// what a route echoes rings nobody
					answers[1]["allowed_mentions"]["parse"].xpect_eq(json!([]));
					peer.close(4_000).await;
				})
				.await
				.xpect_err();
			OK
		})
		.await;
	}
}
