//! [`MockFeeds`], publishers of feeds and a hub, from the specifications.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;
use std::sync::Mutex;

/// A server of feeds at `www.example.com`, one at a secret address, and the hub
/// that tells of the first.
#[derive(Clone)]
pub(super) struct MockFeeds(Arc<Mutex<MockPublishers>>);

struct MockPublishers {
	news: Vec<MockItem>,
	/// Told apart by each change, for what a server knows its files by.
	revision: usize,
	/// How often it answered that nothing changed.
	unchanged: usize,
	/// What is answered at a path in place of anything else.
	files: HashMap<SmolStr, MockFile>,
	/// Where a `host/path` sends a request on to, and with which status.
	moved: HashMap<SmolStr, (u16, SmolStr)>,
	subscriptions: Vec<MockSubscription>,
}

/// A file as a server sends it.
#[derive(Clone)]
struct MockFile {
	media_type: SmolStr,
	link: Option<SmolStr>,
	body: Vec<u8>,
}

#[derive(Clone)]
struct MockItem {
	guid: SmolStr,
	title: SmolStr,
}

/// What a hub was asked (WebSub, 5.1).
#[derive(Debug, Clone)]
struct MockSubscription {
	callback: Url,
	topic: SmolStr,
	secret: SmolStr,
}

const HOST: &str = "https://www.example.com";
const HUB: &str = "https://hub.example.com/";
/// The items of the first of the news' three files.
const NEWEST: usize = 60;

impl Default for MockFeeds {
	fn default() -> Self {
		let news = (0..NEWEST).rev().map(MockItem::numbered).collect();
		Self(Arc::new(Mutex::new(MockPublishers {
			news,
			revision: 0,
			unchanged: 0,
			files: default(),
			moved: default(),
			subscriptions: default(),
		})))
	}
}

impl MockItem {
	fn numbered(number: usize) -> Self {
		Self {
			guid: format!("news-{number}").into(),
			title: format!("Item {number}").into(),
		}
	}

	/// An item of RSS (https://www.rssboard.org/rss-specification#hrelementsOfLtitemgt).
	fn rss(&self) -> String {
		format!(
			"<item><guid isPermaLink=\"false\">{}</guid><title>{}</title>\
			 <description>&lt;p&gt;About {}&lt;/p&gt;</description>\
			 <enclosure url=\"sound/{}.mp3\" length=\"0\" \
			 type=\"audio/mpeg\"/></item>",
			self.guid, self.title, self.title, self.guid
		)
	}
}

impl MockPublishers {
	/// A channel of `items` (https://www.rssboard.org/rss-specification), and
	/// the links it borrows of Atom
	/// (https://www.rssboard.org/rss-profile#namespace-elements-atom-link).
	fn channel(items: &[MockItem], links: &str) -> MockFile {
		let items = items.iter().map(MockItem::rss).collect::<String>();
		MockFile::new(
			"application/rss+xml",
			format!(
				"<?xml version=\"1.0\"?><rss version=\"2.0\" \
				 xmlns:atom=\"http://www.w3.org/2005/Atom\"><channel>\
				 <title>Example News</title><link>{HOST}/</link>\
				 <description>What happened</description><ttl>30</ttl>{links}\
				 {items}</channel></rss>"
			),
		)
	}

	fn news(&self, file: Option<&str>) -> Option<MockFile> {
		let next = |address: &str| {
			format!("<atom:link rel=\"next\" href=\"{address}\"/>")
		};
		let older = |numbers: core::ops::Range<usize>| {
			numbers
				.map(|number| MockItem {
					guid: format!("old-{number}").into(),
					title: format!("Old {number}").into(),
				})
				.collect::<Vec<_>>()
		};
		match file {
			None => Self::channel(
				&self.news,
				&format!(
					"{}<atom:link rel=\"self\" href=\"{HOST}/news.xml\"/>\
					 <atom:link rel=\"hub\" href=\"{HUB}\"/>",
					next("?file=2")
				),
			),
			Some("2") => Self::channel(&older(0..3), &next("?file=3")),
			Some("3") => Self::channel(&older(3..5), ""),
			Some(_) => return None,
		}
		.xsome()
	}
}

