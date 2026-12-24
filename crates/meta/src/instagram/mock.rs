//! [`InstagramMock`], an account's [`InboxMock`] beside its posts, and the
//! suites run over them.
//!
//! Each reply cites its page. What no page says is marked `assumed`.
use crate::inbox::mock::*;
use crate::mock::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;

/// One account in memory, shared with a system user.
#[derive(Clone)]
struct InstagramMock {
	inbox: InboxMock,
	app: MetaAppMock,
	posts: Arc<Mutex<PostState>>,
	/// Every account shared, by id and username.
	shared: Vec<(&'static str, &'static str)>,
}

#[derive(Default)]
struct PostState {
	/// The oldest first.
	media: Vec<Json>,
	/// Each container by its id, less the prefix.
	containers: Vec<ContainerHeld>,
}

struct ContainerHeld {
	made: Json,
	/// How often it is still to answer that it is being processed.
	processing: usize,
	is_published: bool,
}

impl PostState {
	/// The most a page of posts holds, fewer than are asked for, as
	/// <https://developers.facebook.com/docs/graph-api/results> allows.
	const PAGE: usize = 2;
	const CONTAINER: &'static str = "178896154";

	fn refused(code: u32, subcode: u32, message: &'static str) -> MetaRefusal {
		MetaRefusal {
			subcode: Some(subcode),
			..MetaRefusal::new(400, code, message)
		}
	}

	fn publish(&mut self, caption: Json, created: i64) -> Json {
		let id = format!("1789569566800{:04}", self.media.len());
		self.media.push(json!({
			"id": id,
			"caption": caption,
			"timestamp": MetaRefusal::time(created),
			"permalink": format!("https://www.instagram.com/p/{id}/"),
		}));
		json!({ "id": id })
	}

	fn container(&mut self, id: &str) -> Option<&mut ContainerHeld> {
		let index = id.strip_prefix(Self::CONTAINER)?.parse::<usize>().ok()?;
		self.containers.get_mut(index)
	}

	/// <https://developers.facebook.com/documentation/instagram-platform/instagram-graph-api/reference/ig-user/media#creating>
	fn make(&mut self, made: Json) -> Result<Json, MetaRefusal> {
		let text = |name: &str| made[name].as_str();
		let fetches = |name: &str, ending: &str| match text(name) {
			// what Instagram would find there
			Some(url)
				if url.starts_with("https://files.example.com/")
					&& url.ends_with(ending) =>
			{
				Ok(())
			}
			Some(_) => Err(Self::refused(
				9004,
				2207052,
				"The media could not be fetched from this uri",
			)),
			None => Err(MetaRefusal::INVALID),
		};
		// "Not supported on images or videos in carousels"
		if made["is_carousel_item"] == true && text("caption").is_some() {
			return Err(MetaRefusal::INVALID);
		}
		if text("caption").is_some_and(|text| text.chars().count() > 2_200) {
			return Err(Self::refused(
				36004,
				2207010,
				"The submitted image's caption was too long",
			));
		}
		let mut processing = 0;
		match text("media_type") {
			None => fetches("image_url", ".jpg")?,
			Some("REELS") => {
				// "Reels and stories are not supported"
				assert!(text("alt_text").is_none());
				fetches("video_url", ".mp4")?;
				processing = 1;
			}
			Some("CAROUSEL") => {
				let children = text("children")
					.ok_or(MetaRefusal::INVALID)?
					.split(',')
					.collect::<Vec<_>>();
				if !(2..=10).contains(&children.len()) {
					return Err(Self::refused(
						100,
						2207028,
						"Your post won't work as a carousel.",
					));
				}
				for child in children {
					let is_ready = self.container(child).is_some_and(|child| {
						child.processing == 0
							&& child.made["is_carousel_item"] == true
					});
					if !is_ready {
						return Err(MetaRefusal::INVALID);
					}
				}
			}
			Some(_) => return Err(MetaRefusal::INVALID),
		}
		let id = format!("{}{}", Self::CONTAINER, self.containers.len());
		self.containers.push(ContainerHeld {
			made,
			processing,
			is_published: false,
		});
		json!({ "id": id }).xok()
	}

