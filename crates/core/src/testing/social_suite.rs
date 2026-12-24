//! The suite of [`SocialClient`].
use super::*;
use crate::prelude::*;
use beet::exports::futures_lite::StreamExt;
use beet::prelude::*;

/// What a mock holds for the suite of [`SocialClient`].
#[derive(Debug, Clone)]
pub struct SocialMockIds {
	/// Every public post of the account, the newest first, over at least three
	/// pages.
	pub posts: Vec<SocialPostId>,
	/// An image the vendor takes, where the product embeds images. Its store
	/// serves a public url where the product lacks
	/// [`PrivateImages`](SocialAbility::PrivateImages), as those of
	/// [`MockFiles`] do.
	pub image: Option<Blob>,
	/// A video the vendor takes, where the product embeds one.
	pub video: Option<Blob>,
	/// Whether the vendor says what became of a post whose reply was lost, ie
	/// at the address its file went to, so that publishing never answers
	/// [`OutcomeUnknown`](ApiFailureKind::OutcomeUnknown).
	pub tells_lost: bool,
}

impl ContractSuite for SocialClient {
	type MockIds = SocialMockIds;

	fn run(handle: Self, mock: MockTransport, ids: Self::MockIds) -> Reply {
		Box::pin(async move {
			let suite = SocialSuite {
				checks: ContractChecks::new(&mock),
				mock,
				handle,
				ids,
			};
			suite.listings().await?;
			suite.reads().await?;
			suite.refusals().await?;
			suite.publishes().await?;
			suite.prepares().await?;
			suite.abilities().await?;
			suite.checks.hides_credential(&suite.handle)
		})
	}
}

struct SocialSuite {
	checks: ContractChecks,
	mock: MockTransport,
	handle: SocialClient,
	ids: SocialMockIds,
}

/// What a post of the suite's embeds.
#[derive(Debug, Clone, Copy, PartialEq)]
enum PostShape {
	TextAlone,
	Link,
	Images,
	Video,
}

impl PostShape {
	const ALL: [Self; 4] =
		[Self::TextAlone, Self::Link, Self::Images, Self::Video];

	fn ability(&self) -> SocialAbility {
		match self {
			Self::TextAlone => SocialAbility::TextAlone,
			Self::Link => SocialAbility::Link,
			Self::Images => SocialAbility::Images,
			Self::Video => SocialAbility::Video,
		}
	}
}

impl SocialSuite {
	/// Every public post is listed once, over all its pages, the newest first.
	async fn listings(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		let all = checks.pages("list", |page| handle.list(page)).await?;
		let listed = all.iter().map(|entry| &entry.id).collect::<Vec<_>>();
		if listed != ids.posts.iter().collect::<Vec<_>>() {
			bevybail!(
				"`list` gave {listed:?}, and its mock holds {:?}",
				ids.posts
			);
		}
		let is_newest_first = all
			.windows(2)
			.all(|pair| pair[0].published_at >= pair[1].published_at);
		self.expect("list", "newest first", is_newest_first)
	}

	/// Each read, met by every way a vendor refuses one.
	async fn reads(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		let Some(first) = ids.posts.first() else {
			bevybail!("the account of the mock holds no post");
		};
		checks.read("list", || handle.list(None)).await?;
		checks
			.read("status", || handle.status(first.clone()))
			.await?;
		checks
			.missing_parent("status", || handle.status(first.clone()))
			.await?;
		let state = self.status(first).await?;
		let is_public = matches!(state, SocialPostState::Published { .. });
		self.expect("status", "`Published` for a public post", is_public)
	}