impl MockFile {
	fn new(media_type: &str, body: impl Into<Vec<u8>>) -> Self {
		Self {
			media_type: media_type.into(),
			link: None,
			body: body.into(),
		}
	}
}

impl MockFeeds {
	fn publishers(&self) -> std::sync::MutexGuard<'_, MockPublishers> {
		self.0.lock().unwrap()
	}

	/// Change what is published.
	fn publish<T>(&self, edit: impl FnOnce(&mut MockPublishers) -> T) -> T {
		let mut publishers = self.publishers();
		publishers.revision += 1;
		edit(&mut publishers)
	}

	/// Answer `body` at `path`.
	fn put(&self, path: &str, media_type: &str, body: impl Into<Vec<u8>>) {
		let file = MockFile::new(media_type, body);
		self.publish(|publishers| publishers.files.insert(path.into(), file));
	}

	/// Answer `status` at `place`, a `host/path`, sending on to `location`
	/// (https://www.rfc-editor.org/rfc/rfc9110.txt, 15.4).
	fn redirect(&self, place: &str, status: u16, location: &str) {
		self.publishers()
			.moved
			.insert(place.into(), (status, location.into()));
	}

	/// A transport over this, the member's feed at a secret address.
	fn transport(&self) -> MockTransport {
		let secret = MockTransport::CREDENTIAL;
		MockTransport::new(self.clone()).with_secret(
			"MEMBERS_FEED",
			format!(
				"https://members.example.com/{secret}a/news.xml?key={secret}b"
			),
		)
	}

	fn respond(&self, request: Request, body: &str) -> Response {
		let refuse = |status| Response::from_status(status);
		let url = request.url().clone();
		let host = url.host().unwrap_or_default().to_string();
		let path = url.path().join("/");
		let place = format!("{host}/{path}");
		if let Some((status, location)) =
			self.publishers().moved.get(place.as_str()).cloned()
		{
			// a client left to follow it would go wherever it leads, unasked
			if cfg!(not(target_arch = "wasm32")) && !request.redirects.is_none()
			{
				return refuse(StatusCode::LOOP_DETECTED);
			}
			let mut response = refuse(StatusCode::new(status));
			response.headers_mut().set_raw("location", location);
			return response;
		}
		if host == "hub.example.com" {
			return self.subscribe(&request, body);
		}
		if *request.method() != HttpMethod::Get {
			return refuse(StatusCode::METHOD_NOT_ALLOWED);
		}
		// 1. what is there
		let is_member = host == "members.example.com"
			&& url.path().len() == 2
			&& url.path()[0].starts_with(MockTransport::CREDENTIAL);
		let mut publishers = self.publishers();
		let file = match (host.as_str(), path.as_str()) {
			// the news, unless something else is put there
			_ if is_member => publishers
				.files
				.get(path.as_str())
				.cloned()
				.or_else(|| publishers.news(url.get_param("file"))),
			("www.example.com", path) => {
				match publishers.files.get(path).cloned() {
					Some(file) => Some(file),
					None if path == "news.xml" => {
						publishers.news(url.get_param("file"))
					}
					None => None,
				}
			}
			_ => None,
		};
		let Some(file) = file else {
			return refuse(StatusCode::NOT_FOUND);
		};
		// 2. unless it is what they have (RFC 9110, 13.1.2)
		let etag = format!(
			"\"{}-{}\"",
			publishers.revision,
			url.get_param("file").unwrap_or_default()
		);
		let is_known =
			request.headers().first_raw("if-none-match") == Some(etag.as_str());
		let mut response = match is_known {
			true => {
				publishers.unchanged += 1;
				refuse(StatusCode::NOT_MODIFIED)
			}
			false => {
				Response::ok_body(file.body, MediaType::Other(file.media_type))
			}
		};
		response.headers_mut().set_raw("etag", etag);
		if let Some(link) = file.link {
			response.headers_mut().set_raw("link", link);
		}
		response
	}

	/// A hub taking a subscription
	/// (https://www.w3.org/TR/websub/#subscriber-sends-subscription-request).
	fn subscribe(&self, request: &Request, body: &str) -> Response {
		let is_form = request.headers().first_raw("content-type")
			== Some("application/x-www-form-urlencoded");
		let form = Url::coerce(format!("/?{body}"));
		let field = |name: &str| {
			form.get_param(name).map(SmolStr::new).unwrap_or_default()
		};
		let secret = field("hub.secret");
		let is_whole = *request.method() == HttpMethod::Post
			&& is_form
			&& field("hub.mode") == "subscribe"
			&& Url::parse_absolute(field("hub.topic"))
				.is_ok_and(|topic| topic.scheme().is_http())
			&& field("hub.lease_seconds").parse::<u32>().is_ok()
			&& !secret.is_empty()
			&& secret.len() < 200;
		let Ok(callback) = Url::parse_absolute(field("hub.callback")) else {
			return Response::from_status(StatusCode::BAD_REQUEST);
		};
		if !is_whole {
			return Response::from_status(StatusCode::BAD_REQUEST);
		}
		self.publishers().subscriptions.push(MockSubscription {
			callback,
			topic: field("hub.topic"),
			secret,
		});
		Response::from_status(StatusCode::ACCEPTED)
	}
}

