//! [`OneDriveSocket`], the connection a drive says it changed over.
use super::feed::*;
use super::link::*;
use super::product::*;
use beet::exports::SendWrapper;
use beet::exports::futures_lite::StreamExt;
use beet::net::prelude::sockets::Message as Frame;
use beet::net::prelude::sockets::Socket;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

/// Wakes the feed whenever the drive changes, held open while its files are
/// watched, so no address of this runtime's need be public
/// ([Get websocket endpoint](https://learn.microsoft.com/en-us/graph/api/subscriptions-socketio)).
///
/// It is a socket.io endpoint, so this speaks its
/// [transport](https://socket.io/docs/v4/engine-io-protocol/) and its
/// [protocol](https://socket.io/docs/v4/socket-io-protocol/), as far as hearing
/// events takes. What an event holds is in no page, so it only wakes.
#[derive(Clone)]
pub(super) struct OneDriveSocket {
	pub link: DriveLink,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SocketEndpoint {
	notification_url: SmolStr,
}

/// What a connection opens with, in milliseconds.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SocketHello {
	ping_interval: u64,
	ping_timeout: u64,
}

impl OneDriveSocket {
	/// How long a new connection may say nothing.
	const HELLO: Duration = Duration::from_secs(30);

	/// Where to connect, and the namespace to join there: the path and the rest
	/// of the url told, as socket.io's own client reads one.
	fn endpoint(told: &str) -> Result<(Url, String)> {
		let told = Url::parse_absolute(told)?;
		let Some(host) = told.authority().filter(|_| told.scheme().is_secure())
		else {
			bevybail!("the socket is at no secure address");
		};
		let mut url = Url::parse(format!("wss://{host}/socket.io/"))?;
		url.params_mut().extend(told.params().iter().cloned());
		let url = url
			.with_param("EIO", "4")
			.with_param("transport", "websocket");
		(url, told.path_string()).xok()
	}

	async fn connect(self, feed: ChangeFeed) -> Result {
		let path = self.link.folder(&FileFolder::Root).await?;
		let request = Request::get(path.push("subscriptions").push("socketIo"));
		let told = self
			.link
			.api
			.read::<SocketEndpoint>("get socket", request)
			.await?;
		let (url, namespace) = Self::endpoint(&told.notification_url)?;
		let socket = Socket::connect(url).await?;
		Self::hold(socket, &namespace, &feed).await
	}

	/// Wake `feed` at each event of `namespace` until `socket` closes.
	async fn hold(
		socket: Socket,
		namespace: &str,
		feed: &ChangeFeed,
	) -> Result {
		let (mut write, mut read) = socket.split();
		let mut patience = Self::HELLO;
		loop {
			let Ok(frame) = async_ext::timeout(patience, read.next()).await
			else {
				bevybail!("OneDrive's socket fell silent");
			};
			let text = match frame {
				Some(Ok(Frame::Text(text))) => text,
				Some(Ok(Frame::Close(_))) | None => {
					bevybail!("OneDrive closed its socket")
				}
				Some(Ok(_)) => continue,
				Some(Err(err)) => return Err(err),
			};
			// the kind of packet, then for a message the kind of that
			let kind = |index: usize| text.as_bytes().get(index).copied();
			match (kind(0), kind(1)) {
				// opened: a ping is heard within these, and a namespace joined
				(Some(b'0'), _) => {
					let hello =
						serde_json::from_str::<SocketHello>(&text[1..])?;
					patience = Duration::from_millis(
						hello.ping_interval + hello.ping_timeout,
					);
					write.send(Frame::Text(format!("40{namespace},"))).await?;
				}
				(Some(b'2'), _) => {
					write.send(Frame::Text("3".into())).await?;
				}
				(Some(b'1'), _) | (Some(b'4'), Some(b'1')) => {
					bevybail!("OneDrive ended its socket")
				}
				// an event, with files apart or not
				(Some(b'4'), Some(b'2' | b'5')) => feed.wake(),
				(Some(b'4'), Some(b'4')) => {
					bevybail!(
						"OneDrive refused its socket: {}",
						Self::refusal(&text)
					)
				}
				_ => {}
			}
		}
	}

	/// The message of a refusal, ie `44/callback,{"message":"Not authorized"}`.
	fn refusal(text: &str) -> String {
		text.split_once('{')
			.and_then(|(_, rest)| {
				serde_json::from_str::<Json>(&format!("{{{rest}")).ok()
			})
			.and_then(|refusal| refusal["message"].as_str().map(str::to_string))
			.unwrap_or_else(|| "it does not say why".into())
	}
}