	/// <https://developers.facebook.com/documentation/instagram-platform/instagram-graph-api/reference/ig-container>
	fn container_status(container: &mut ContainerHeld, id: &str) -> Json {
		let status_code = match (container.is_published, container.processing) {
			(true, _) => "PUBLISHED",
			(false, 0) => "FINISHED",
			(false, _) => {
				container.processing -= 1;
				"IN_PROGRESS"
			}
		};
		json!({ "status_code": status_code, "id": id })
	}

	/// <https://developers.facebook.com/documentation/instagram-platform/instagram-graph-api/reference/ig-user/media_publish>
	fn publish_container(&mut self, sent: &Json) -> Result<Json, MetaRefusal> {
		let id = sent["creation_id"].as_str().ok_or(MetaRefusal::INVALID)?;
		let container = self.container(id).ok_or(Self::refused(
			24,
			2207008,
			"The media builder does not exist or has been expired.",
		))?;
		if container.processing > 0 {
			return Err(Self::refused(
				9007,
				2207027,
				"The media is not ready for publishing, please wait for a \
				 moment",
			));
		}
		// one published again is public twice, assumed
		container.is_published = true;
		let caption = container.made["caption"].clone();
		self.publish(caption, Timestamp::now().secs()).xok()
	}
}

impl InstagramMock {
	const ACCOUNT_ID: &'static str = "17841405822304914";
	const USERNAME: &'static str = "community.garden";

	fn new() -> Self {
		let mut posts = PostState::default();
		for index in 0..5 {
			posts.publish(
				json!(format!("Garden post {index}")),
				1_600_000_000 + index * 60,
			);
		}
		// one with no caption
		posts.publish(Json::Null, 1_600_000_400);
		Self {
			inbox: InboxMock::new(
				&Instagram::INBOX,
				(Self::ACCOUNT_ID, Self::USERNAME),
			),
			app: default(),
			posts: Arc::new(Mutex::new(posts)),
			shared: vec![(Self::ACCOUNT_ID, Self::USERNAME)],
		}
	}

	fn posts(&self) -> MutexGuard<'_, PostState> { self.posts.lock().unwrap() }

	async fn social_ids(&self) -> Result<SocialMockIds> {
		SocialMockIds {
			posts: self
				.posts()
				.media
				.iter()
				.rev()
				.map(|media| {
					SocialPostId::parse(media["id"].as_str().unwrap()).unwrap()
				})
				.collect(),
			image: Some(
				MockFiles::file("seedling.jpg", b"jpeg".to_vec()).await?,
			),
			video: Some(MockFiles::file("garden.mp4", b"mp4".to_vec()).await?),
			// a container says whether it was published
			tells_lost: true,
		}
		.xok()
	}

	fn reply(
		&self,
		parts: &RequestParts,
		body: &[u8],
	) -> Result<Json, MetaRefusal> {
		let path = parts
			.url()
			.path()
			.iter()
			.map(SmolStr::as_str)
			.collect::<Vec<_>>();
		let param = |name| parts.get_param(name);
		// "graph.instagram.com don't work with the Instagram API with Unified
		// Login"
		assert_eq!(parts.url().host(), Some("graph.facebook.com"));
		let ["v27.0", path @ ..] = path.as_slice() else {
			return Err(MetaRefusal::INVALID);
		};
		if let Some(reply) = self.app.reply(parts, path, body) {
			return reply;
		}
		MetaRefusal::check_token(parts)?;
		if let Some(reply) = self.inbox.reply(parts, path, body) {
			return reply;
		}
		let mut posts = self.posts();
		let sent = || {
			serde_json::from_slice::<Json>(body)
				.map_err(|_| MetaRefusal::INVALID)
		};
		match (*parts.method(), path) {
			// the system user, and not the account:
			// https://developers.facebook.com/documentation/instagram-platform/instagram-api-with-unified-login/get-started
			(HttpMethod::Get, ["me"]) => json!({
				"id": "122093456789012345", "name": "Garden helper",
			})
			.xok(),
			// https://developers.facebook.com/docs/graph-api/reference/user/assigned_instagram_accounts
			(HttpMethod::Get, ["me", "assigned_instagram_accounts"]) => {
				assert_eq!(param("fields"), Some("id,username"));
				let held = self
					.shared
					.iter()
					.map(
						|(id, username)| json!({ "id": id, "username": username }),
					)
					.collect();
				InboxMock::page(held, param("after"), 1).xok()
			}
			(HttpMethod::Post, [Self::ACCOUNT_ID, "media"]) => {
				posts.make(sent()?)
			}
			(HttpMethod::Post, [Self::ACCOUNT_ID, "media_publish"]) => {
				posts.publish_container(&sent()?)
			}
			// https://developers.facebook.com/documentation/instagram-platform/instagram-graph-api/reference/ig-user/media#reading
			(HttpMethod::Get, [Self::ACCOUNT_ID, "media"]) => {
				let held = posts.media.iter().rev().map(Self::told).collect();
				InboxMock::page(held, param("after"), PostState::PAGE).xok()
			}
			(HttpMethod::Get, [id]) => {
				if let Some(container) = posts.container(id) {
					return PostState::container_status(container, id).xok();
				}
				posts
					.media
					.iter()
					.find(|media| media["id"] == *id)
					.map(Self::told)
					.ok_or(MetaRefusal::NOT_FOUND)
			}
			_ => Err(MetaRefusal::INVALID),
		}
	}