	/// What is known to be refused is, before anybody is asked.
	async fn refusals(&self) -> Result {
		let asked = self.mock.calls().len();
		let check = |post: &SocialPost, time| self.handle.check(post, time);
		// 1. of any account
		let good = self.post(self.simplest()?, &Self::text(0))?;
		self.checks.ok("check", check(&good, PublishTime::Now))?;
		let is_refused =
			check(&good, PublishTime::At(Timestamp::from_secs(1_000_000_000)))
				.is_err();
		self.expect("check", "refusal of a time past", is_refused)?;
		// 2. of one that counts its text
		let limit = self.handle.text_limit();
		let longest = [limit.graphemes, limit.bytes, limit.chars, limit.utf16]
			.into_iter()
			.min()
			.filter(|longest| *longest != usize::MAX);
		if let Some(longest) = longest {
			let text = "a".repeat(longest + 1);
			let post = self.post(self.simplest()?, &text)?;
			let is_refused = check(&post, PublishTime::Now).is_err_and(|err| {
				matches!(
					err.downcast_ref::<SocialRefused>(),
					Some(SocialRefused {
						reason: SocialRefusal::TextTooLong { .. },
						..
					})
				)
			});
			self.expect("check", "refusal, `TextTooLong`", is_refused)?;
		}
		let is_unasked = self.mock.calls().len() == asked;
		self.expect("check", "answer before asking", is_unasked)
	}

	/// Each shape the account takes is public as it was asked for, once for
	/// each token, whatever becomes of the reply.
	async fn publishes(&self) -> Result {
		for shape in PostShape::ALL {
			let what = format!("publish` of `{shape:?}");
			if !self.handle.supports(shape.ability()) {
				let post = self.post_of(shape)?;
				self.checks
					.ability(&what, false, self.publish(post))
					.await?;
				continue;
			}
			// 1. read back
			let act = self.checks.next_act();
			let post = self.post(shape, &Self::text(act))?;
			let receipt = self.checks.ok(&what, self.publish(post).await)?;
			self.expect(&what, "listing", self.count(act).await? == 1)?;
			let is_kept = matches!(
				receipt.state,
				SocialPostState::Published { .. } | SocialPostState::Processing
			) && matches!(
				self.status(&receipt.id).await?,
				SocialPostState::Published { .. } | SocialPostState::Processing
			);
			self.expect(&what, "state, published", is_kept)?;
			// 2. once
			self.checks
				.act(
					&what,
					// no vendor here honors a key, and one that tells is no
					// more in doubt than one that does
					self.ids.tells_lost,
					|act, token| {
						let post = self.post(shape, &Self::text(act));
						let handle = self.handle.clone();
						Box::pin(async move {
							handle.post(post?, PublishTime::Now, token).await
						})
					},
					|act| self.count(act),
				)
				.await?;
		}
		OK
	}

	/// Nobody sees a post that is prepared, and one discarded is never public.
	async fn prepares(&self) -> Result {
		for shape in PostShape::ALL {
			if !self.handle.supports(shape.ability()) {
				continue;
			}
			let act = self.checks.next_act();
			let post = self.post(shape, &Self::text(act))?;
			let prepared = self.handle.prepare(post, PublishTime::Now).await;
			let prepared = self.checks.ok("prepare", prepared)?;
			let is_unseen = self.count(act).await? == 0;
			self.expect("prepare", "absence from the list", is_unseen)?;
			let discarded = self.handle.discard(prepared).await;
			self.checks.ok("discard", discarded)?;
			let is_unseen = self.count(act).await? == 0;
			self.expect("discard", "absence from the list", is_unseen)?;
		}
		OK
	}

	/// What the product declares works, and what it lacks says so.
	async fn abilities(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		let has = |ability| handle.supports(ability);

		// 1. an image nobody but this process can read
		if has(SocialAbility::Images) {
			let Some(image) = &ids.image else {
				bevybail!("give the mock's ids an image the vendor takes");
			};
			let hidden = BlobStore::temp().blob(image.path().clone());
			hidden.insert(image.get().await?).await?;
			let act = checks.next_act();
			let post = SocialPost {
				embed: Some(Self::image(hidden)),
				..self.post(PostShape::Images, &Self::text(act))?
			};
			let published = checks
				.ability(
					"publish a private image",
					has(SocialAbility::PrivateImages),
					self.publish(post),
				)
				.await?;
			let count = usize::from(published.is_some());
			let is_right = self.count(act).await? == count;
			self.expect("publish a private image", "listing", is_right)?;
		}

		// 2. later, which is not public until then
		let act = checks.next_act();
		let at = Timestamp::from_secs(
			Timestamp::now().secs() + Self::AHEAD.as_secs() as i64,
		);
		let scheduled = checks
			.ability(
				"publish later",
				has(SocialAbility::Schedule),
				self.post_at(
					self.post(self.simplest()?, &Self::text(act))?,
					PublishTime::At(at),
				),
			)
			.await?;
		if let Some(receipt) = scheduled {
			let expected = SocialPostState::Scheduled(at);
			let is_kept = receipt.state == expected
				&& self.status(&receipt.id).await? == expected;
			self.expect("publish later", "time", is_kept)?;
			let is_unseen = self.count(act).await? == 0;
			self.expect("publish later", "absence from the list", is_unseen)?;
		}

		// 3. removed
		let act = checks.next_act();
		let post = self.post(self.simplest()?, &Self::text(act))?;
		let receipt = checks.ok("publish", self.publish(post).await)?;
		let removed = checks
			.ability(
				"remove",
				has(SocialAbility::Remove),
				handle.remove(receipt.id),
			)
			.await?;
		let count = usize::from(removed.is_none());
		let is_right = self.count(act).await? == count;
		self.expect("remove", "absence from the list", is_right)
	}