impl VendorMock for MockFeeds {
	fn install(&self, app: &mut App) { app.add_plugins(FeedsPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let mut request = request;
			let body = core::mem::take(&mut request.body).into_bytes().await?;
			this.respond(request, &String::from_utf8_lossy(&body)).xok()
		})
	}

	/// What any server may answer, a feed having no refusals of its own.
	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		let status = match refusal {
			MockRefusal::Forbidden => StatusCode::FORBIDDEN,
			MockRefusal::Throttled { .. } => StatusCode::TOO_MANY_REQUESTS,
			MockRefusal::NotFound => StatusCode::NOT_FOUND,
			MockRefusal::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
			MockRefusal::LapsedToken
			| MockRefusal::RefusedScope
			| MockRefusal::QuotaSpent
			| MockRefusal::CursorExpired => return None,
		};
		let mut response = Response::from_status(status);
		if let MockRefusal::Throttled { wait } = refusal {
			response
				.headers_mut()
				.set_raw("retry-after", wait.as_secs().to_string());
		}
		Some(response)
	}

	fn happen(&self, event: MockEvent) {
		self.publish(|publishers| match event {
			MockEvent::Arrives { .. } => {
				let number = 1_000 + publishers.revision;
				publishers.news.insert(0, MockItem::numbered(number));
			}
			MockEvent::Changes { .. } => {
				publishers.news[0].title = "Corrected".into();
			}
			MockEvent::Vanishes { .. } => {
				publishers.news.remove(0);
			}
		});
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::Value as Json;
	use serde_json::json;

	/// A scene of the feeds `named`, watched.
	fn scene(named: &str) -> String {
		format!(
			"<Router>\n<Feeds feeds=[{named}] verbs=[\"feeds\"] \
			 watch=[\"feed-items\"]/>\n</Router>"
		)
	}

	const NEWS: &str =
		r#"{name:"news", url:"https://www.example.com/news.xml"}"#;
	const MEMBERS: &str = r#"{name:"members", secret:"MEMBERS_FEED"}"#;

	/// Ask the scene's router, as its owner does.
	async fn ask(scene: &MockScene, path: &str) -> Result<Json> {
		let router = scene
			.world()
			.with_state::<Query<Entity, With<Router>>, _>(|routers| {
				routers.iter().next()
			})
			.await
			.ok_or_else(|| bevyhow!("the scene has no router"))?;
		scene
			.world()
			.entity(router)
			.exchange(Request::get(path))
			.await
			.into_result()
			.await?
			.json()
			.await
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_the_checks_of_a_contract() {
		MockFeeds::default()
			.transport()
			.run(&scene(NEWS), async |scene| {
				let reader = scene.own::<FeedReader>().await?;
				let checks = ContractChecks::new(&scene.mock);
				let items = {
					let reader = reader.clone();
					move |feed: &'static str, page| -> Reply<Paged<FeedEntry>> {
						let reader = reader.clone();
						Box::pin(async move { reader.items(feed, page).await })
					}
				};
				// 1. two pages of the newest file, then each older
				let entries =
					checks.pages("items", |page| items("news", page)).await?;
				entries.len().xpect_eq(NEWEST + 5);
				entries[0].title.as_deref().xpect_eq(Some("Item 59"));
				entries[NEWEST].title.as_deref().xpect_eq(Some("Old 0"));
				checks.read("items", || items("news", None)).await?;
				checks
					.missing_parent("items", || items("news", None))
					.await?;
				// 2. one of them
				let id = entries[3].id.clone();
				let item = || -> Reply<Option<FeedItem>> {
					let (reader, id) = (reader.clone(), id.clone());
					Box::pin(async move { reader.item(&id, None).await })
				};
				checks.read("item", item).await?;
				item().await?.unwrap().guid.xpect_eq(Some("news-56".into()));
				OK
			})
			.await
			.unwrap();
	}

	/// The verbs, as whoever runs the scene asks them.
	#[beet::test(timeout_ms = 30_000)]
	async fn answers_its_verbs() {
		let gone = r#"{name:"gone", url:"https://www.example.com/gone.xml"}"#;
		MockFeeds::default()
			.transport()
			.run(&scene(&[NEWS, gone].join(", ")), async |scene| {
				let feeds = ask(&scene, "feeds/list").await?;
				feeds[0].xpect_eq(json!({
					"name": "news",
					"about": {
						"title": "Example News",
						"description": "What happened",
						"home_url": "https://www.example.com/",
					},
				}));
				// one that fails spoils none beside it
				feeds[1]["error"].as_str().unwrap().xpect_contains("`gone`");

				let first = ask(&scene, "feeds/items/news").await?;
				first["items"].as_array().unwrap().len().xpect_eq(50);
				first["items"][0]["excerpt"].xpect_eq(json!("About Item 59"));
				let older = ask(&scene, "feeds/items/news?page=1-0").await?;
				older["items"][0]["title"].xpect_eq(json!("Old 0"));

				// an older item is read by the page it was on
				let id = older["items"][0]["id"].as_str().unwrap();
				ask(&scene, &format!("feeds/item/{id}"))
					.await?
					.xpect_eq(Json::Null);
				ask(&scene, &format!("feeds/item/{id}?page=1-0"))
					.await?["summary"]
					.xpect_eq(json!({"Html": "<p>About Old 0</p>"}));

				for (path, said) in [
					("feeds/items/other", "only `news`, `gone`"),
					("feeds/items/news?page=x", "`x` is no page"),
					("feeds/item/news", "is no item"),
				] {
					ask(&scene, path)
						.await
						.unwrap_err()
						.to_string()
						.xpect_contains(said);
				}
				// past the last is nothing, not an error
				ask(&scene, "feeds/items/news?page=9-0").await?["items"]
					.xpect_eq(json!([]));
				OK
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn asks_only_for_what_changed() {
		let mock = MockFeeds::default();
		mock.clone()
			.transport()
			.run(&scene(NEWS), async move |scene| {
				let reader = scene.own::<FeedReader>().await?;
				let first = reader.items("news", None).await?;
				reader.items("news", None).await?.xpect_eq(first.clone());
				mock.publishers().unchanged.xpect_eq(1);
				mock.happen(MockEvent::Arrives {
					resource: "feed-items".into(),
				});
				let newer = reader.items("news", None).await?;
				newer.items[1].xpect_eq(first.items[0].clone());
				mock.publishers().unchanged.xpect_eq(1);

				// and by its feed of changes, which keeps its own
				let feed = scene.feed("feed-items").await?;
				// its first pass begins, and then asks
				feed.pass().await?;
				feed.pass().await?;
				mock.publishers().unchanged.xpect_eq(3);
				OK
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn feeds_its_changes() {
		MockFeeds::default()
			.transport()
			.run(&scene(NEWS), async |scene| {
				let feed = scene.feed("feed-items").await?;
				ChangeChecks::new(&scene.mock).feed(&feed).await
			})
			.await
			.unwrap();
	}

	/// An edit is told of, an item gone is not, nor one that is back.
	#[beet::test(timeout_ms = 30_000)]
	async fn tells_of_each_version_once() {
		let mock = MockFeeds::default();
		mock.clone()
			.transport()
			.run(&scene(NEWS), async move |scene| {
				let feed = scene.feed("feed-items").await?;
				let landed =
					async || feed.pass().await.map(|state| state.landed);
				landed().await?.xpect_eq(0);
				let resource = SmolStr::new("feed-items");
				mock.happen(MockEvent::Changes {
					resource: resource.clone(),
				});
				landed().await?.xpect_eq(1);
				let first = mock.publishers().news[0].clone();
				mock.happen(MockEvent::Vanishes { resource });
				landed().await?.xpect_eq(1);
				mock.publish(|publishers| publishers.news.insert(0, first));
				landed().await?.xpect_eq(1);
				// three at once, each its own change
				mock.publish(|publishers| {
					for number in 100..103 {
						publishers.news.insert(0, MockItem::numbered(number));
					}
				});
				landed().await?.xpect_eq(4);
				OK
			})
			.await
			.unwrap();
	}

	/// An item of JSON Feed with no id is parked once, and stops no other.
	#[beet::test(timeout_ms = 30_000)]
	async fn parks_what_it_cannot_read() {
		let mock = MockFeeds::default();
		let publish = {
			let mock = mock.clone();
			move |items: Json| {
				let feed = json!({
					"version": "https://jsonfeed.org/version/1.1",
					"title": "Notes",
					"items": items,
				});
				mock.put("notes", "application/feed+json", feed.to_string());
			}
		};
		publish(json!([]));
		let notes = r#"{name:"notes", url:"https://www.example.com/notes"}"#;
		mock.transport()
			.run(&scene(notes), async move |scene| {
				let feed = scene.feed("feed-items").await?;
				feed.pass().await?;
				for _ in 0..2 {
					publish(json!([
						{"content_text": "one"}, {"id": 2, "content_text": "two"}
					]));
					feed.pass().await?;
				}
				let parked = feed.parked().await?;
				parked.len().xpect_eq(1);
				let reader = scene.own::<FeedReader>().await?;
				let items = reader.items("notes", None).await?.items;
				items.len().xpect_eq(1);
				items[0].excerpt.as_deref().xpect_eq(Some("two"));
				OK
			})
			.await
			.unwrap();
	}

	/// The address of a member's feed is in nothing but the request to it.
	#[beet::test(timeout_ms = 30_000)]
	async fn keeps_a_secret_address() {
		let mock = MockFeeds::default();
		mock.clone()
			.transport()
			.run(&scene(MEMBERS), async move |scene| {
				let secret = MockTransport::CREDENTIAL;
				let reader = scene.own::<FeedReader>().await?;
				// 1. its older files are found by it
				let page = |cursor: &str| Some(PageCursor::new(cursor));
				let older = reader.items("members", page("2-0")).await?;
				older.items[0].title.as_deref().xpect_eq(Some("Old 3"));
				// a relative address is by the page, and never by the feed
				older.items[0].attachments[0]
					.url
					.as_str()
					.xpect_eq("https://www.example.com/sound/old-3.mp3");
				format!("{older:?}{reader:?}").xnot().xpect_contains(secret);
				// 2. nor is it said by what fails, however it does
				for fault in [
					MockFault::Refuse(MockRefusal::Forbidden),
					MockFault::Refuse(MockRefusal::NotFound),
					MockFault::Malformed,
				] {
					for passed in [0, 1] {
						scene.mock.fail_after(passed, fault);
						reader
							.items("members", page("1-0"))
							.await
							.unwrap_err()
							.to_string()
							.xnot()
							.xpect_contains(secret);
					}
				}
				// 3. nor given to a hub
				scene
					.hook()
					.await?
					.register(Url::parse("https://us.example.com")?)
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains("none of these feeds names a hub");
				mock.publishers().subscriptions.len().xpect_eq(0);
				OK
			})
			.await
			.unwrap();
	}

	/// A publisher cannot have this runtime ask another host, nor ask for ever.
	#[beet::test(timeout_ms = 30_000)]
	async fn follows_no_link_astray() {
		let mock = MockFeeds::default();
		let notes = r#"{name:"notes", url:"https://www.example.com/notes"}"#;
		mock.clone()
			.transport()
			.run(&scene(notes), async move |scene| {
				let reader = scene.own::<FeedReader>().await?;
				for (next, said) in [
					("http://169.254.169.254/latest", "another host"),
					("https://www.example.com:8443/notes", "another host"),
					("file:///etc/passwd", "another host"),
					("notes", "link back"),
				] {
					let feed = json!({
						"version": "https://jsonfeed.org/version/1.1",
						"title": "Notes",
						"next_url": next,
						"items": [{"id": "1"}],
					});
					mock.put("notes", "application/json", feed.to_string());
					let calls = scene.mock.calls().len();
					reader
						.items("notes", Some(PageCursor::new("1-0")))
						.await
						.unwrap_err()
						.to_string()
						.xpect_contains(said);
					(scene.mock.calls().len() - calls <= 2).xpect_true();
				}
				OK
			})
			.await
			.unwrap();
	}

	const NOTES: &str =
		r#"{name:"notes", url:"https://www.example.com/notes"}"#;

	/// A feed of one item, its link relative, naming `hub`.
	fn notes(hub: &str) -> String {
		format!(
			"<rss xmlns:atom=\"http://www.w3.org/2005/Atom\"><channel>\
			 <title>Notes</title>\
			 <atom:link rel=\"hub\" href=\"{hub}\"/>\
			 <atom:link rel=\"self\" href=\"https://www.example.com/notes\"/>\
			 <item><guid>1</guid><enclosure url=\"sound.mp3\"/></item>\
			 </channel></rss>"
		)
	}

	/// A moved feed is followed, what is relative in it being by where it is.
	#[beet::test(timeout_ms = 30_000)]
	async fn follows_a_redirect() {
		let mock = MockFeeds::default();
		mock.put("blog/notes", "application/rss+xml", notes(HUB));
		mock.redirect("www.example.com/notes", 301, "/blog/notes");
		mock.transport()
			.run(&scene(NOTES), async |scene| {
				let reader = scene.own::<FeedReader>().await?;
				reader.items("notes", None).await?.items[0].attachments[0]
					.url
					.as_str()
					.xpect_eq("https://www.example.com/blog/sound.mp3");
				OK
			})
			.await
			.unwrap();
	}

	/// A publisher cannot send this runtime to a machine of its own network,
	/// off https, or around for ever.
	#[beet::test(timeout_ms = 30_000)]
	async fn follows_no_redirect_astray() {
		let mock = MockFeeds::default();
		mock.clone()
			.transport()
			.run(&scene(NOTES), async move |scene| {
				let reader = scene.own::<FeedReader>().await?;
				for (location, said, most) in [
					("http://www.example.com/x", "may not be sent", 1),
					("https://169.254.169.254/x", "may not be sent", 1),
					("https://10.0.0.1/x", "may not be sent", 1),
					("https://[::1]/x", "may not be sent", 1),
					("https://127.1/x", "may not be sent", 1),
					("https://a@localhost./x", "may not be sent", 1),
					("file:///etc/passwd", "may not be sent", 1),
					("/notes", "too many times", 11),
				] {
					mock.redirect("www.example.com/notes", 302, location);
					let calls = scene.mock.calls().len();
					reader
						.items("notes", None)
						.await
						.unwrap_err()
						.to_string()
						.xpect_contains(said);
					(scene.mock.calls().len() - calls).xpect_eq(most);
				}
				// nor an older file to another host, though the newest may go
				mock.publishers().moved.clear();
				let file = |next: &str| {
					format!(
						"<rss xmlns:atom=\"http://www.w3.org/2005/Atom\">\
						 <channel><atom:link rel=\"next\" href=\"{next}\"/>\
						 <item><guid>{next}</guid></item></channel></rss>"
					)
				};
				mock.put("notes", "application/rss+xml", file("/older"));
				mock.put("older", "application/rss+xml", file("/oldest"));
				let other = "https://other.example.com/older";
				mock.redirect("www.example.com/older", 302, other);
				reader
					.items("notes", Some(PageCursor::new("1-0")))
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains("may not be sent");
				OK
			})
			.await
			.unwrap();
	}

	/// A secret address that moves stays secret, as does one it says it has
	/// moved to.
	#[beet::test(timeout_ms = 30_000)]
	async fn keeps_a_moved_address_secret() {
		let mock = MockFeeds::default();
		let secret = MockTransport::CREDENTIAL;
		let new = format!("https://www.example.com/{secret}c/feed");
		mock.put(
			&format!("{secret}c/feed"),
			"application/rss+xml",
			format!(
				"<rss xmlns:itunes=\"http://www.itunes.com/dtds/podcast-1.0.dtd\">\
				 <channel><title>Members</title>\
				 <itunes:new-feed-url>{new}</itunes:new-feed-url>\
				 <item><guid>1</guid><enclosure url=\"sound.mp3\"/></item>\
				 </channel></rss>"
			),
		);
		let old = format!("members.example.com/{secret}a/news.xml");
		let moved = mock.publishers().files[format!("{secret}c/feed").as_str()]
			.body
			.clone();
		mock.put(&format!("{secret}a/news.xml"), "application/rss+xml", moved);
		mock.clone()
			.transport()
			.run(&scene(MEMBERS), async move |scene| {
				let secret = MockTransport::CREDENTIAL;
				let reader = scene.own::<FeedReader>().await?;
				let listed = reader.feeds().await;
				listed[0]
					.about
					.as_ref()
					.unwrap()
					.title
					.as_str()
					.xpect_eq("Members");
				let items = reader.items("members", None).await?;
				format!("{listed:?}{items:?}{reader:?}")
					.xnot()
					.xpect_contains(secret);
				// the same once a redirect leads there
				mock.redirect(&old, 308, &new);
				let items = reader.items("members", None).await?;
				format!("{items:?}").xnot().xpect_contains(secret);
				mock.redirect(
					&old,
					301,
					&format!("http://example.com/{secret}d"),
				);
				reader
					.items("members", None)
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains("may not be sent")
					.xnot()
					.xpect_contains(secret);
				OK
			})
			.await
			.unwrap();
	}

	/// A hub is asked over https though advertised as http (WebSub, 8.2), and
	/// where it redirects (5.1.2).
	#[beet::test(timeout_ms = 30_000)]
	async fn asks_a_hub_where_it_is() {
		let mock = MockFeeds::default();
		mock.put(
			"notes",
			"application/rss+xml",
			notes("http://old-hub.example.com/"),
		);
		mock.redirect("old-hub.example.com/", 307, "https://hub.example.com/");
		mock.clone()
			.transport()
			.run(&scene(NOTES), async move |scene| {
				let hook = scene.hook().await?;
				let base = Url::parse("https://us.example.com")?;
				hook.register(base.clone()).await?;
				mock.publishers().subscriptions.len().xpect_eq(1);
				// nowhere a secret may not go
				for location in
					["http://hub.example.com/", "https://127.0.0.1/"]
				{
					mock.redirect("old-hub.example.com/", 308, location);
					hook.register(base.clone())
						.await
						.unwrap_err()
						.to_string()
						.xpect_contains("no public https address");
				}
				// nor is a hub of this machine's own network ever asked
				let private = notes("https://10.0.0.1/");
				mock.put("notes", "application/rss+xml", private);
				let calls = scene.mock.calls().len();
				hook.register(base)
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains("no public https address");
				(scene.mock.calls().len() - calls).xpect_eq(1);
				mock.publishers().subscriptions.len().xpect_eq(1);
				OK
			})
			.await
			.unwrap();
	}

	/// A hub is asked, asks back, and tells.
	#[beet::test(timeout_ms = 30_000)]
	async fn hears_from_a_hub() {
		let mock = MockFeeds::default();
		mock.clone()
			.transport()
			.run(&scene(NEWS), async move |scene| {
				// 1. a subscription, at the address the feed says it is known by
				let hook = scene.hook().await?;
				let registration = hook
					.register(Url::parse("https://us.example.com")?)
					.await?;
				registration.lapses.is_some().xpect_true();
				let asked = mock.publishers().subscriptions[0].clone();
				asked
					.topic
					.as_str()
					.xpect_eq("https://www.example.com/news.xml");
				asked.callback.path_string().xpect_eq("/changes/hook/feeds");

				// 2. the hub's question, answered only for what was asked
				let question = |topic: &str, challenge: &str| {
					Request::get(asked.callback.clone())
						.with_param("hub.mode", "subscribe")
						.with_param("hub.topic", topic)
						.with_param("hub.challenge", challenge)
						.with_param("hub.lease_seconds", "864000")
				};
				let answer = async |request: Request| {
					let (parts, body) = request.into_parts();
					hook.deliver(
						&parts,
						&body.into_bytes().await?,
						Timestamp::now(),
					)
					.await
				};
				let said =
					answer(question(&asked.topic, "a+b=9")).await?.unwrap();
				said.headers()
					.first_raw("x-content-type-options")
					.xpect_eq(Some("nosniff"));
				said.text().await?.xpect_eq("a+b=9");
				// nor for an end nobody asked for (5.3.1)
				let mut unasked = question(&asked.topic, "a");
				unasked
					.params_mut()
					.set("hub.mode", ParamInput::Text("unsubscribe".into()));
				answer(unasked)
					.await?
					.unwrap()
					.status()
					.xpect_eq(StatusCode::NOT_FOUND);
				answer(question("https://www.example.com/other.xml", "a"))
					.await?
					.is_none()
					.xpect_true();
				answer(question(&asked.topic, "<b> </b>"))
					.await?
					.unwrap()
					.status()
					.xpect_eq(StatusCode::NOT_FOUND);

				// 3. what it tells, by either algorithm it may sign with
				let body = "<rss/>";
				let deliver = |signature: String| {
					Request::post(asked.callback.clone())
						.with_header_raw("x-hub-signature", &signature)
						.with_body(body)
				};
				let key = asked.secret.as_bytes();
				let sha1 = HmacSha1::sign(key, body.as_bytes());
				let sha256 = HmacSha256::sign(key, body.as_bytes());
				let sha1 = format!("sha1={}", digest_ext::to_hex(&sha1));
				let sha256 = format!("sha256={}", digest_ext::to_hex(&sha256));
				answer(deliver(sha1.replace("sha1", "sha256")))
					.await?
					.is_none()
					.xpect_true();
				for signature in [sha1, sha256] {
					ChangeChecks::new(&scene.mock)
						.hook(&hook, MockDeliveries {
							good: deliver(signature),
							old: None,
						})
						.await?;
				}
				OK
			})
			.await
			.unwrap();
	}

	/// A `Link` header's hub stands before the feed's own.
	#[beet::test(timeout_ms = 30_000)]
	async fn finds_a_hub_in_the_headers() {
		let mock = MockFeeds::default();
		let mut file = MockFile::new(
			"text/xml",
			"<rss><channel><title>Notes</title></channel></rss>",
		);
		file.link = Some(
			format!("<{HUB}>; rel=\"hub\", </topic>; rel=\"self\"").into(),
		);
		mock.publish(|publishers| {
			publishers.files.insert("notes".into(), file)
		});
		let notes = r#"{name:"notes", url:"https://www.example.com/notes"}"#;
		mock.clone()
			.transport()
			.run(&scene(notes), async move |scene| {
				scene
					.hook()
					.await?
					.register(Url::parse("https://us.example.com")?)
					.await?;
				mock.publishers().subscriptions[0]
					.topic
					.as_str()
					.xpect_eq("https://www.example.com/topic");
				OK
			})
			.await
			.unwrap();
	}
}