	/// A post without the fields that hold nothing.
	fn told(media: &Json) -> Json {
		let mut told = media.clone();
		told.as_object_mut()
			.unwrap()
			.retain(|_, value| !value.is_null());
		told
	}
}

impl VendorMock for InstagramMock {
	fn install(&self, app: &mut App) { app.add_plugins(MetaPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			if let Some(file) = this.inbox.file(&parts) {
				return file;
			}
			match this.reply(&parts, &body) {
				Ok(reply) => Response::with_json(&reply),
				Err(refusal) => refusal.respond().xok(),
			}
		})
	}

	fn refuse(
		&self,
		request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		// https://developers.facebook.com/documentation/instagram-platform/instagram-graph-api/reference/error-codes
		if refusal == MockRefusal::QuotaSpent
			&& request
				.path()
				.last()
				.is_some_and(|last| last == "media_publish")
		{
			return PostState::refused(
				9,
				2207042,
				"You reached maximum number of posts that is allowed to be \
				 published by Content Publishing API.",
			)
			.respond()
			.xsome();
		}
		MetaRefusal::answer(refusal, "instagram", 80002, Self::ACCOUNT_ID)
	}

	fn happen(&self, event: MockEvent) {
		if let MockEvent::Arrives { .. } = event {
			self.inbox.writes(json!({ "message": "hello, world!" }));
		}
	}
}

/// An account whose messages are watched, its app named.
const SCENE: &str = r#"
<MetaAccount bx:ref="garden" name="garden" secret="GARDEN_INSTAGRAM"
	app_id="188559381496048" app_secret="GARDEN_APP"/>
<Router>
	<Instagram account=$entity:garden watch=["posts"] {PostArrivals{hourly: 1000}}/>
</Router>
"#;

async fn run(
	mock: InstagramMock,
	test: impl 'static + AsyncFnOnce(MockScene) -> Result,
) {
	MockTransport::new(mock)
		.with_secret("GARDEN_APP", MetaAppMock::SECRET)
		.run(SCENE, |scene| async move { test(scene).await })
		.await
		.unwrap();
}

#[beet::test(timeout_ms = 60_000)]
async fn its_posts_conform() {
	let mock = InstagramMock::new();
	let ids = mock.social_ids().await.unwrap();
	run(mock, async |scene| {
		let social = scene.handle::<SocialClient>().await?;
		SocialClient::run(social, scene.mock.clone(), ids).await
	})
	.await;
}

#[beet::test(timeout_ms = 30_000)]
async fn its_threads_conform() {
	let mock = InstagramMock::new();
	let ids = mock.inbox.ids();
	run(mock, async |scene| {
		let threads = scene.handle::<VendorThreads>().await?;
		VendorThreads::run(threads, scene.mock.clone(), ids).await
	})
	.await;
}