	// ---- what the checks are made of ----

	/// How long a post is scheduled for, which every vendor allows.
	const AHEAD: Duration = Duration::from_secs(24 * 60 * 60);

	/// The text of the act of this number, unlike any the mock holds.
	fn text(act: usize) -> String { format!("Conformance post {act}.") }

	/// The first shape the account takes.
	fn simplest(&self) -> Result<PostShape> {
		PostShape::ALL
			.into_iter()
			.find(|shape| self.handle.supports(shape.ability()))
			.ok_or_else(|| bevyhow!("the product takes no post of any shape"))
	}

	/// A post of a shape the product may lack, whose files are never read.
	fn post_of(&self, shape: PostShape) -> Result<SocialPost> {
		let blob = |name: &str| -> Result<Blob> {
			BlobStore::temp().blob(FwdPath::new(name)?).xok()
		};
		SocialPost {
			text: Self::text(self.checks.next_act()),
			title: None,
			embed: match shape {
				PostShape::TextAlone => None,
				PostShape::Link => Some(SocialEmbed::Link(Self::link()?)),
				PostShape::Images => Some(Self::image(blob("lacking.png")?)),
				PostShape::Video => {
					Some(SocialEmbed::Video(blob("lacking.mp4")?))
				}
			},
		}
		.xok()
	}

	/// A post the vendor takes, of the mock's own files.
	fn post(&self, shape: PostShape, text: &str) -> Result<SocialPost> {
		let given = |blob: &Option<Blob>| {
			blob.clone().ok_or_else(|| {
				bevyhow!("give the mock's ids a file for `{shape:?}`")
			})
		};
		SocialPost {
			text: text.into(),
			title: None,
			embed: match shape {
				PostShape::TextAlone => None,
				PostShape::Link => Some(SocialEmbed::Link(Self::link()?)),
				PostShape::Images => Some(Self::image(given(&self.ids.image)?)),
				PostShape::Video => {
					Some(SocialEmbed::Video(given(&self.ids.video)?))
				}
			},
		}
		.xok()
	}

	fn link() -> Result<Url> { Url::parse("https://example.com/open-day") }

	fn image(blob: Blob) -> SocialEmbed {
		SocialEmbed::Images(vec![SocialImage {
			blob,
			alt_text: "A seedling with two leaves".into(),
		}])
	}

	fn publish(&self, post: SocialPost) -> Reply<SocialReceipt> {
		self.post_at(post, PublishTime::Now)
	}

	fn post_at(
		&self,
		post: SocialPost,
		time: PublishTime,
	) -> Reply<SocialReceipt> {
		let handle = self.handle.clone();
		Box::pin(
			async move { handle.post(post, time, CallToken::mint()).await },
		)
	}

	async fn status(&self, id: &SocialPostId) -> Result<SocialPostState> {
		self.checks
			.ok("status", self.handle.status(id.clone()).await)
	}

	/// How many public posts say the text of this act, whatever a vendor puts
	/// after it.
	fn count(&self, act: usize) -> Reply<usize> {
		let (handle, text) = (self.handle.clone(), Self::text(act));
		Box::pin(async move {
			let mut posts =
				Box::pin(Paged::stream(move |page| handle.list(page)));
			let mut count = 0;
			while let Some(post) = posts.next().await {
				if post?.text.starts_with(&text) {
					count += 1;
				}
			}
			count.xok()
		})
	}