impl ProductProvider for OneDriveSocket {
	fn id(&self) -> &'static str { OneDrive::ID }
	fn describe(&self) -> String {
		format!("socket of {}", self.link.describe())
	}
}

impl ChangeSocket for OneDriveSocket {
	fn resource(&self) -> SmolStr { OneDriveFeed::RESOURCE.into() }
	fn run(&self, feed: ChangeFeed) -> Reply {
		// a socket is read on the thread that opened it, as its feed's is
		Box::pin(SendWrapper::new(self.clone().connect(feed)))
	}
}

#[cfg(test)]
mod test {
	use super::super::mock::*;
	use super::*;
	use beet::exports::async_channel;
	use beet::exports::futures_lite::future;
	use beet_adapters_core::testing::MockTransport;

	/// The url of the method's own page, read as `io` of socket.io 4.8.1 reads
	/// it.
	#[beet::test]
	fn reads_where_to_connect() {
		let (url, namespace) =
			OneDriveSocket::endpoint(OneDriveMock::SOCKET).unwrap();
		url.to_string().as_str().xpect_eq(
			"wss://f3hb0mpua.svc.ms/socket.io/\
			 ?snthgk=1ff3-2345672zz831837523&EIO=4&transport=websocket",
		);
		namespace.as_str().xpect_eq("/zbaehwg/callback");
		OneDriveSocket::endpoint("http://f3hb0mpua.svc.ms/callback")
			.map(drop)
			.unwrap_err();
	}

	/// The packets of <https://socket.io/docs/v4/socket-io-protocol/>, "Sample
	/// session", over a drive's namespace.
	#[beet::test(timeout_ms = 30_000)]
	async fn an_event_wakes_the_feed() {
		let mock = OneDriveMock::new(false);
		with_scene(&mock, r#"watch=["files"]"#, |scene| async move {
			let feed = scene.feed("files").await?;
			feed.pass().await?;
			let (write, inbound) = async_channel::unbounded();
			let (outbound, read) = async_channel::unbounded();
			let socket = Socket::channel(outbound, inbound);
			let held = OneDriveSocket::hold(socket, "/zbaehwg/callback", &feed);
			let peer = async {
				let tell = async |text: &str| {
					write.send(Frame::Text(text.into())).await.unwrap();
				};
				let heard = async |text: &str| match read.recv().await {
					Ok(Frame::Text(heard)) => {
						heard.as_str().xpect_eq(text);
					}
					other => panic!("it sent {other:?}"),
				};
				tell(
					"0{\"sid\":\"lv_VI97HAXpY6yYWAAAB\",\"upgrades\":[],\
					 \"pingInterval\":25000,\"pingTimeout\":20000,\
					 \"maxPayload\":1000000}",
				)
				.await;
				heard("40/zbaehwg/callback,").await;
				tell("40/zbaehwg/callback,{\"sid\":\"wZX3oN0bSVIhsaknAAAI\"}")
					.await;
				tell("2").await;
				heard("3").await;
				tell("42/zbaehwg/callback,[\"notification\",\"{}\"]").await;
				// woken, long before its interval is over
				async_ext::timeout(Duration::from_secs(5), feed.wait())
					.await
					.unwrap()
					.unwrap();
				tell("44/zbaehwg/callback,{\"message\":\"Not authorized\"}")
					.await;
			};
			future::zip(held, peer)
				.await
				.0
				.unwrap_err()
				.to_string()
				.xpect_contains("Not authorized");
			OK
		})
		.await;
	}

	/// It is asked for as the person, and its address is nobody's here, so it
	/// goes no further.
	#[beet::test(timeout_ms = 30_000)]
	async fn its_endpoint_is_asked_for() {
		for is_site in [false, true] {
			let mock = OneDriveMock::new(is_site);
			let link = mock.link();
			let root = link.folder(&FileFolder::Root).await.unwrap();
			let path = root.push("subscriptions").push("socketIo");
			let told = link
				.api
				.read::<SocketEndpoint>("get socket", Request::get(path))
				.await
				.unwrap();
			told.notification_url
				.as_str()
				.xpect_eq(OneDriveMock::SOCKET);
		}
		// a credential is nowhere in what is said of it
		let mock = OneDriveMock::new(false);
		let socket = OneDriveSocket { link: mock.link() };
		socket
			.describe()
			.xnot()
			.xpect_contains(MockTransport::CREDENTIAL);
	}
}