#[beet::test(timeout_ms = 30_000)]
async fn its_messages_conform() {
	run(InstagramMock::new(), async |scene| {
		let feed = scene.feed("posts").await?;
		ChangeChecks::new(&scene.mock).feed(&feed).await
	})
	.await;
}

/// A post of `images`, each at a public address.
async fn post(text: &str, images: usize) -> SocialPost {
	let mut held = Vec::new();
	for index in 0..images {
		held.push(SocialImage {
			blob: MockFiles::file(&format!("{index}.jpg"), b"jpeg".to_vec())
				.await
				.unwrap(),
			alt_text: format!("seedling {index}"),
		});
	}
	SocialPost {
		text: text.into(),
		title: None,
		embed: Some(SocialEmbed::Images(held)),
	}
}

/// Several images are one post, its words on the whole and not on each.
#[beet::test]
async fn publishes_a_carousel() {
	let mock = InstagramMock::new();
	let account = mock.clone();
	run(mock, async move |scene| {
		let social = scene.handle::<SocialClient>().await?;
		let receipt = social
			.post(
				post("three seedlings", 3).await,
				PublishTime::Now,
				CallToken::mint(),
			)
			.await?;
		let made = account
			.posts()
			.containers
			.iter()
			.map(|container| container.made.clone())
			.collect::<Vec<_>>();
		made.len().xpect_eq(4);
		made[1].xpect_eq(json!({
			"image_url": "https://files.example.com/1.jpg",
			"alt_text": "seedling 1",
			"is_carousel_item": true,
		}));
		made[3].xpect_eq(json!({
			"media_type": "CAROUSEL",
			"caption": "three seedlings",
			"children": "1788961540,1788961541,1788961542",
		}));
		let url =
			format!("https://www.instagram.com/p/{}/", receipt.id.as_str());
		social
			.status(receipt.id)
			.await?
			.xpect_eq(SocialPostState::Published {
				url: Some(Url::parse(url)?),
			});
		// one more than the page of errors has
		let refused = social
			.post(post("", 11).await, PublishTime::Now, CallToken::mint())
			.await
			.unwrap_err();
		matches!(
			refused.downcast_ref::<SocialRefused>(),
			Some(SocialRefused {
				reason: SocialRefusal::Unknown(code), ..
			}) if code == "100/2207028"
		)
		.xpect_true();
		OK
	})
	.await;
}

/// A post whose answer was lost is found, and publishing what is public
/// already makes nothing.
#[beet::test]
async fn publishes_once() {
	let mock = InstagramMock::new();
	let account = mock.clone();
	run(mock, async move |scene| {
		let social = scene.handle::<SocialClient>().await?;
		let prepared = social
			.prepare(post("with @robin", 1).await, PublishTime::Now)
			.await?;
		let before = account.posts().media.len();
		// the container is asked after first
		scene.mock.fail_after(1, MockFault::LoseReply);
		let first = social.publish(prepared.clone(), CallToken::mint()).await?;
		let again = social.publish(prepared, CallToken::mint()).await?;
		first.id.xpect_eq(again.id);
		account.posts().media.len().xpect_eq(before + 1);
		OK
	})
	.await;
}

/// A day's posts being spent is told as that.
#[beet::test]
async fn says_when_the_day_is_spent() {
	run(InstagramMock::new(), async |scene| {
		let social = scene.handle::<SocialClient>().await?;
		let prepared = social
			.prepare(post("one too many", 1).await, PublishTime::Now)
			.await?;
		scene
			.mock
			.fail_after(1, MockFault::Refuse(MockRefusal::QuotaSpent));
		let err = social
			.publish(prepared, CallToken::mint())
			.await
			.unwrap_err();
		matches!(
			err.downcast_ref::<SocialRefused>(),
			Some(SocialRefused {
				reason: SocialRefusal::Quota,
				..
			})
		)
		.xpect_true();
		OK
	})
	.await;
}