	fn expect(&self, what: &str, field: &str, holds: bool) -> Result {
		match holds {
			true => OK,
			false => bevybail!("`{what}` did not give its {field}"),
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use std::sync::Arc;
	use std::sync::Mutex;

	// ---- the adapter ----

	#[derive(Debug, Clone, Component, Reflect)]
	#[reflect(Component)]
	#[component(on_insert = VendorAccount::on_insert::<BoardAccount>)]
	struct BoardAccount {
		name: SmolStr,
		secret: SmolStr,
	}

	impl VendorAccountProvider for BoardAccount {
		fn vendor(&self) -> &'static str { "board" }
		fn name(&self) -> &SmolStr { &self.name }
		fn secret(&self) -> &SmolStr { &self.secret }
		fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
			VendorSignIn::Key(KeyPlacement::Bearer).xok()
		}
		fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
			ApiClient::new("board", base()?, auth, StatusReader).xok()
		}
		fn identity(&self, _: ApiClient) -> Reply<VendorAccountIdentity> {
			Box::pin(async { VendorAccountIdentity::default().xok() })
		}
	}

	fn base() -> Result<Url> { Url::parse("https://board.example.com/v1") }

	/// The notices of a village's board.
	#[derive(Debug, Clone, Component, Reflect)]
	#[reflect(Component)]
	#[component(on_insert = ProductMount::on_insert::<Board>)]
	struct Board {
		#[entities]
		account: Entity,
		#[reflect(default)]
		adapter: BoardAdapter,
	}

	/// How its adapter is written.
	#[derive(Debug, Default, Clone, Copy, PartialEq, Reflect)]
	#[reflect(Default)]
	enum BoardAdapter {
		/// As it should be, with everything there is.
		#[default]
		Whole,
		/// As it should be, taking images at a public url alone, and those at
		/// once and for good.
		Narrow,
		/// Publishes again whenever a reply is lost.
		Careless,
		/// Publishes what it is asked to prepare.
		Hasty,
		/// Forgets that a post waits.
		Timeless,
	}

	impl ProductTag for Board {
		const ID: &'static str = "board";
		fn source(&self) -> ProductSource {
			ProductSource::Account(self.account)
		}
		fn verbs(&self) -> &[SmolStr] { &[] }
		fn scopes() -> Vec<ScopeNeed> { Vec::new() }
		fn land(&self, mount: &mut ProductMount) -> Result {
			let api = mount.api(base()?, Audience::Account, StatusReader)?;
			mount.contract(SocialClient::new(BoardPosts {
				api,
				adapter: self.adapter,
			}))
		}
	}

	/// A notice as the vendor writes one.
	#[derive(Debug, Default, Clone, Serialize, Deserialize)]
	struct Notice {
		#[serde(default)]
		id: usize,
		text: String,
		/// Unix seconds, when it goes out or went.
		#[serde(default)]
		time: i64,
		#[serde(default)]
		waits: bool,
	}

	#[derive(Serialize, Deserialize)]
	struct NoticePage {
		notices: Vec<Notice>,
		next: Option<usize>,
	}

	#[derive(Clone)]
	struct BoardPosts {
		api: ApiClient,
		adapter: BoardAdapter,
	}

	impl BoardPosts {
		async fn put_up(
			&self,
			post: &SocialPost,
			time: PublishTime,
		) -> Result<Notice> {
			let notice = match time {
				PublishTime::At(at) => Notice {
					text: post.text.clone(),
					time: at.secs(),
					waits: self.adapter != BoardAdapter::Timeless,
					..default()
				},
				PublishTime::Now => Notice {
					text: post.text.clone(),
					..default()
				},
			};
			let resend = match self.adapter {
				BoardAdapter::Careless => Resend::Safe,
				_ => Resend::Once {
					look: "look at the board",
				},
			};
			let request = Request::post("notices").with_json_body(&notice)?;
			self.api
				.send("put up notice", request, resend)
				.await?
				.json::<Notice>()
		}

		fn state(notice: &Notice) -> SocialPostState {
			match notice.waits {
				true => SocialPostState::Scheduled(Timestamp::from_secs(
					notice.time,
				)),
				false => SocialPostState::Published { url: None },
			}
		}
	}

	impl ProductProvider for BoardPosts {
		fn id(&self) -> &'static str { "board" }
		fn describe(&self) -> String { "board".into() }
	}

	impl SocialProvider for BoardPosts {
		fn lacks(&self, ability: SocialAbility) -> Option<&'static str> {
			let is_narrow = self.adapter == BoardAdapter::Narrow;
			(is_narrow && ability != SocialAbility::Images)
				.then_some("the board has only pictures")
		}
		fn text_limit(&self) -> TextLimit {
			TextLimit {
				chars: 80,
				..default()
			}
		}
		fn check(&self, _: &SocialPost, _: PublishTime) -> Result { OK }
		fn prepare(
			&self,
			post: SocialPost,
			time: PublishTime,
		) -> Reply<PreparedSocialPost> {
			let this = self.clone();
			Box::pin(async move {
				if this.adapter == BoardAdapter::Hasty {
					this.put_up(&post, time).await?;
				}
				PreparedSocialPost {
					post,
					time,
					upload_ids: Vec::new(),
				}
				.xok()
			})
		}
		fn publish(
			&self,
			prepared: PreparedSocialPost,
			_: CallToken,
		) -> Reply<SocialReceipt> {
			let this = self.clone();
			Box::pin(async move {
				let notice = this.put_up(&prepared.post, prepared.time).await?;
				SocialReceipt {
					id: SocialPostId::parse(&notice.id.to_string())?,
					state: Self::state(&notice),
				}
				.xok()
			})
		}
		fn status(&self, id: SocialPostId) -> Reply<SocialPostState> {
			let this = self.clone();
			Box::pin(async move {
				let request = Request::get(format!("notices/{id}"));
				let notice = this
					.api
					.send("get notice", request, Resend::Safe)
					.await?
					.json::<Notice>()?;
				Self::state(&notice).xok()
			})
		}
		fn list(
			&self,
			page: Option<PageCursor>,
		) -> Reply<Paged<SocialPostEntry>> {
			let this = self.clone();
			Box::pin(async move {
				let mut request = Request::get("notices");
				if let Some(page) = page {
					request = request.with_param("before", page.as_str());
				}
				let page = this
					.api
					.send("list notices", request, Resend::Safe)
					.await?
					.json::<NoticePage>()?;
				Paged {
					items: page
						.notices
						.into_iter()
						.map(|notice| {
							SocialPostEntry {
								id: SocialPostId::parse(
									&notice.id.to_string(),
								)?,
								text: notice.text,
								published_at: Timestamp::from_secs(notice.time),
								url: None,
							}
							.xok()
						})
						.collect::<Result<Vec<_>>>()?,
					next: page
						.next
						.map(|next| PageCursor::new(next.to_string())),
				}
				.xok()
			})
		}
		fn remove(&self, id: SocialPostId) -> Reply {
			let this = self.clone();
			Box::pin(async move {
				let request = Request::delete(format!("notices/{id}"));
				this.api
					.send("take down notice", request, Resend::Safe)
					.await?;
				OK
			})
		}
	}

	// ---- its mock ----

	/// A board of seven notices, three to a page.
	#[derive(Clone)]
	struct BoardMock(Arc<Mutex<BTreeMap<usize, Notice>>>);

	impl Default for BoardMock {
		fn default() -> Self {
			(1..=7)
				.map(|id| {
					(id, Notice {
						id,
						text: format!("Lost cat {id}"),
						time: id as i64,
						waits: false,
					})
				})
				.collect::<BTreeMap<_, _>>()
				.xmap(|notices| Self(Arc::new(Mutex::new(notices))))
		}
	}

	impl BoardMock {
		fn reply(&self, parts: &RequestParts, body: &[u8]) -> Result<Response> {
			let mut notices = self.0.lock().unwrap();
			let path = parts
				.url()
				.path()
				.iter()
				.map(SmolStr::as_str)
				.collect::<Vec<_>>();
			match (*parts.method(), path.as_slice()) {
				(HttpMethod::Get, ["v1", "notices"]) => {
					let before = parts
						.get_param("before")
						.map(|before| before.parse::<usize>())
						.transpose()?
						.unwrap_or(usize::MAX);
					let mut found = notices
						.range(..before)
						.rev()
						.map(|(_, notice)| notice.clone())
						.filter(|notice| !notice.waits)
						.collect::<Vec<_>>();
					let has_more = found.len() > 3;
					found.truncate(3);
					Response::with_json(&NoticePage {
						next: found
							.last()
							.filter(|_| has_more)
							.map(|notice| notice.id),
						notices: found,
					})
				}
				(HttpMethod::Post, ["v1", "notices"]) => {
					let id = notices.keys().max().unwrap() + 1;
					let notice = serde_json::from_slice::<Notice>(body)?;
					let time = match notice.waits {
						true => notice.time,
						false => id as i64,
					};
					let notice = Notice { id, time, ..notice };
					notices.insert(id, notice.clone());
					Response::with_json(&notice)
				}
				(HttpMethod::Get, ["v1", "notices", id]) => {
					match notices.get(&id.parse()?) {
						Some(notice) => Response::with_json(notice),
						None => Response::not_found().xok(),
					}
				}
				(HttpMethod::Delete, ["v1", "notices", id]) => {
					notices.remove(&id.parse()?);
					Response::ok().xok()
				}
				_ => Response::not_found().xok(),
			}
		}
	}

	impl VendorMock for BoardMock {
		fn install(&self, app: &mut App) {
			app.register_type::<BoardAccount>().register_type::<Board>();
		}
		fn answer(
			&self,
			request: Request,
		) -> SendBoxedFuture<Result<Response>> {
			let this = self.clone();
			Box::pin(async move {
				let (parts, body) = request.into_parts();
				let body = body.into_bytes().await?;
				this.reply(&parts, &body)
			})
		}
		fn refuse(
			&self,
			_: &Request,
			refusal: MockRefusal,
		) -> Option<Response> {
			match refusal {
				MockRefusal::LapsedToken => StatusCode::UNAUTHORIZED,
				MockRefusal::RefusedScope | MockRefusal::Forbidden => {
					StatusCode::FORBIDDEN
				}
				MockRefusal::NotFound => StatusCode::NOT_FOUND,
				MockRefusal::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
				MockRefusal::Throttled { wait } => {
					return Response::from_status(
						StatusCode::TOO_MANY_REQUESTS,
					)
					.with_header("retry-after", &wait.as_secs().to_string())
					.xsome();
				}
				MockRefusal::CursorExpired | MockRefusal::QuotaSpent => {
					return None;
				}
			}
			.xmap(Response::from_status)
			.xsome()
		}
		fn happen(&self, _: MockEvent) {}
	}

	// ---- its suite ----

	async fn run(adapter: &str, tells_lost: bool) -> Result {
		let scene = format!(
			r#"
<BoardAccount bx:ref="village" name="village" secret="BOARD"/>
<Router>
	<Board account=$entity:village adapter={adapter}/>
</Router>
"#
		);
		MockTransport::new(BoardMock::default())
			.run(&scene, async move |scene| {
				let ids = SocialMockIds {
					posts: (1..=7)
						.rev()
						.map(|id: usize| SocialPostId::parse(&id.to_string()))
						.collect::<Result<Vec<_>>>()?,
					image: Some(MockFiles::file("cat.png", "a cat").await?),
					video: Some(MockFiles::file("cat.mp4", "a cat").await?),
					tells_lost,
				};
				let social = scene.handle::<SocialClient>().await?;
				SocialClient::run(social, scene.mock.clone(), ids).await
			})
			.await
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn conforms() { run("Whole", false).await.unwrap(); }

	#[beet::test(timeout_ms = 30_000)]
	async fn conforms_lacking_most() { run("Narrow", false).await.unwrap(); }

	/// One of each fault is found out, by the check that is for it.
	#[beet::test(timeout_ms = 60_000)]
	async fn finds_a_wrong_adapter() {
		for (adapter, tells_lost, found) in [
			("Careless", false, "happened 2 times"),
			(
				"Hasty",
				false,
				"`publish` of `TextAlone` did not give its listing",
			),
			("Timeless", false, "`publish later` did not give its time"),
			// the board says nothing of a post that was lost
			("Whole", true, "answered `OutcomeUnknown`"),
		] {
			run(adapter, tells_lost)
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains(found);
		}
	}
}