/// People go by their usernames, and nobody is answered a day after they last
/// wrote.
#[beet::test]
async fn answers_who_wrote() {
	let mock = InstagramMock::new();
	let account = mock.clone();
	run(mock, async move |scene| {
		let threads = scene.handle::<VendorThreads>().await?;
		threads.me().await?.name().xpect_eq(InstagramMock::USERNAME);
		account.inbox.writes(json!({
			"message": "look",
			"shares": { "data": [{ "name": "A reel", "type": "ig_reel",
				"url": "https://www.instagram.com/reel/1/" }]},
		}));
		let held = threads.history(InboxMock::thread(), None).await?.items;
		let last = held.last().unwrap();
		last.author.name().xpect_eq("Peter Chang");
		last.text
			.as_str()
			.xpect_eq("look\n\n[A reel](https://www.instagram.com/reel/1/)");
		let answer = || {
			threads.send(
				InboxMock::thread(),
				vec!["**we** open at nine".into()],
				Some(last.id.clone()),
				CallToken::mint(),
			)
		};
		answer().await?;
		account.inbox.sent()[0].1.xpect_eq(json!({
			"message": "we open at nine",
			"reply_to": { "mid": last.id.as_str() },
		}));
		account.inbox.end_window();
		matches!(
			answer()
				.await
				.unwrap_err()
				.downcast_ref::<VendorThreadError>(),
			Some(VendorThreadError::ReplyPeriodOver)
		)
		.xpect_true();
		OK
	})
	.await;
}

/// Where several accounts are shared with the token, the tag says which it
/// acts as.
#[beet::test]
async fn acts_as_the_account_it_names() {
	const OTHER: (&str, &str) = ("17841405822304915", "town.garden");
	for (tenant, is_named) in [("", false), ("tenant=\"town.garden\"", true)] {
		let mut mock = InstagramMock::new();
		mock.shared.push(OTHER);
		let scene = format!(
			r#"
<MetaAccount bx:ref="garden" name="garden" secret="GARDEN_INSTAGRAM"/>
<Router><Instagram account=$entity:garden {tenant} verbs=["vendor-threads"]/></Router>
"#
		);
		MockTransport::new(mock)
			.run(&scene, async move |scene| {
				let threads = scene.handle::<VendorThreads>().await?;
				match threads.me().await {
					Ok(actor) if is_named => {
						actor.name().xpect_eq(OTHER.1);
					}
					Err(err) if !is_named => {
						err.to_string()
							.xpect_contains(InstagramMock::USERNAME)
							.xpect_contains(OTHER.1);
					}
					_ => bevybail!("an account is named or it is asked for"),
				}
				OK
			})
			.await
			.unwrap();
	}
}

/// The address is given in the dashboard, which registering says how to and
/// then finds there.
#[beet::test]
async fn is_told_at_the_address_of_its_dashboard() {
	let mock = InstagramMock::new();
	let account = mock.clone();
	run(mock, async move |scene| {
		const URL: &str = "https://us.example.com/changes/hook/instagram";
		let hook = scene.hook().await?;
		let base = || Url::parse("https://us.example.com");
		let give = |url: &str, field: &str| {
			*account.app.subscriptions() = vec![json!({
				"object": "instagram",
				"callback_url": url,
				"active": true,
				"fields": [{ "name": field, "version": "v27.0" }],
			})];
		};
		// 1. told elsewhere already
		give("https://them.example.com/webhooks", "messages");
		hook.register(base()?)
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("https://them.example.com/webhooks");
		account.inbox.subscribed().len().xpect_eq(0);
		// 2. not yet, or of something else alone
		account.app.subscriptions().clear();
		for _ in 0..2 {
			hook.register(base()?)
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains(URL)
				.xpect_contains(&hook.minted.secret().to_string())
				.xpect_contains("Configure webhooks");
			give(URL, "comments");
		}
		// 3. once it was given
		give(URL, "messages");
		hook.register(base()?).await?;
		account
			.inbox
			.subscribed()
			.xpect_eq(vec!["messages".to_string()]);
		account.inbox.check_hook(&scene, &hook).await?;
		// 4. ended where it was given
		hook.unregister()
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("Configure webhooks");
		account.app.subscriptions().clear();
		hook.unregister().await?.xpect_true();
		OK
	})
	.await;
}
